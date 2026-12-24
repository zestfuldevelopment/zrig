//! Drives either mode against a [`Session`].

use std::io::{self, BufRead, IsTerminal, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use zrig_core::Sync;
use zrig_core::proto::{ActorId, ClientFrame, CommandId, HostFrame, SessionId, Snapshot};

use crate::app::{App, Effect, Key};
use crate::client::Client;
use crate::layout::Here;
use crate::paint::paint;
use crate::plain::{Line, Plain};

/// A connection to a session host, carrying protocol frames.
///
/// The implementation owns the socket: it says `hello`, answers `ping`, delivers
/// the `welcome` and every later frame in order, reports a drop, and connects
/// again only after a reason that is not final (`CloseReason::is_final`). A frame it cannot read it reports as
/// [`Incoming::Unreadable`], then drops the connection and waits longer after
/// each such failure. What to attach and what to resend is decided here.
pub trait Session {
    /// Starts connecting and delivering.
    fn connect(&mut self, deliver: Deliver) -> io::Result<()>;

    /// Hands over an `attach` or a `command`. `InvalidInput` means the frame can
    /// never be sent: it is forgotten and the person told. After any other error
    /// the command stays unanswered and may be sent again after a reconnect.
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
    let shift = event.modifiers.contains(KeyModifiers::SHIFT);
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
            // What every terminal sends for a line feed.
            'j' => Key::NewLine,
            _ => return None,
        },
        // Ctrl with Alt is how some layouts type ordinary characters.
        KeyCode::Char(c) if ctrl == alt => Key::Char(c),
        // A terminal that sends the same for `Alt-Enter` as for `Enter` cannot be told
        // apart here: `Ctrl-J` is the way there.
        KeyCode::Enter if alt || shift => Key::NewLine,
        KeyCode::Enter => Key::Enter,
        KeyCode::Left => Key::Left,
        KeyCode::Right => Key::Right,
        KeyCode::Home => Key::Home,
        KeyCode::Tab => Key::Tab,
        KeyCode::Esc => Key::Esc,
        KeyCode::Backspace => Key::Backspace,
        KeyCode::Up => Key::Up,
        KeyCode::Down => Key::Down,
        KeyCode::PageUp => Key::PageUp,
        KeyCode::PageDown => Key::PageDown,
        KeyCode::End => Key::End,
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
    here: Here,
    new_id: impl FnMut() -> CommandId + 'static,
) -> io::Result<()> {
    let (tx, rx) = mpsc::channel();
    session.connect(Deliver(tx.clone()))?;
    let send = |frame: &ClientFrame| session.send(frame);
    full_screen(Client::new(id, new_id), here, (tx, rx), send)?;
    Ok(())
}

/// What somebody wants after they have read a stopped session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Read {
    /// Nothing more.
    Leave,
    /// To go on to starting it again. That is no yes to a start yet.
    StartAgain,
}

fn cannot_be_read() -> io::Error {
    io::Error::other("this version of zrig cannot show what was stored")
}

/// Shows a session that has no host, in full-screen mode.
pub fn read_stopped(stored: Snapshot, me: ActorId, here: Here) -> io::Result<Read> {
    let client = Client::stopped(stored, me).ok_or_else(cannot_be_read)?;
    let nowhere = |_: &ClientFrame| Err(io::ErrorKind::NotConnected.into());
    let again = full_screen(client, here, mpsc::channel(), nowhere)?;
    Ok(if again { Read::StartAgain } else { Read::Leave })
}

/// Writes out a session that has no host, as append-only mode does.
pub fn print_stopped(
    stored: Snapshot,
    me: ActorId,
    here: Here,
    output: &mut dyn Write,
    width: u16,
) -> io::Result<()> {
    let client = Client::stopped(stored, me).ok_or_else(cannot_be_read)?;
    let mut printer = Plain::new(client, width).here(here);
    let greeting = printer.greeting();
    for row in greeting.into_iter().chain(printer.stored()) {
        writeln!(output, "{row}")?;
    }
    output.flush()
}

/// Forgets what was typed ahead, until nothing has been typed for as long as `quiet`. A
/// key that was pressed twice then answers nothing that was not there yet. False if
/// somebody wants to leave.
pub fn forget_typed(quiet: Duration) -> io::Result<bool> {
    struct Cooked;
    impl Drop for Cooked {
        fn drop(&mut self) {
            let _ = crossterm::terminal::disable_raw_mode();
        }
    }
    crossterm::terminal::enable_raw_mode()?;
    let _cooked = Cooked;
    while event::poll(quiet)? {
        if let Event::Key(key) = event::read()?
            && matches!(key_of(key), Some(Key::Interrupt | Key::Detach))
        {
            return Ok(false);
        }
    }
    Ok(true)
}

/// True if somebody wants to start a stopped session again.
fn full_screen(
    client: Client,
    here: Here,
    (tx, rx): (Sender<Message>, Receiver<Message>),
    mut send: impl FnMut(&ClientFrame) -> io::Result<()>,
) -> io::Result<bool> {
    let size = crossterm::terminal::size()?;
    let mut app = App::new(client, size).here(here);
    let color = std::env::var_os("NO_COLOR").is_none();

    crossterm::terminal::enable_raw_mode()?;
    let restore = Restore;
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

    let result = (|| -> io::Result<bool> {
        loop {
            paint(&mut out, &app.frame(), color)?;
            app.painted(Instant::now());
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
                    if let Err(error) = send(frame) {
                        app.send_failed(frame, &error);
                    }
                }
                if effect.detach {
                    return Ok(effect.start_again);
                }
                next = rx.try_recv().ok();
            }
        }
    })();
    stop.store(true, Ordering::Relaxed);
    let _ = reader.join();
    drop(restore);
    for row in app.leaving() {
        writeln!(io::stdout(), "{row}")?;
    }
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
#[allow(clippy::too_many_arguments)]
pub fn plain(
    session: &mut dyn Session,
    id: SessionId,
    here: Here,
    input: impl BufRead + Send + 'static,
    output: &mut dyn Write,
    width: u16,
    idle_exit: Option<Duration>,
    new_id: impl FnMut() -> CommandId + 'static,
) -> io::Result<()> {
    let mut printer = Plain::new(Client::new(id, new_id), width).here(here);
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
                let (rows, mut send) = printer.receive(*frame);
                send.extend(printer.recover());
                (rows, send)
            }
            Message::Host(Incoming::Unreadable) => (printer.unreadable(), Vec::new()),
            Message::Host(Incoming::Disconnected) => (printer.disconnected(), Vec::new()),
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
        printer.shown(Instant::now());
        let ready = match printer.client().sync() {
            Sync::Live => true,
            Sync::Closed { .. } => !printer.client().connecting(),
            _ => false,
        };
        if ready && let Some(input) = input.take() {
            read_lines(input, tx.clone());
        }
        // Nothing more will come once the host has closed for good.
        if matches!(printer.client().sync(), Sync::Closed { reason } if reason.is_final()) {
            break;
        }
    }
    for row in printer.leaving() {
        writeln!(output, "{row}")?;
    }
    output.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode, held: KeyModifiers) -> Option<Key> {
        key_of(KeyEvent::new(code, held))
    }

    #[test]
    fn rig_ren_001_only_enter_on_its_own_sends() {
        let none = KeyModifiers::NONE;
        assert!(matches!(key(KeyCode::Enter, none), Some(Key::Enter)));
        for held in [KeyModifiers::ALT, KeyModifiers::SHIFT] {
            assert!(matches!(key(KeyCode::Enter, held), Some(Key::NewLine)));
        }
        let ctrl = KeyModifiers::CONTROL;
        assert!(matches!(key(KeyCode::Char('j'), ctrl), Some(Key::NewLine)));
        assert!(matches!(key(KeyCode::Left, none), Some(Key::Left)));
        assert!(matches!(key(KeyCode::Right, none), Some(Key::Right)));
        assert!(matches!(key(KeyCode::Home, none), Some(Key::Home)));
        assert!(matches!(key(KeyCode::End, none), Some(Key::End)));
    }
}
