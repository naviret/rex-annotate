//! The terminal while a window is open: full-screen drawing, and key presses as events.

use std::io::{self, IsTerminal, Stdout};
use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use ratatui::Frame;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::crossterm::cursor::Show;
use ratatui::crossterm::event::{
    self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEvent, KeyModifiers,
};
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode};

/// How long the rest of a key's bytes may take to arrive after an ESC.
const ESC_WAIT: Duration = Duration::from_millis(50);

/// Reads the next event, or None if there is none within the limit.
type ReadEvent = fn(Option<Duration>) -> io::Result<Option<Event>>;

/// The terminal in raw mode, where Ctrl+C is a key like any other, on its alternate screen
/// and with bracketed paste. Dropping this puts the terminal back, and so does a panic,
/// before its message is printed.
pub struct Screen {
    terminal: Terminal<CrosstermBackend<Stdout>>,
    events: EventReader<ReadEvent>,
    _restore: RestoreOnDrop,
}

impl Screen {
    pub fn open() -> io::Result<Screen> {
        if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
            return Err(io::Error::other("this command opens a window, so it needs a terminal"));
        }
        restore_on_panic();
        CHANGED.store(true, Ordering::SeqCst);
        let restore = RestoreOnDrop;
        enable_raw_mode()?;
        execute!(io::stdout(), EnterAlternateScreen, EnableBracketedPaste)?;
        Ok(Screen {
            terminal: Terminal::new(CrosstermBackend::new(io::stdout()))?,
            events: EventReader::new(read_event),
            _restore: restore,
        })
    }

    pub fn draw(&mut self, draw: impl FnOnce(&mut Frame)) -> io::Result<()> {
        self.terminal.draw(draw)?;
        Ok(())
    }

    /// Wait for the next key press, paste or resize.
    pub fn next_event(&mut self) -> io::Result<Event> {
        self.events.next_event()
    }
}

/// Whether a key closes a window: Esc or Ctrl+C.
pub fn is_cancel(key: KeyEvent) -> bool {
    key.code == KeyCode::Esc || is_control(key, 'c')
}

pub fn is_control(key: KeyEvent, letter: char) -> bool {
    key.code == KeyCode::Char(letter) && key.modifiers == KeyModifiers::CONTROL
}

/// Whether the terminal is set up for a window and still has to be put back.
static CHANGED: AtomicBool = AtomicBool::new(false);

struct RestoreOnDrop;

impl Drop for RestoreOnDrop {
    fn drop(&mut self) {
        restore();
    }
}

/// Put the terminal back, once: leaving the alternate screen again would move the cursor.
fn restore() {
    if CHANGED.swap(false, Ordering::SeqCst) {
        // Nothing more can be done for a terminal that can't be written to.
        let _ = execute!(io::stdout(), DisableBracketedPaste, LeaveAlternateScreen, Show);
        let _ = disable_raw_mode();
    }
}

fn restore_on_panic() {
    static INSTALL: Once = Once::new();
    INSTALL.call_once(|| {
        let print_message = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            restore();
            print_message(info);
        }));
    });
}

fn read_event(limit: Option<Duration>) -> io::Result<Option<Event>> {
    match limit {
        Some(limit) if !event::poll(limit)? => Ok(None),
        _ => event::read().map(Some),
    }
}

/// Reads events with `read`, and tells the Esc key from an ESC that starts another key.
///
/// Option+Delete is ESC and then DEL. When the two come in separate reads, crossterm
/// reports Esc and then Backspace, so an Esc counts only if nothing follows it for
/// `ESC_WAIT`; otherwise the two are one key with Option.
struct EventReader<R> {
    read: R,
    /// An event read after an Esc that it isn't part of.
    held: Option<Event>,
}

impl<R: FnMut(Option<Duration>) -> io::Result<Option<Event>>> EventReader<R> {
    fn new(read: R) -> EventReader<R> {
        EventReader { read, held: None }
    }

    fn next_event(&mut self) -> io::Result<Event> {
        loop {
            let event = match self.held.take() {
                Some(event) => event,
                None => match (self.read)(None)? {
                    Some(event) => event,
                    None => continue,
                },
            };
            if event != Event::Key(KeyCode::Esc.into()) {
                return Ok(event);
            }
            match (self.read)(Some(ESC_WAIT))? {
                None => return Ok(event),
                Some(Event::Key(key)) if key == KeyCode::Char('[').into() => {
                    if let Some(key) = self.finish_sequence()? {
                        return Ok(Event::Key(key));
                    }
                }
                Some(Event::Key(mut key)) if key.code != KeyCode::Esc => {
                    key.modifiers |= KeyModifiers::ALT;
                    return Ok(Event::Key(key));
                }
                next => {
                    self.held = next;
                    return Ok(event);
                }
            }
        }
    }

    /// The key whose `ESC [` was read apart from the rest, which then comes as characters.
    /// None if it's a key no window uses.
    fn finish_sequence(&mut self) -> io::Result<Option<KeyEvent>> {
        let mut rest = String::new();
        while !rest.ends_with(|c| ('@'..='~').contains(&c)) {
            match (self.read)(Some(ESC_WAIT))? {
                Some(Event::Key(KeyEvent {
                    code: KeyCode::Char(c), ..
                })) => rest.push(c),
                other => {
                    self.held = other;
                    break;
                }
            }
        }
        let code = match rest.as_str() {
            "A" => KeyCode::Up,
            "B" => KeyCode::Down,
            "C" => KeyCode::Right,
            "D" => KeyCode::Left,
            "H" => KeyCode::Home,
            "F" => KeyCode::End,
            "3~" => KeyCode::Delete,
            _ => return Ok(None),
        };
        Ok(Some(code.into()))
    }
}

#[cfg(test)]
mod tests;
