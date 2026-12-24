//! What the hands never do, and what they do only with the user's own approval. Decided here, outside the model and just
//! before the input is sent, from what is really under the pointer or the caret.
use crate::{Act, Element, Point, Window};

/// Where an act would land.
#[derive(Clone, Debug, Default)]
pub struct Scene {
    /// The window under the point, or the one with the keyboard for text and keys.
    pub window: Option<Window>,
    /// The control under the point, or the one with the focus.
    pub element: Option<Element>,
    /// Text was typed since the last click, press or change of window.
    pub typed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    /// In Spanish, for the user: what would happen («pulsar «Enviar» en WhatsApp»).
    Review(String),
    /// For the model and the user: why it is never done.
    Refuse(String),
}

/// Processes never operated: terminals and shells (Aether and other agents live there), password managers, system prompts.
pub fn forbidden(process: &str, class: &str) -> bool { let _ = (process, class); todo!() }

pub fn judge(act: &Act<Point>, scene: &Scene) -> Verdict { let _ = (act, scene); todo!() }
