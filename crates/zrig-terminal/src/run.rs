//! Drives either mode against a [`Session`].

use std::io::{self, BufRead, IsTerminal, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, Instant};

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use zrig_core::Sync;
use zrig_core::proto::{ClientFrame, CloseReason, CommandId, HostFrame, SessionId};

use crate::app::{App, Effect, Key};
use crate::client::Client;
use crate::paint::paint;
use crate::plain::{Line, Plain};

/// A connection to a session host, carrying protocol frames.
///
/// The implementation owns the socket: it says `hello`, answers `ping`, delivers
/// the `welcome` and every later frame in order, reports a drop, and connects
/// again unless the host closed for good. A frame it cannot read it reports as
/// [`Incoming::Unreadable`], then drops the connection and waits longer after
/// each such failure. What to attach and what to resend is decided here.
pub trait Session {
    /// Starts connecting and delivering.
    fn connect(&mut self, deliver: Deliver) -> io::Result<()>;

    /// Hands over an `attach` or a `command`. `InvalidInput` means the frame can
    /// never be sent: it is forgotten and the person told. After any other error
    /// an unanswered command is sent again on the next connection.
    fn send(&mut self, frame: &ClientFrame) -> io::Result<()>;
}

#[derive(Debug)]
pub enum Incoming {
    Frame(Box<HostFrame>),
    /// The connection dropped without a `closed` frame.
    Disconnected,
    /// The host sent a frame that could not be read.
    Unreadable,
}

enum Message {
    Host(Incoming),
    Key(Event, Instant),
    Line(String, Instant),
    InputClosed,
}

/// Where a [`Session`] delivers.
#[derive(Clone)]
pub struct Deliver(Sender<Message>);

impl Deliver {
    /// False once nobody is listening.
    pub fn frame(&self, frame: HostFrame) -> bool {
        self.send(Incoming::Frame(Box::new(frame)))
    }

    pub fn send(&self, incoming: Incoming) -> bool {
        self.0.send(Message::Host(incoming)).is_ok()
    }
}

/// Whether the full-screen mode can run here.
pub fn can_be_interactive() -> bool {
    #[cfg(windows)]
    if !crossterm::ansi_support::supports_ansi() {
        return false;
    }
    io::stdin().is_terminal()
        && io::stdout().is_terminal()
        && std::env::var_os("TERM").is_none_or(|t| t != "dumb")
}

fn key_of(event: KeyEvent) -> Option<Key> {
    let ctrl = event.modifiers.contains(KeyModifiers::CONTROL);
    let alt = event.modifiers.contains(KeyModifiers::ALT);
    // A held key must not confirm anything.
    if event.kind == KeyEventKind::Release
        || (event.kind == KeyEventKind::Repeat && event.code == KeyCode::Enter)
    {
        return None;
    }
    Some(match event.code {
        KeyCode::Char(c) if ctrl && !alt => match c.to_ascii_lowercase() {
            'c' => Key::Interrupt,
            'q' | 'd' => Key::Detach,
            'o' => Key::Details,
            _ => return None,
        },
        // Ctrl with Alt is how some layouts type ordinary characters.
        KeyCode::Char(c) if ctrl == alt => Key::Char(c),
        KeyCode::Enter => Key::Enter,
        KeyCode::Tab => Key::Tab,
        KeyCode::Esc => Key::Esc,
        KeyCode::Backspace => Key::Backspace,
        KeyCode::Up => Key::Up,
        KeyCode::Down => Key::Down,
        KeyCode::PageUp => Key::PageUp,
        KeyCode::PageDown => Key::PageDown,
        _ => return None,
    })
}

/// Puts the terminal back however the loop ends, including on panic.
struct Restore;

impl Drop for Restore {
    fn drop(&mut self) {
        let mut out = io::stdout();
        let _ = crossterm::execute!(
            out,
            event::DisableBracketedPaste,
            crossterm::terminal::EnableLineWrap,
            crossterm::cursor::Show,
            crossterm::terminal::LeaveAlternateScreen,
        );
        let _ = crossterm::terminal::disable_raw_mode();
    }
}

/// Full-screen mode. Returns when the person detaches.
pub fn interactive(
    session: &mut dyn Session,
    id: SessionId,
    new_id: impl FnMut() -> CommandId + 'static,
) -> io::Result<()> {
    let (tx, rx) = mpsc::channel();
    session.connect(Deliver(tx.clone()))?;
    let mut app = App::new(Client::new(id, new_id), crossterm::terminal::size()?);
    let color = std::env::var_os("NO_COLOR").is_none();

    crossterm::terminal::enable_raw_mode()?;
    let _restore = Restore;
    let mut out = io::stdout();
    crossterm::execute!(
        out,
        crossterm::terminal::EnterAlternateScreen,
        crossterm::terminal::DisableLineWrap,
        crossterm::cursor::Hide,
    )?;
    // Not available everywhere; answering never depends on it.
    let _ = crossterm::execute!(out, event::EnableBracketedPaste);

    let stop = Arc::new(AtomicBool::new(false));
    let reader = {
        let stop = stop.clone();
        std::thread::spawn(move || -> io::Result<()> {
            while !stop.load(Ordering::Relaxed) {
                if event::poll(Duration::from_millis(100))?
                    && tx
                        .send(Message::Key(event::read()?, Instant::now()))
                        .is_err()
                {
                    break;
                }
            }
            Ok(())
        })
    };

    let result = (|| -> io::Result<()> {
        loop {
            paint(&mut out, &app.frame(Instant::now()), color)?;
            let mut next = rx.recv_timeout(Duration::from_millis(500)).ok();
            if next.is_none() && reader.is_finished() {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            while let Some(message) = next {
                let effect = match message {
                    Message::Host(Incoming::Frame(frame)) => {
                        let mut effect = app.receive(*frame);
                        effect.send.extend(app.recover().send);
                        effect
                    }
                    Message::Host(Incoming::Unreadable) => {
                        app.unreadable();
                        Effect::default()
                    }
                    Message::Host(Incoming::Disconnected) => {
                        app.disconnected();
                        Effect::default()
                    }
                    Message::Key(Event::Key(k), at) => {
                        key_of(k).map_or_else(Effect::default, |k| app.key(k, at))
                    }
                    Message::Key(Event::Paste(text), _) => {
                        app.paste(&text);
                        Effect::default()
                    }
                    Message::Key(Event::Resize(w, h), _) => {
                        app.resize(w, h);
                        Effect::default()
                    }
                    _ => Effect::default(),
                };
                for frame in &effect.send {
                    if let Err(error) = session.send(frame) {
                        app.send_failed(frame, &error);
                    }
                }
                if effect.detach {
                    return Ok(());
                }
                next = rx.try_recv().ok();
            }
        }
    })();
    stop.store(true, Ordering::Relaxed);
    let _ = reader.join();
    result
}

fn read_lines(input: impl BufRead + Send + 'static, tx: Sender<Message>) {
    std::thread::spawn(move || {
        for line in input.split(b'\n') {
            let Ok(line) = line else { break };
            let line = String::from_utf8_lossy(&line).into_owned();
            if tx.send(Message::Line(line, Instant::now())).is_err() {
                return;
            }
        }
        let _ = tx.send(Message::InputClosed);
    });
}

/// Append-only mode. Returns when the person detaches, when output is closed,
/// when the host closes for good, or when input has ended and nothing has
/// arrived for `idle_exit`.
pub fn plain(
    session: &mut dyn Session,
    id: SessionId,
    input: impl BufRead + Send + 'static,
    output: &mut dyn Write,
    width: u16,
    idle_exit: Option<Duration>,
    new_id: impl FnMut() -> CommandId + 'static,
) -> io::Result<()> {
    let mut printer = Plain::new(Client::new(id, new_id), width);
    for row in printer.greeting() {
        writeln!(output, "{row}")?;
    }
    let (tx, rx) = mpsc::channel();
    session.connect(Deliver(tx.clone()))?;
    // Input is read once there is a state for it to apply to, so that a line
    // written in advance is not turned down merely for being early.
    let mut input = Some(input);
    let mut closed = false;
    loop {
        let message = match idle_exit {
            Some(idle) if closed => match rx.recv_timeout(idle) {
                Ok(message) => message,
                Err(_) => break,
            },
            _ => match rx.recv() {
                Ok(message) => message,
                Err(_) => break,
            },
        };
        let (rows, send) = match message {
            Message::Host(Incoming::Frame(frame)) => {
                let (rows, mut send) = printer.receive(*frame, Instant::now());
                send.extend(printer.recover());
                (rows, send)
            }
            Message::Host(Incoming::Unreadable) => (printer.unreadable(Instant::now()), Vec::new()),
            Message::Host(Incoming::Disconnected) => {
                (printer.disconnected(Instant::now()), Vec::new())
            }
            Message::Line(line, at) => match printer.line(&line, at) {
                Line::Send(frame) => (Vec::new(), vec![frame]),
                Line::Reply(rows) => (rows, Vec::new()),
                Line::Detach => break,
            },
            Message::InputClosed => {
                closed = true;
                (Vec::new(), Vec::new())
            }
            Message::Key(..) => (Vec::new(), Vec::new()),
        };
        for row in rows {
            writeln!(output, "{row}")?;
        }
        for frame in &send {
            if let Err(error) = session.send(frame) {
                for row in printer.send_failed(frame, &error) {
                    writeln!(output, "{row}")?;
                }
            }
        }
        output.flush()?;
        let ready = match printer.client().sync() {
            Sync::Live => true,
            Sync::Closed { .. } => !printer.client().connecting(),
            _ => false,
        };
        if ready && let Some(input) = input.take() {
            read_lines(input, tx.clone());
        }
        // Nothing more will come once the host has closed for good.
        if matches!(
            printer.client().sync(),
            Sync::Closed {
                reason: CloseReason::Revoked
                    | CloseReason::Unauthorized
                    | CloseReason::UnsupportedSchema
            }
        ) {
            break;
        }
    }
    if printer
        .client()
        .state()
        .requests
        .iter()
        .any(|r| r.status == zrig_core::proto::RequestStatus::Pending)
    {
        writeln!(output, "* Detached with a request still waiting.")?;
    }
    output.flush()
}
