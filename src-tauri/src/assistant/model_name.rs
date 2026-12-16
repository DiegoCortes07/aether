//! Which model a name is about, whoever writes it: `claude-opus-5-5` (Claude Code), `antigravity/gemini-4-neon-xhigh`
//! (Gentle Shell), `GPT-6.3 Astra (Max)` (a benchmark's table). Pure, and read from the name alone, so a model released
//! tomorrow is understood without editing a list.

/// A model line (`claude opus`, `gpt astra`, `gemini neon`) and its version. Two names of the same model give the same one.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Name {
    pub line: String,
    pub version: (u16, u16),
}

impl Name {
    /// Who makes it, as far as the name says: the first word of the line.
    pub(crate) fn maker(&self) -> &str {
        self.line.split(' ').next().unwrap_or_default()
    }
}

/// Ids that say no version, with the model they serve now (docs/aether-providers.md).
const UNVERSIONED: [(&str, &str); 1] = [("deepseek-flash", "deepseek-v4.1-flash")];

/// The effort levels a name may end in or carry in parentheses, lowest first.
const LEVELS: [&str; 7] = ["minimal", "low", "medium", "high", "xhigh", "max", "ultra"];
/// The ones an id carries as a suffix. `max` is not one of them: `qwen4-max` is a model, not an effort.
const SUFFIXES: [&str; 4] = ["low", "medium", "high", "xhigh"];

/// The effort `text` names, in the spelling the catalogues use.
fn level(text: &str) -> Option<&'static str> {
    LEVELS.into_iter().find(|l| l.eq_ignore_ascii_case(text.trim()))
}

/// How high an effort is, for finding the nearest one a model offers.
pub(crate) fn level_rank(text: &str) -> Option<usize> {
    LEVELS.iter().position(|l| l.eq_ignore_ascii_case(text))
}

/// `qwen3.8` as its word and its number; a single letter before the number (`v4`, `k3`) is no word of the name.
fn numbered(token: &str) -> Option<(&str, &str)> {
    let at = token.find(|c: char| c.is_ascii_digit())?;
    let (word, number) = token.split_at(at);
    let plain = |part: &str| !part.is_empty() && part.len() <= 3 && part.bytes().all(|b| b.is_ascii_digit());
    let valid = match number.split_once('.') {
        Some((major, minor)) => plain(major) && plain(minor),
        None => plain(number),
    };
    (valid && word.bytes().all(|b| b.is_ascii_lowercase())).then_some((if word.len() > 1 { word } else { "" }, number))
}

/// The model `text` names and the effort it carries. `None` when it names no model line.
pub(crate) fn parse(text: &str) -> Option<(Name, Option<&'static str>)> {
    let text = text.rsplit('/').next().unwrap_or(text);
    let (head, note) = text.split_once('(').map_or((text, None), |(head, note)| (head, Some(note)));
    let mut effort = note.and_then(|note| note.split([',', ')']).find_map(level));
    let head = head.trim().to_ascii_lowercase();
    let head = UNVERSIONED.iter().find(|(id, _)| *id == head).map_or(head.as_str(), |(_, full)| full);
    let mut tokens: Vec<&str> = head.split(|c: char| !c.is_ascii_alphanumeric() && c != '.').filter(|t| !t.is_empty())
        // A release date is no part of the name: `claude-haiku-4-5-20251001`.
        .filter(|t| t.len() < 6 || !t.bytes().all(|b| b.is_ascii_digit()))
        .collect();
    if let Some(suffix) = tokens.last().and_then(|last| SUFFIXES.into_iter().find(|s| s == last)).filter(|_| tokens.len() > 1) {
        tokens.pop();
        effort = effort.or(Some(suffix));
    }
    let mut words: Vec<&str> = Vec::new();
    let mut version: Option<(u16, u16)> = None;
    let mut rest = tokens.into_iter().peekable();
    while let Some(token) = rest.next() {
        let Some((word, number)) = numbered(token).filter(|_| version.is_none()) else {
            words.push(token);
            continue;
        };
        if !word.is_empty() { words.push(word); }
        let (major, minor) = match number.split_once('.') {
            Some(parts) => parts,
            // `opus-5-5` writes 5.5 with a dash.
            None if token == number => (number, rest.next_if(|t| t.len() <= 2 && t.bytes().all(|b| b.is_ascii_digit())).unwrap_or("0")),
            None => (number, "0"),
        };
        version = Some((major.parse().ok()?, minor.parse().ok()?));
    }
    (!words.is_empty()).then(|| (Name { line: words.join(" "), version: version.unwrap_or_default() }, effort))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(text: &str) -> (String, (u16, u16), Option<&'static str>) {
        let (name, effort) = parse(text).unwrap_or_else(|| panic!("{text} names a model"));
        (name.line, name.version, effort)
    }

    #[test]
    fn an_id_and_a_benchmark_name_of_one_model_are_the_same_model() {
        for (id, shown) in [
            ("claude-opus-5-5", "Claude Opus 5.5 (Max)"), ("claude-bridge/claude-fable-5-2", "Claude Fable 5.2 (xHigh)"),
            ("gpt-6.3-astra", "GPT-6.3 Astra (Max)"), ("gpt-5.6-sol", "GPT-5.6 Sol (xHigh, Codex Harness)"),
            ("gemini-4-neon-xhigh", "Gemini 4 Neon (xHigh)"), ("antigravity/gemini-3-8-flash", "Gemini 3.8 Flash (High)"),
            ("claude-haiku-4-5-20251001", "Claude Haiku 4.5"), ("deepseek/deepseek-v4-pro", "DeepSeek-V4-Pro (High, 20260813)"),
            ("deepseek-flash", "DeepSeek-V4.1-Flash-20261017 (Max)"), ("opencode-go/kimi-k3.1-pro", "Kimi K3.1 Pro (Max)"),
            ("opencode-go/qwen4-max", "Qwen4-Max (xHigh)"), ("opencode-go/qwen3.8-max", "Qwen3.8-Max"), ("opencode-go/minimax-m4", "MiniMax-M4"),
            ("opencode-go/glm-5.4", "GLM-5.4 (Max)"), ("opencode-go/hy4", "Hy4"), ("github-copilot/claude-opus-5.5", "Claude Opus 5.5"),
        ] {
            assert_eq!(parse(id).map(|(n, _)| n), parse(shown).map(|(n, _)| n), "{id} and {shown}");
        }
    }

    #[test]
    fn the_line_the_version_and_the_effort_are_read_apart() {
        assert_eq!(named("gpt-6.3-astra"), ("gpt astra".into(), (6, 3), None));
        assert_eq!(named("gpt-6-luna"), ("gpt luna".into(), (6, 0), None));
        assert_eq!(named("claude-opus-5-5-high"), ("claude opus".into(), (5, 5), Some("high")), "Antigravity writes the effort in the id");
        assert_eq!(named("GPT-6.1 Sol (Medium)"), ("gpt sol".into(), (6, 1), Some("medium")));
        assert_eq!(named("opencode-go/qwen4-max"), ("qwen max".into(), (4, 0), None), "max is part of that name");
        assert_eq!(named("claude-opus-5-5").0.split(' ').next(), Some("claude"));
        assert_eq!(parse("claude-opus-5-5").unwrap().0.maker(), "claude");
    }

    #[test]
    fn different_lines_and_versions_stay_different_and_noise_names_nothing() {
        let name = |text: &str| parse(text).unwrap().0;
        for (a, b) in [("gpt-6.3-astra", "gpt-6.2-astra"), ("gpt-6.2-astra", "gpt-6.2-sol"), ("deepseek-v4-pro", "deepseek-flash"), ("glm-5.3", "glm-5.3-flash"),
            ("gemini-4-neon", "gemini-pro-orchestrator-neon"), ("opencode/hy4-flash-free", "opencode-go/hy4-flash")] {
            assert_ne!(name(a), name(b), "{a} is not {b}");
        }
        for text in ["", "/", "5.5", "(Max)", "4"] { assert_eq!(parse(text), None, "{text:?}"); }
        // Numbers no version has are kept as words, never a panic.
        assert_eq!(named("x-99999-y").0, "x 99999 y");
    }

    #[test]
    fn efforts_are_ordered() {
        assert!(level_rank("low") < level_rank("High") && level_rank("high") < level_rank("max"));
        assert_eq!(level_rank("persistent"), None);
    }
}
