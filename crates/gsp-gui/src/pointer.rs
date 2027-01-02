//! Decides once, when a button goes down, whether the user or the program owns
//! the gesture. Each button keeps its owner until it comes up.
use gsp_terminal::{MouseAction, MouseButton, MouseMods, Screen};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

pub struct Pointer {
    pub cell: (u16, u16),
    /// Pixels from the top left cell, for programs that ask for them.
    pub position: (f32, f32),
    pub mods: MouseMods,
    pub act: Act,
}

pub enum Act {
    Down {
        button: MouseButton,
        clicks: usize,
    },
    Move {
        pressed: Option<MouseButton>,
    },
    Up {
        button: MouseButton,
        copy: bool,
    },
    /// Whole columns and lines. Positive is left and up.
    Wheel(isize, isize),
}

#[derive(Clone, Copy, PartialEq)]
enum Owner {
    User,
    Program,
}

#[derive(Default)]
pub struct Gestures {
    /// No program is left to own a gesture.
    pub ended: bool,
    held: Vec<(MouseButton, Owner)>,
    /// The last cell of the user's selection.
    drag: Option<(u16, u16)>,
}

/// What a pointer event leaves to do.
pub enum Outcome {
    Send(Vec<u8>),
    CopySelection,
}

impl Gestures {
    /// The click that opens a link never reaches the program.
    pub fn open_link(&mut self) {
        self.drag = None;
        self.hold(MouseButton::Left, Owner::User);
    }

    /// Something else changed the selection, so a drag must not extend it.
    pub fn stop_selecting(&mut self) {
        self.drag = None;
    }

    fn hold(&mut self, button: MouseButton, owner: Owner) {
        self.release(button);
        self.held.push((button, owner));
    }

    fn release(&mut self, button: MouseButton) -> Option<Owner> {
        let at = self.held.iter().position(|(held, _)| *held == button)?;
        Some(self.held.remove(at).1)
    }

    pub fn handle(&mut self, screen: &mut Screen, pointer: Pointer) -> Result<Outcome> {
        let (x, y) = pointer.cell;
        let program =
            !self.ended && !pointer.mods.contains(MouseMods::SHIFT) && screen.tracks_mouse()?;
        let mut sent = Vec::new();
        let mut report = |screen: &mut Screen, action, button| -> Result<()> {
            // Shift keeps a press for the user, but must not hide a release.
            let mods = pointer.mods.difference(MouseMods::SHIFT);
            let (x, y) = pointer.position;
            sent.extend(
                screen
                    .mouse(action, button, mods, x, y)?
                    .unwrap_or_default(),
            );
            Ok(())
        };
        match pointer.act {
            Act::Down { button, clicks } => {
                let left = button == MouseButton::Left;
                if left {
                    self.drag = None;
                }
                if program {
                    self.hold(button, Owner::Program);
                    report(screen, MouseAction::Press, Some(button))?;
                } else {
                    self.hold(button, Owner::User);
                    if left {
                        self.drag = Some((x, y));
                        screen.press(x, y, clicks)?;
                    }
                }
            }
            Act::Move { pressed } => {
                // The window can miss a release, such as when it loses focus.
                if pressed.is_none() {
                    self.held.retain(|(_, owner)| *owner == Owner::Program);
                }
                if let Some(last) = self.drag
                    && pressed == Some(MouseButton::Left)
                {
                    if last != (x, y) {
                        self.drag = Some((x, y));
                        screen.drag(x, y)?;
                    }
                } else if program && !self.held.iter().any(|(_, owner)| *owner == Owner::User) {
                    report(screen, MouseAction::Motion, pressed)?;
                }
            }
            Act::Up { button, copy } => {
                let selected = button == MouseButton::Left && self.drag.take().is_some();
                if self.release(button) == Some(Owner::Program) {
                    report(screen, MouseAction::Release, Some(button))?;
                }
                if selected && copy {
                    return Ok(Outcome::CopySelection);
                }
            }
            Act::Wheel(columns, lines) if program => {
                for (n, positive, negative) in [
                    (lines, MouseButton::Four, MouseButton::Five),
                    (columns, MouseButton::Six, MouseButton::Seven),
                ] {
                    let button = if n > 0 { positive } else { negative };
                    for _ in 0..n.unsigned_abs() {
                        report(screen, MouseAction::Press, Some(button))?;
                    }
                }
            }
            Act::Wheel(_, 0) => (),
            Act::Wheel(_, lines) => sent = screen.wheel(-lines)?.unwrap_or_default(),
        }
        Ok(Outcome::Send(sent))
    }
}
