//! Presets and keyboard/mouse controls for the wide Riel columns.
//!
//! Rendering reads an in-memory snapshot only. Call load_saved once during
//! TUI startup and persist only discrete changes or the end of a drag.

use std::io;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use serde_json::{json, Value};

use super::Panels;

const MIN_CENTER: u16 = 20;
const DEFAULT: Preference = Preference {
    preset: Preset::Conversation,
    left: 18,
    right: 18,
    restore_left: 18,
    restore_right: 18,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Preset {
    Conversation,
    Focus,
    Supervision,
    Reading,
    Development,
    Custom,
}

impl Preset {
    pub(crate) const ALL: [Self; 5] = [
        Self::Conversation,
        Self::Focus,
        Self::Supervision,
        Self::Reading,
        Self::Development,
    ];

    pub(crate) const fn ratios(self) -> (u8, u8, u8) {
        match self {
            Self::Conversation => (18, 64, 18),
            Self::Focus => (0, 100, 0),
            Self::Supervision => (28, 44, 28),
            Self::Reading => (0, 75, 25),
            Self::Development => (20, 55, 25),
            Self::Custom => (0, 100, 0),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Conversation => "conversation",
            Self::Focus => "focus",
            Self::Supervision => "supervision",
            Self::Reading => "reading",
            Self::Development => "development",
            Self::Custom => "custom",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "conversation" => Self::Conversation,
            "focus" => Self::Focus,
            "supervision" => Self::Supervision,
            "reading" => Self::Reading,
            "development" => Self::Development,
            "custom" => Self::Custom,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Preference {
    pub(crate) preset: Preset,
    pub(crate) left: u8,
    pub(crate) right: u8,
    restore_left: u8,
    restore_right: u8,
}

impl Default for Preference {
    fn default() -> Self {
        DEFAULT
    }
}

impl Preference {
    pub(crate) const fn ratios(self) -> (u8, u8, u8) {
        (self.left, 100 - self.left - self.right, self.right)
    }

    pub(crate) fn preset(preset: Preset) -> Self {
        let (left, _, right) = preset.ratios();
        Self {
            preset,
            left,
            right,
            restore_left: left.max(18),
            restore_right: right.max(18),
        }
    }

    fn from_value(value: &Value) -> Option<Self> {
        let preset = Preset::parse(value.get("preset")?.as_str()?)?;
        let left = u8::try_from(value.get("left")?.as_u64()?).ok()?;
        let right = u8::try_from(value.get("right")?.as_u64()?).ok()?;
        let restore_left = value
            .get("restore_left")
            .and_then(Value::as_u64)
            .and_then(|v| u8::try_from(v).ok())
            .unwrap_or(left.max(18));
        let restore_right = value
            .get("restore_right")
            .and_then(Value::as_u64)
            .and_then(|v| u8::try_from(v).ok())
            .unwrap_or(right.max(18));
        if left > 80
            || right > 80
            || u16::from(left) + u16::from(right) > 100
            || 100 - u16::from(left) - u16::from(right) < MIN_CENTER
            || restore_left > 80
            || restore_right > 80
        {
            return None;
        }
        Some(Self {
            preset,
            left,
            right,
            restore_left,
            restore_right,
        })
    }

    fn to_value(self) -> Value {
        json!({
            "preset": self.preset.name(), "left": self.left, "right": self.right,
            "restore_left": self.restore_left, "restore_right": self.restore_right
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Left,
    Right,
}

#[cfg(test)]
thread_local! {
    static CURRENT: std::cell::Cell<Preference> = const { std::cell::Cell::new(DEFAULT) };
}

#[cfg(not(test))]
fn current_lock() -> &'static std::sync::RwLock<Preference> {
    static CURRENT: std::sync::OnceLock<std::sync::RwLock<Preference>> = std::sync::OnceLock::new();
    CURRENT.get_or_init(|| std::sync::RwLock::new(DEFAULT))
}

/// Reads the currently active split without filesystem I/O.
pub(crate) fn current() -> Preference {
    #[cfg(test)]
    return CURRENT.with(std::cell::Cell::get);
    #[cfg(not(test))]
    return *current_lock()
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
}

fn replace(value: Preference) {
    #[cfg(test)]
    CURRENT.with(|cell| cell.set(value));
    #[cfg(not(test))]
    {
        *current_lock()
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = value;
    }
}

/// Loads and validates the optional preference at startup; invalid data falls back safely.
pub(crate) fn load_saved() {
    let saved = super::super::settings::saved_columns()
        .as_ref()
        .and_then(Preference::from_value)
        .unwrap_or_default();
    replace(saved);
}

/// Selects one of the named presets and persists it. Concentration keeps what it hid, so leaving it brings that back.
pub(crate) fn select(preset: Preset) -> io::Result<()> {
    let value = if preset == Preset::Focus { concentrated(current()) } else { Preference::preset(preset) };
    replace(value);
    super::super::settings::save_columns(&value.to_value())
}

/// Whether only the conversation is on screen: the concentration preset, not a pair of columns folded by hand, which
/// keeps the row over the chat and the key hints.
pub(crate) fn focused() -> bool {
    current().preset == Preset::Focus
}

/// Enters concentration, or leaves it for the columns that were there. Saved like any other choice of columns.
pub(crate) fn toggle_focus() -> io::Result<()> {
    let now = current();
    let value = if now.preset == Preset::Focus { restored(now) } else { concentrated(now) };
    replace(value);
    super::super::settings::save_columns(&value.to_value())
}

/// Concentration over `from`, whose columns it remembers; over itself it changes nothing.
fn concentrated(from: Preference) -> Preference {
    if from.preset == Preset::Focus {
        return from;
    }
    Preference { restore_left: from.left, restore_right: from.right, ..Preference::preset(Preset::Focus) }
}

/// The columns concentration was entered from, under the name they have; the conversation's own when it hid none.
fn restored(focus: Preference) -> Preference {
    let sides = (focus.restore_left, focus.restore_right);
    if sides == (0, 0) {
        return DEFAULT;
    }
    Preset::ALL.into_iter().map(Preference::preset).find(|known| (known.left, known.right) == sides)
        .unwrap_or(Preference { preset: Preset::Custom, left: sides.0, right: sides.1, restore_left: sides.0.max(18), restore_right: sides.1.max(18) })
}

/// Whether `handle_key` has something to do with `key`: what the loop asks before it takes the key from the chat.
pub(crate) fn is_key(key: KeyEvent) -> bool {
    match key.code {
        KeyCode::F(7) => key.modifiers.is_empty(),
        KeyCode::Char('1'..='5' | '[' | ']') => key.modifiers == KeyModifiers::ALT,
        _ => false,
    }
}

/// Keyboard shortcuts: Alt+1…5 select presets; Alt+[ and Alt+] toggle the side columns. Alt+2 and F7 enter and leave
/// concentration with the same key (F7 for a terminal that keeps Alt and the digits for itself).
/// Returns None for an unrelated key, or the persistence result for a handled key.
pub(crate) fn handle_key(key: KeyEvent) -> Option<io::Result<()>> {
    if key.code == KeyCode::F(7) && key.modifiers.is_empty() {
        return Some(toggle_focus());
    }
    if !key.modifiers.contains(KeyModifiers::ALT) {
        return None;
    }
    let preset = match key.code {
        KeyCode::Char('1') => Some(Preset::Conversation),
        KeyCode::Char('2') => return Some(toggle_focus()),
        KeyCode::Char('3') => Some(Preset::Supervision),
        KeyCode::Char('4') => Some(Preset::Reading),
        KeyCode::Char('5') => Some(Preset::Development),
        _ => None,
    };
    if let Some(preset) = preset {
        return Some(select(preset));
    }
    match key.code {
        KeyCode::Char('[') => Some(toggle(Side::Left)),
        KeyCode::Char(']') => Some(toggle(Side::Right)),
        _ => None,
    }
}

/// Collapses a visible side or restores its last nonzero share.
pub(crate) fn toggle(side: Side) -> io::Result<()> {
    let value = toggled(current(), side);
    replace(value);
    super::super::settings::save_columns(&value.to_value())
}

fn toggled(mut value: Preference, side: Side) -> Preference {
    match side {
        Side::Left if value.left > 0 => {
            value.restore_left = value.left;
            value.left = 0;
        }
        // Concentration entered from a hidden column remembers none to give back: its usual share, then.
        Side::Left => value.left = if value.restore_left == 0 { DEFAULT.left } else { value.restore_left },
        Side::Right if value.right > 0 => {
            value.restore_right = value.right;
            value.right = 0;
        }
        Side::Right => value.right = if value.restore_right == 0 { DEFAULT.right } else { value.restore_right },
    }
    value.preset = Preset::Custom;
    normalize(value, side)
}

fn normalize(mut value: Preference, changed: Side) -> Preference {
    let max_side = 100 - MIN_CENTER as u8;
    if u16::from(value.left) + u16::from(value.right) > u16::from(max_side) {
        match changed {
            Side::Left => value.left = max_side.saturating_sub(value.right),
            Side::Right => value.right = max_side.saturating_sub(value.left),
        }
    }
    value
}

/// Finds a visible column divider from the stable panel rectangles.
pub(crate) fn divider_at(panels: &Panels, x: u16) -> Option<Side> {
    if super::floats(panels) {
        None
    } else if panels.radar.width > 0 && x == panels.aether.x.saturating_sub(1) {
        Some(Side::Left)
    } else if panels.quota.height > 1 && x == panels.aether.right() {
        Some(Side::Right)
    } else {
        None
    }
}

/// Tracks a mouse drag; call begin on a divider and move_to while held, then finish on release.
#[derive(Default, Debug)]
pub(crate) struct DragState(Option<Side>);

impl DragState {
    pub(crate) fn begin(&mut self, panels: &Panels, x: u16) -> bool {
        self.0 = divider_at(panels, x);
        self.0.is_some()
    }

    pub(crate) fn move_to(&self, area: Rect, x: u16) -> bool {
        let Some(side) = self.0 else { return false };
        if area.width == 0 || x < area.x || x >= area.x.saturating_add(area.width) {
            return false;
        }
        let percent = (u32::from(x.saturating_sub(area.x)) * 100 / u32::from(area.width)) as u8;
        let mut value = current();
        value.preset = Preset::Custom;
        match side {
            Side::Left => {
                value.left = percent.min(80_u8.saturating_sub(value.right));
                if value.left > 0 {
                    value.restore_left = value.left;
                }
            }
            Side::Right => {
                value.right = (100 - percent).min(80_u8.saturating_sub(value.left));
                if value.right > 0 {
                    value.restore_right = value.right;
                }
            }
        }
        replace(normalize(value, side));
        true
    }

    /// Persists only once after the drag, never in the render loop.
    pub(crate) fn finish(&mut self) -> io::Result<()> {
        if self.0.take().is_some() {
            let value = current();
            super::super::settings::save_columns(&value.to_value())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
