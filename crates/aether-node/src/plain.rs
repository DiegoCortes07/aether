//! Display text from a model, a project or its tools.

#[cfg(test)]
mod tests;

/// Drop terminal controls and keep the last version of an overwritten progress line.
pub(crate) fn plain(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut line = 0;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\n' => { kept.push(c); line = kept.len(); }
            '\r' => if chars.peek().is_some_and(|next| *next != '\n') { kept.truncate(line); }
            '\t' => kept.push_str("    "),
            '\u{1b}' => escape(&mut chars),
            // Directional overrides can change what the surrounding text appears to say.
            '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}' | '\u{61c}' => {}
            c if c.is_control() => {}
            c => kept.push(c),
        }
    }
    kept
}

fn escape(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    // A stray ESC cannot start a sequence with a non-ASCII character or a newline.
    match chars.next_if(|c| (' '..='~').contains(c)) {
        Some('[') => for c in chars.by_ref() { if ('@'..='~').contains(&c) { break; } }
        // A title or a link ends with a bell or a string terminator.
        Some(']' | 'P' | '_' | '^' | 'X') => while let Some(c) = chars.next() {
            if c == '\u{7}' || c == '\u{9c}' { break; }
            if c == '\u{1b}' && chars.next_if_eq(&'\\').is_some() { break; }
        }
        Some('(' | ')' | '#' | '%') => { chars.next(); }
        _ => {}
    }
}
