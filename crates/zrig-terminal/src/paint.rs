//! Writes a [`Screen`] to a terminal that understands ANSI sequences.

use std::fmt::Write as _;
use std::io::{self, Write};

use crossterm::Command;
use crossterm::cursor::{Hide, MoveTo, Show};
use crossterm::style::{Attribute, Color, SetAttribute, SetForegroundColor};
use crossterm::terminal::{BeginSynchronizedUpdate, Clear, ClearType, EndSynchronizedUpdate};

use crate::app::Screen;
use crate::layout::Style;
use crate::text::scrub;

/// The only escape sequences written here are ours. Row text is already free of
/// control characters.
pub fn paint(out: &mut impl Write, screen: &Screen, color: bool) -> io::Result<()> {
    let mut frame = String::new();
    let put = |frame: &mut String, command: &dyn Fn(&mut String) -> std::fmt::Result| {
        command(frame).map_err(io::Error::other)
    };
    put(&mut frame, &|f| BeginSynchronizedUpdate.write_ansi(f))?;
    for (y, row) in screen.rows.iter().enumerate() {
        let y = u16::try_from(y).unwrap_or(u16::MAX);
        put(&mut frame, &|f| MoveTo(0, y).write_ansi(f))?;
        put(&mut frame, &|f| Clear(ClearType::CurrentLine).write_ansi(f))?;
        let attribute = match row.style {
            Style::Alert => Some(Attribute::Bold),
            Style::Selected => Some(Attribute::Reverse),
            Style::Chrome => Some(Attribute::Dim),
            Style::Provider => None,
        };
        if let Some(a) = attribute {
            put(&mut frame, &|f| SetAttribute(a).write_ansi(f))?;
        }
        if color && row.style == Style::Alert {
            put(&mut frame, &|f| {
                SetForegroundColor(Color::Yellow).write_ansi(f)
            })?;
        }
        frame
            .write_str(&scrub(&row.text))
            .map_err(io::Error::other)?;
        put(&mut frame, &|f| {
            SetAttribute(Attribute::Reset).write_ansi(f)
        })?;
    }
    // Only if there is a row below: a terminal moves a cursor sent past its
    // last row back onto it, and clearing from there would erase that row.
    if screen.rows.len() < screen.height
        && let Ok(rows) = u16::try_from(screen.rows.len())
    {
        put(&mut frame, &|f| MoveTo(0, rows).write_ansi(f))?;
        put(&mut frame, &|f| {
            Clear(ClearType::FromCursorDown).write_ansi(f)
        })?;
    }
    if let Some((x, y)) = screen.cursor {
        let x = u16::try_from(x).unwrap_or(u16::MAX);
        let y = u16::try_from(y).unwrap_or(u16::MAX);
        put(&mut frame, &|f| MoveTo(x, y).write_ansi(f))?;
        put(&mut frame, &|f| Show.write_ansi(f))?;
    } else {
        put(&mut frame, &|f| Hide.write_ansi(f))?;
    }
    put(&mut frame, &|f| EndSynchronizedUpdate.write_ansi(f))?;
    out.write_all(frame.as_bytes())?;
    out.flush()
}
