//! Explicit launch options come from the user turn, not from a model's guess.
use super::protocol::Call;
use crate::assistant::actions::launch;

const GENTLE: &str = "gentle-shell";
const LAUNCH_WORDS: &[&str] = &[
    "crea", "crear", "créame", "creame", "inicia", "iniciar", "iníciame", "abre", "abrir",
    "lanza", "lanzar", "lánzame", "arranca", "arrancar", "despacha", "despachar",
    "create", "start", "open", "launch", "spawn", "dispatch",
];

/// Recognize explicit launch clauses, not status questions or quoted downstream instructions.
/// Keep the name's case and reject conflicting choices instead of guessing.
pub(super) fn parse(user: &str) -> Result<Option<String>, String> {
    if user.trim_start().starts_with('/') { return Ok(None); }
    let mut words = user.split(|c: char| !is_word_char(c))
        .filter(|s| !s.is_empty());
    let Some(verb) = words.find(|w| LAUNCH_WORDS.contains(&w.to_lowercase().as_str())) else { return Ok(None) };
    let before_verb = &user[..verb.as_ptr() as usize - user.as_ptr() as usize];
    if before_verb.contains(['"', '“', '«', '`', '\'', '‘', ':']) || before_verb.to_lowercase().split_whitespace()
        .any(|w| matches!(w, "dile" | "pídele" | "tell" | "ask" | "no" | "not" | "cómo" | "how")) {
        return Ok(None);
    }
    let mut gentle = false;
    let mut negated = false;
    let mut rest = &user[before_verb.len() + verb.len()..];
    while let Some(token) = rest.trim_start_matches(|c: char| c != '\n' && c.is_whitespace()).chars().next() {
        rest = rest.trim_start_matches(|c: char| c != '\n' && c.is_whitespace());
        if matches!(token, '\n' | ';') { break; }
        if let Some(close) = closing_quote(token) {
            let Some((quoted, remaining)) = rest[token.len_utf8()..].split_once(close) else { break };
            if gentle || !is_gentle_program(quoted) { break; }
            gentle = true;
            negated = false;
            rest = remaining;
            continue;
        }
        let end = rest.find(|c: char| !is_word_char(c)).unwrap_or(rest.len());
        if end == 0 {
            if matches!(token, ',' | '.' | '?' | '!') { negated = false; }
            rest = &rest[token.len_utf8()..];
            continue;
        }
        let (word, remaining) = rest.split_at(end);
        rest = remaining;
        match word.to_ascii_lowercase().as_str() {
            GENTLE => { gentle = true; negated = false; }
            "gentle" => {
                // Only a contiguous program label counts, not words on either side of a quote.
                let next = rest.trim_start_matches([' ', '\t']);
                let end = next.find(|c: char| !is_word_char(c)).unwrap_or(next.len());
                if next[..end].eq_ignore_ascii_case("shell") {
                    gentle = true;
                    rest = &next[end..];
                }
                negated = false;
            }
            "sin" | "without" | "no" | "ni" => negated = true,
            "el" | "la" | "un" | "una" | "the" | "a" | "an" => {}
            "profile" | "perfil" if gentle => {
                if negated {
                    negated = false;
                    continue;
                }
                let (name, quoted, remaining) = take_name(rest.trim_start().trim_start_matches([':', '=']).trim_start())?;
                if !quoted && is_non_profile_word(name) {
                    continue;
                }
                let options = launch::validate(GENTLE, "", "", name)?;
                return parse_remaining(remaining, options.profile);
            }
            _ => negated = false,
        }
    }
    Ok(None)
}

fn parse_remaining(mut rest: &str, mut named: Option<String>) -> Result<Option<String>, String> {
    // Only adjacent, explicit alternative profile clauses can conflict with the first one.
    while let Some((word, tail)) = rest.trim_start_matches(|c: char| c.is_whitespace() || c == ',').split_once(char::is_whitespace) {
        rest = tail;
        match word.to_ascii_lowercase().as_str() {
            "con" | "with" | "and" | "y" | "o" | "or" => continue,
            "profile" | "perfil" => {
                let (name, quoted, tail) = take_name(rest.trim_start().trim_start_matches([':', '=']).trim_start())?;
                if !quoted && is_non_profile_word(name) { break; }
                let profile = launch::validate(GENTLE, "", "", name)?.profile;
                if profile != named { return Err("Nombraste más de un perfil de Gentle Shell; indica cuál quieres usar.".into()); }
                named = profile;
                rest = tail;
            }
            _ => break,
        }
    }
    Ok(named)
}

/// Connectors, articles and negations that can follow `"perfil"` in prose (e.g. `"sin el perfil ni el modelo"`)
/// and must never be mistaken for an unquoted Gentle Shell profile name.
fn is_non_profile_word(word: &str) -> bool {
    matches!(
        word.to_ascii_lowercase().as_str(),
        "ni" | "o" | "y" | "sin" | "con" | "no" | "el" | "la" | "los" | "las" | "un" | "una"
            | "para" | "por" | "en" | "que" | "and" | "or" | "nor" | "without" | "with" | "the" | "a" | "for" | "in"
    )
}

fn is_word_char(c: char) -> bool { c.is_alphanumeric() || matches!(c, '-' | '_') }

fn is_gentle_program(text: &str) -> bool {
    text.trim().eq_ignore_ascii_case(GENTLE) || text.trim().eq_ignore_ascii_case("gentle shell")
}

fn closing_quote(first: char) -> Option<char> {
    match first {
        '«' => Some('»'), '“' => Some('”'), '‘' => Some('’'),
        '\'' | '"' | '`' => Some(first), _ => None,
    }
}

fn take_name(rest: &str) -> Result<(&str, bool, &str), String> {
    let missing = || "Falta el nombre del perfil de Gentle Shell.".to_owned();
    let mut rest = rest.trim_start();
    // Skip optional Spanish/English preposition before an unquoted profile name ("con el profile de solo gemini").
    for prep in ["de ", "of ", "del "] {
        if rest.len() > prep.len() && rest[..prep.len()].eq_ignore_ascii_case(prep) {
            rest = rest[prep.len()..].trim_start();
            break;
        }
    }
    let first = rest.chars().next().ok_or_else(missing)?;
    let (name, quoted, remaining) = if let Some(end) = closing_quote(first) {
        let (q, rem) = rest[first.len_utf8()..].split_once(end).ok_or_else(|| "Cierra las comillas del nombre de perfil de Gentle Shell.".to_owned())?;
        (q, true, rem)
    } else {
        let end = rest.find(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '?' | '!')).unwrap_or(rest.len());
        let (word, after_first) = rest.split_at(end);
        let trimmed_after = after_first.trim_start_matches([' ', '\t']);
        let next_end = trimmed_after.find(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '?' | '!')).unwrap_or(trimmed_after.len());
        let next_word = trimmed_after[..next_end].strip_suffix('.').unwrap_or(&trimmed_after[..next_end]);
        if word.eq_ignore_ascii_case("solo") && next_word.eq_ignore_ascii_case("gemini") {
            let total_len = (trimmed_after.as_ptr() as usize - rest.as_ptr() as usize) + next_end;
            let (two_words, rem) = rest.split_at(total_len);
            (two_words.strip_suffix('.').unwrap_or(two_words), false, rem)
        } else {
            (word.strip_suffix('.').unwrap_or(word), false, after_first)
        }
    };
    if name.trim().is_empty() { return Err(missing()); }
    Ok((name, quoted, remaining))
}

/// Keep the explicit choice through a task clarification, but do not make it a conversation-wide default.
pub(super) fn for_turn(user: &str, history: &[(String, String)]) -> Result<Option<String>, String> {
    if let Some(profile) = parse(user)? { return Ok(Some(profile)); }
    if user.trim_start().starts_with('/') { return Ok(None); }
    if let [.., (request_role, request), (reply_role, reply)] = history {
        if request_role == "user" && reply_role == "aether" && reply.contains("¿Qué tarea quieres que haga el agente?") {
            return parse(request);
        }
    }
    Ok(None)
}

/// Bind the choice on either launch tool, irrespective of which one the model selected.
/// Do not accept a different program or profile, even if that profile is otherwise valid.
pub(super) fn bind(call: &mut Call, name: &str) -> Result<(), String> {
    if !matches!(call.tool.as_str(), "start_agent" | "dispatch_mission") { return Ok(()) }
    for (key, expected) in [("program", GENTLE), ("profile", name)] {
        if call.args.get(key).is_some_and(|v| !v.is_null() && v.as_str().is_none_or(|s| !s.trim().is_empty() && s.trim() != expected)) {
            return Err(format!("El usuario pidió Gentle Shell con perfil «{name}»; no se puede sustituir el programa ni el perfil."));
        }
    }
    let args = call.args.as_object_mut().ok_or("Faltan los argumentos del inicio de agente.")?;
    args.insert("program".into(), GENTLE.into());
    args.insert("profile".into(), name.into());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_ignores_negated_profile_clauses_and_conjunction_stop_words() {
        for benign in [
            "Crea un agente de gentle shell sin el perfil ni el modelo",
            "Inicia gentle-shell sin perfil",
            "Abre gentle shell without profile or model",
            "Crea un agente de gentle shell; el host arrancó sin el perfil ni el modelo",
            "Inicia gentle shell y revisa el perfil ni el modelo",
        ] {
            assert_eq!(parse(benign), Ok(None), "{benign}");
        }
    }

    #[test]
    fn parse_still_extracts_explicit_unquoted_and_quoted_profiles() {
        assert_eq!(parse("Crea un agente de gentle shell con profile codex-only, sin tarea"), Ok(Some("codex-only".into())));
        assert_eq!(parse("Crea un agente de gentle shell con el profile de solo gemini, sin tarea"), Ok(Some("gemini-only".into())));
        assert_eq!(parse("Crea un agente de «Gentle Shell» con perfil 'codex-only'"), Ok(Some("codex-only".into())));
    }
}
