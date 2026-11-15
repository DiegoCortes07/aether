//! The private buffer of the secret entry (`/key deepseek`, T10b; S9–S11).
//!
//! What is typed or pasted while the input bar asks for a key lives only here. It has no `Clone`, no `Display` and a
//! redacting `Debug` (neither the text nor its length), it is drawn as bullets, it is never part of an `Action`, and
//! it is overwritten and cleared when it is wiped or dropped. The only way out is `expose`, used once to hand the key to
//! the OS credential store.

use std::fmt;

/// Most characters kept; a key is far shorter, so anything longer is rejected by the format check anyway.
const MAX_CHARS: usize = 256;
/// What the bar draws for each character.
pub(super) const BULLET: char = '•';

#[derive(Default)]
pub(super) struct Secret(String);

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

impl Secret {
    /// One typed character; control characters are dropped.
    pub(super) fn push(&mut self, c: char) {
        if !c.is_control() && self.0.chars().count() < MAX_CHARS {
            self.0.push(c);
        }
    }

    /// Pasted text: control characters (newlines included) removed.
    pub(super) fn push_str(&mut self, text: &str) {
        text.chars().for_each(|c| self.push(c));
    }

    /// Removes the last character, overwriting its bytes first.
    pub(super) fn pop(&mut self) {
        let Some((at, _)) = self.0.char_indices().next_back() else { return };
        // SAFETY: zero bytes are valid UTF-8 and the tail is cut right after, so the string stays valid.
        unsafe { self.0.as_bytes_mut()[at..].fill(0) };
        self.0.truncate(at);
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The bullets that stand for the typed characters.
    pub(super) fn bullets(&self) -> String {
        std::iter::repeat_n(BULLET, self.0.chars().count()).collect()
    }

    /// The text, for the one call that stores it. Never log, draw or copy it.
    pub(super) fn expose(&self) -> &str {
        &self.0
    }

    /// Overwrites the whole buffer, then clears it.
    pub(super) fn wipe(&mut self) {
        // SAFETY: zero bytes are valid UTF-8.
        unsafe { self.0.as_bytes_mut().fill(0) };
        self.0.clear();
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.wipe();
    }
}

#[cfg(test)]
pub(in crate::tui) mod tests;
