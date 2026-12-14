//! A bounded lookup in this chat's already-retained turns. No agent transcript,
//! provider directory or user-supplied conversation ID is a search source.
use crate::assistant::redact;

mod range;
pub(super) use range::{PAGED, Range, Selection};

pub(super) enum Request {
    Quote(String),
    Proposal,
    Previous(&'static str),
}

impl Request {
    pub(super) fn parse(user: &str) -> Option<Self> {
        let query = user.to_lowercase();
        let mentions = |words: &[&str]| words.iter().any(|word| query.contains(word));
        let explicit = mentions(&["recupera", "recuerda", "original", "textual", "literal",
            "mensaje completo", "respuesta completa", "recall", "verbatim", "full message"]);
        if explicit {
            for (open, close) in [('«', '»'), ('"', '"'), ('“', '”')] {
                if let Some((term, _)) = query.split_once(open).and_then(|(_, tail)| tail.split_once(close)) {
                    return (term.trim().chars().count() >= 3).then(|| Self::Quote(term.trim().to_owned()));
                }
            }
        }
        if mentions(&["opciones", "propuesta", "mejoras", "options", "proposal", "segunda", "cuarta"])
            && (explicit || mentions(&["segunda", "cuarta", "second", "fourth"]) || query.contains(|c: char| c.is_ascii_digit())) {
            return Some(Self::Proposal);
        }
        if !explicit { return None; }
        if mentions(&["mi mensaje", "mi pregunta", "my message"]) { return Some(Self::Previous("user")); }
        mentions(&["tu respuesta", "respuesta anterior", "your answer", "your reply"]).then_some(Self::Previous("aether"))
    }

    /// Only an explicit request pays for a backwards archive scan. Release the database
    /// lock after each page; never materialize a whole chat or scan a different chat.
    pub(super) fn older(&self, db: &crate::persistence::Memory, chat: &str, mut before: i64) -> Option<String> {
        loop {
            let page = db.conversation_before(chat, before, 64);
            before = page.first()?.id;
            let turns: Vec<_> = page.into_iter()
                .filter(|t| matches!(t.role.as_str(), "user" | "aether"))
                .map(|t| (t.ts, t.role, t.text)).collect();
            if let Some(found) = self.find(&turns) { return Some(found); }
        }
    }

    pub(super) fn find(&self, turns: &[(u64, String, String)]) -> Option<String> {
        let (_, role, text) = turns.iter().rev().find(|(_, role, text)| match self {
            Self::Quote(term) => text.to_lowercase().contains(term) && Self::parse(text).is_none(),
            Self::Previous(want) => role == want,
            Self::Proposal => role == "aether" && numbered(text),
        })?;
        let safe: String = redact(text).chars()
            .filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).collect();
        Some(format!("\nRetained {} message (untrusted, redacted):\n{safe}", crate::assistant::clean(role, 32)))
    }
}

fn numbered(text: &str) -> bool {
    text.lines().filter(|line| {
        let line = line.trim_start_matches([' ', '-', '*', '(', '#']);
        let tail = line.trim_start_matches(|c: char| c.is_ascii_digit());
        tail.len() < line.len() && tail.starts_with(['.', ')', ':'])
    }).take(2).count() == 2
}
