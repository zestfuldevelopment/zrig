//! Drives either mode against a [`Session`].

use std::io::{self, BufRead, IsTerminal, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, Instant};

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use crate::app::{App, Effect, Key};
use crate::paint::paint;
use crate::plain::{Line, Plain};
use crate::view::{CommandResult, Envelope, Link, View};

/// The connection to a session host.
pub trait Session {
    /// Starts delivering the current view, then each newer one and each command
    /// result. Reconnecting and resuming from the cursor are its job.
    fn subscribe(&mut self, updates: Updates) -> io::Result<()>;

    /// Hands a command over. The result arrives as an update.
    fn send(&mut self, envelope: &Envelope) -> io::Result<()>;
}

#[derive(Debug)]
pub enum Update {
    View(Box<View>),
    Result(CommandResult),
}

enum Message {
    Update(Update),
    Key(Event, Instant),
    Line(String, Instant),
    InputClosed,
}

/// Where a [`Session`] delivers.
#[derive(Clone)]
pub struct Updates(Sender<Message>);

impl Updates {
    /// False once nobody is listening.
    pub fn send(&self, update: Update) -> bool {
        self.0.send(Message::Update(update)).is_ok()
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

fn first_view(rx: &mpsc::Receiver<Message>) -> io::Result<View> {
    loop {
        match rx.recv() {
            Ok(Message::Update(Update::View(view))) => return Ok(*view),
            Ok(_) => {}
            Err(_) => return Err(io::ErrorKind::UnexpectedEof.into()),
        }
    }
}

/// Full-screen mode. Returns when the person detaches.
pub fn interactive(
    session: &mut dyn Session,
    new_id: impl FnMut() -> String + 'static,
) -> io::Result<()> {
    let (tx, rx) = mpsc::channel();
    session.subscribe(Updates(tx.clone()))?;
    let view = first_view(&rx)?;
    let mut app = App::new(view, crossterm::terminal::size()?, new_id);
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
                    Message::Update(Update::View(view)) => app.set_view(*view),
                    Message::Update(Update::Result(result)) => {
                        app.result(result);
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
                for envelope in &effect.send {
                    if session.send(envelope).is_err() {
                        app.send_failed();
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

/// Append-only mode. Returns when the person detaches, when output is closed,
/// or when input has ended and nothing has arrived for `idle_exit`.
pub fn plain(
    session: &mut dyn Session,
    input: impl BufRead + Send + 'static,
    output: &mut dyn Write,
    width: u16,
    idle_exit: Option<Duration>,
    new_id: impl FnMut() -> String + 'static,
) -> io::Result<()> {
    let (tx, rx) = mpsc::channel();
    session.subscribe(Updates(tx.clone()))?;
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

    let mut printer = Plain::new(width, new_id);
    let mut closed = false;
    let mut connected = true;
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
            Message::Update(Update::View(view)) => {
                connected = view.link != Link::Revoked;
                printer.update(*view, Instant::now())
            }
            Message::Update(Update::Result(result)) => (printer.result(result), Vec::new()),
            Message::Line(line, at) => match printer.line(&line, at) {
                Line::Send(envelope) => (Vec::new(), vec![envelope]),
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
        for envelope in &send {
            if session.send(envelope).is_err() {
                writeln!(output, "* Could not send. It will be retried on reconnect.")?;
            }
        }
        output.flush()?;
        // Nothing more will ever be sent to a revoked client.
        if !connected {
            break;
        }
    }
    if printer.view().pending().next().is_some() {
        writeln!(output, "* Detached with a request still waiting.")?;
    }
    output.flush()
}
