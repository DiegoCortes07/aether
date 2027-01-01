//! Identify a standalone read request and preserve its subject and scope before choosing tools.
use super::prefetch;

const MAX_TERMS: usize = 3;

pub(super) enum Request {
    File { path: String, basename_fallback: bool },
    Search { decision: bool, meetings: bool, both: bool, scope: Option<String>, terms: Vec<String> },
}

pub(super) fn fold(text: &str) -> String {
    text.to_lowercase().chars().map(|c| match c {
        'á' => 'a', 'é' => 'e', 'í' => 'i', 'ó' => 'o', 'ú' | 'ü' => 'u', _ => c,
    }).collect()
}

fn quoted(text: &str) -> impl Iterator<Item = &str> {
    text.split('`').skip(1).step_by(2)
        .chain(text.split('"').skip(1).step_by(2))
        .chain(text.split('«').skip(1).filter_map(|part| part.split_once('»').map(|(value, _)| value)))
        .chain(text.split('“').skip(1).filter_map(|part| part.split_once('”').map(|(value, _)| value)))
}

fn looks_like_file(text: &str) -> bool {
    if text.contains("://") { return false; }
    let name = text.rsplit(['/', '\\']).next().unwrap_or_default();
    name.rsplit_once('.').is_some_and(|(_, ext)| !ext.is_empty() && ext.chars().all(|c| c.is_ascii_alphanumeric()))
        || ["readme", "makefile", "dockerfile", "license", "gemfile"].iter().any(|n| name.eq_ignore_ascii_case(n))
        || (name.contains('-') && name.to_ascii_lowercase().starts_with("adr-"))
}

/// A project qualifier belongs to the requested file, not to the held conversation.
/// Do not treat ordinary follow-ups ("de este proyecto") or presentation hints
/// ("en tres líneas") as a request to discover another project.
pub(super) fn file_project(user: &str, path: &str) -> Option<String> {
    let (_, after) = user.split_once(path)?;
    let after = after.trim_start_matches(['`', '"', '»', '”']).trim();
    let clause = fold(after.split([',', ':', '!', '?']).next()?);
    let subject = [
        "del proyecto ", "del repositorio ", "del repo ", "en el proyecto ", "en el repositorio ",
        "in the project ", "in project ", "from the project ", "of the project ", "de ", "from ", "of ",
    ].iter().find_map(|&prefix| clause.strip_prefix(prefix))?;
    let subject = subject.trim_matches(|c: char| !c.is_alphanumeric());
    let first = subject.split_whitespace().next()?;
    if matches!(first, "este" | "esta" | "aqui" | "nuevo" | "forma" | "manera" | "principio" | "this" | "here"
        | "mi" | "nuestro" | "my" | "our" | "arriba" | "corrido" | "inicio" | "punta" | "top" | "start")
        // «de una vez», «de la raíz», «de la carpeta principal»: how or where to read, not another project.
        || ["una vez", "una pasada", "la raiz", "la carpeta", "el directorio", "the root", "the folder"].iter().any(|lead| subject.starts_with(lead))
        || matches!(subject, "actual" | "proyecto" | "repositorio" | "current project")
        || subject.chars().count() > 80 { return None; }
    Some(subject.to_owned())
}

const ACTIONS: &[&str] = &[
    "edita", "editar", "modifica", "modificar", "cambia", "cambiar", "actualiza", "actualizar", "corrige",
    "corregir", "arregla", "arreglar", "implementa", "implementar", "agrega", "anade", "borra", "elimina",
    "crea", "crear", "haz", "hagas", "ejecuta", "ejecutar", "instala", "instalar", "termina", "terminar", "completa", "completar",
    "lanza", "lanzar", "delega", "delegar", "despacha", "envia", "sube",
    "edit", "modify", "change", "update", "fix", "implement", "add", "delete", "remove", "create", "run",
    "launch", "delegate", "dispatch", "send", "upload", "commit", "push", "merge",
];

fn unquoted(text: &str) -> String {
    let mut close = None;
    text.chars().map(|c| {
        if let Some(mark) = close {
            if c == mark { close = None; }
            ' '
        } else if let Some(mark) = match c { '`' | '"' => Some(c), '«' => Some('»'), '“' => Some('”'), _ => None } {
            close = Some(mark);
            ' '
        } else { c }
    }).collect()
}

fn compound(text: &str) -> bool {
    let phrases = ["all projects", "both projects", "multiple projects", "across projects", "all worktrees", "and project", "and worktree",
        "todos los proyectos", "ambos proyectos", "varios proyectos", "todos los worktrees", "ambos worktrees", "y el proyecto", "y el worktree"];
    if phrases.iter().any(|phrase| text.contains(phrase)) { return true; }
    let words: Vec<_> = text.split(|c: char| !c.is_alphanumeric() && !"._-/\\".contains(c))
        .filter(|word| !word.is_empty()).collect();
    let action = |verb: &str| {
        ACTIONS.contains(&verb) || ["los", "las", "les", "lo", "la", "le", "me", "te", "se"].iter()
            .any(|suffix| verb.strip_suffix(suffix).is_some_and(|stem| ACTIONS.contains(&stem)))
    };
    words.windows(2).any(|pair| {
        let verb = pair[1].trim_end_matches('.');
        matches!(pair[0], "y" | "e" | "and" | "luego" | "despues" | "then" | "finally" | "finalmente")
            && (action(verb) || ["resume", "summarize", "summarise", "explica", "explain", "busca", "search", "find"].contains(&verb))
    }) || text.split([',', '.', '!', '?']).skip(1).any(|clause| {
        clause.split_whitespace().next().is_some_and(action)
    })
}

/// Explicitly local scope is also a veto on public research, even in a mixed request.
pub(super) fn local_scope(input: &str) -> bool {
    let text = fold(input);
    ["documentacion local", "documentos locales", "local documentation", "local docs", "local files",
        "archivos locales", "en el proyecto", "en este proyecto", "en el repositorio", "in the project", "in this project",
        "in the repository", "in this repository"].iter().any(|phrase| text.contains(phrase))
}

pub(super) fn request(user: &str) -> Option<Request> {
    if user.len() > 800 || user.contains(['\r', '\n', ';']) || prefetch::asks_about_an_agent(user) { return None; }
    let lower = fold(user);
    let mut text = lower.trim_matches(|c: char| c.is_whitespace() || c == '¿' || c == '?');
    for prefix in ["por favor ", "puedes ", "podrias ", "please ", "can you ", "could you "] {
        if let Some(tail) = text.strip_prefix(prefix) { text = tail; }
    }
    // Source names are data. Recognize an action only at a clause boundary, outside quoted names.
    let outside = unquoted(user);
    if compound(&fold(&outside)) { return None; }
    if [
        "en internet", "en la web", "por internet", "salir a internet", "sal a internet",
        "en google", "en linkedin", "en wikipedia", "en youtube", "en reddit",
        "on the web", "on the internet", "on google", "on linkedin", "on wikipedia", "online", "web research",
    ].iter().any(|word| text.contains(word)) {
        return None;
    }
    let explain = ["explica ", "explicame ", "explicar ", "que hace ", "que contiene ", "explain ",
        "what does ", "what is in ", "describe ", "lee ", "read "].iter().any(|prefix| text.starts_with(prefix));
    let why = ["por que ", "why ", "cual fue ", "what was ", "what is ", "what architecture ", "que decision "].iter().any(|prefix| text.starts_with(prefix));
    let decision = (explain || why) && ["decision", "decisions", "decisiones", "adr", "architecture rationale", "architectural choice", "architecture choice"]
        .iter().any(|word| text.split(|c: char| !c.is_alphanumeric()).any(|token| token == *word) || (word.contains(' ') && text.contains(word)))
        || ["why did we choose ", "why was it decided ", "por que se eligio ", "por que elegimos "].iter().any(|head| text.starts_with(head));
    let find = ["busca ", "buscame ", "buscar ", "encuentra ", "investiga ", "donde ", "search ", "look ", "find ", "where ", "research "]
        .iter().any(|prefix| text.starts_with(prefix));
    // Locating a file is a question for the model's available tools, not a request
    // to pre-read a guessed source and stop before it can inspect the workspace.
    if ["donde esta ", "donde se encuentra ", "where is ", "where's "].iter().any(|prefix| text.starts_with(prefix)) {
        return None;
    }
    let summarize = ["resume ", "resumeme ", "resumir ", "summarize ", "summarise ", "give me a summary "]
        .iter().any(|prefix| text.starts_with(prefix));
    let mut paths = Vec::new();
    // A quoted name following a location preposition can be an extensionless folder.
    for part in quoted(user) {
        if user.find(part).is_some_and(|at| {
            let before = fold(user[..at].trim_end_matches(['`', '"', '«', '“']).trim_end());
            [" in", " en", " in folder", " in the folder", " en la carpeta"].iter().any(|marker| before.ends_with(marker))
        }) && !paths.contains(&part) { paths.push(part); }
    }
    let plain = outside.split(|c: char| c.is_whitespace() || c == ',').map(|part| part.trim_matches(['\'', '(', ')', '[', ']', ',', ':', '?', '¿', '!']).trim_end_matches('.'));
    for part in quoted(user).chain(plain) {
        if !part.contains("://") && (looks_like_file(part.trim_end_matches([' ', '.'])) || part.contains(['/', '\\'])) && !paths.contains(&part) {
            paths.push(part);
        }
    }
    // A limiting phrase names a location even when its final component has no slash or extension.
    // Unknown/multi-word unquoted scope is not permission to search the whole project.
    if ["solo en ", "solamente en ", "únicamente en ", "only in ", "only under "].iter().any(|m| lower.contains(&fold(m))) && paths.is_empty() {
        let words: Vec<_> = user.split_whitespace().collect();
        let [.., only, prep, name] = words.as_slice() else { return None };
        if !matches!(fold(only).as_str(), "solo" | "solamente" | "unicamente" | "only") || !matches!(fold(prep).as_str(), "en" | "in" | "under") { return None; }
        let name = name.trim_end_matches(['.', '?', '!']);
        if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.')) { return None; }
        paths.push(name);
    }
    // Never silently pick one of several explicitly named sources or scopes.
    if paths.len() > 1 { return None; }
    let chosen = paths.first().copied();
    if let Some(path) = chosen.filter(|p| looks_like_file(p.trim_end_matches([' ', '.']))) {
        if explain || decision || find || summarize {
            return Some(Request::File { path: path.to_owned(), basename_fallback: explain && !find });
        }
    }
    let local = local_scope(text) || (!text.starts_with("research ") && !text.starts_with("investiga ")
        && ["documentacion", "documentos", "documentation", "docs"].iter().any(|word| text.contains(word)));
    if !decision && !((find || summarize) && (local || chosen.is_some())) { return None; }
    // An explicitly named folder is a restriction, not a query term. Unknown folder syntax stays on the ordinary path.
    let scope = chosen.map(|path| path.replace('\\', "/"));
    if scope.is_none() && ["carpeta ", "folder ", "directory ", "subdirectorio "].iter().any(|prefix| text.contains(prefix)) { return None; }
    let meetings = ["reuniones", "actas", "meetings", "minutes", "meeting notes"].iter().any(|word| text.contains(word));
    let both = meetings && ["documentacion", "documentos", "documentation", "docs"].iter().any(|word| text.contains(word));

    let mut terms: Vec<_> = quoted(user).filter(|q| Some(*q) != chosen).map(str::trim)
        .filter(|s| (3..=100).contains(&s.chars().count())).map(str::to_owned).take(MAX_TERMS).collect();
    if find && terms.is_empty() {
        // “Busca Estado de Pago en …” names one subject, not three independent matches.
        let words: Vec<_> = user.split_whitespace().collect();
        let start = words.iter().position(|w| matches!(fold(w).as_str(), "busca" | "buscar" | "encuentra" | "find" | "search"));
        if let Some(start) = start {
            let mut topic = &words[start + 1..];
            if topic.first().is_some_and(|w| w.eq_ignore_ascii_case("for")) { topic = &topic[1..]; }
            if let Some(end) = topic.iter().position(|w| matches!(fold(w).as_str(), "en" | "in" | "under")) {
                let phrase = topic[..end].join(" ");
                if (3..=100).contains(&phrase.chars().count()) { terms.push(phrase); }
            }
        }
    }
    if terms.is_empty() && (summarize || find) {
        let subject = chosen.map_or_else(|| user.to_owned(), |scope| user.replace(scope, " "));
        let mut rest = subject.as_str();
        let mut phrase = None;
        while let Some((word, tail)) = rest.trim_start().split_once(char::is_whitespace) {
            rest = tail;
            if ["sobre", "about", "on"].contains(&fold(word).as_str()) {
                let topic = tail.trim().trim_end_matches(['.', '?', '!']);
                if (3..=100).contains(&topic.chars().count()) { phrase = Some(topic); }
                break;
            }
        }
        if let Some(phrase) = phrase { terms.push(phrase.to_owned()); }
    }
    if both && terms.is_empty() {
        return Some(Request::Search { decision, meetings, both, scope, terms });
    }
    if terms.is_empty() {
        const FILLER: &str = "por que cual fue como una sobre con para del las los nuestra nuestro este esta explicame explica explicar explain describe architecture architectural arquitectura rationale choice decision decisions decisiones record records tomo eligio elegimos registro registros adr adopted chose choose did was what why taken decided the and for how about this where busca buscame buscar encuentra investiga donde aparece menciona mencionado dice documentacion documentos local locales proyecto project files archivos documentation docs search looking look find mentioned mentions says please puedes podrias research";
        let subject = chosen.map_or_else(|| user.to_owned(), |scope| user.replace(scope, " "));
        for word in subject.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-') {
            let key = fold(word);
            if (3..=100).contains(&word.chars().count()) && !FILLER.split_whitespace().any(|stop| stop == key)
                && !terms.iter().any(|term| fold(term) == key) {
                terms.push(word.to_owned());
                if terms.len() == MAX_TERMS { break; }
            }
        }
    }
    Some(Request::Search { decision, meetings, both, scope, terms })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_local_assignment_cannot_become_a_public_query() {
        let text = "Research Nimbus in the local documentation";
        assert!(matches!(request(text), Some(Request::Search { .. })));
        assert!(crate::aether::research::topic(text).is_none());
    }

    #[test]
    fn a_file_reference_does_not_turn_a_compound_order_into_read_only_investigation() {
        for text in [
            "lee PLAN.md y hazlo", "lee docs/spec.md e implementalo", "lee error.log, arreglalo", "lee PLAN.md e instala lo que falta", "lee PLAN.md y termina lo que falta",
            "explica PLAN.md y corrigelo", "busca PLAN.md y borralo", "busca PLAN.md y cambiale el titulo",
        ] {
            assert!(request(text).is_none(), "{text}");
        }
    }

    #[test]
    fn locating_a_named_file_is_not_a_scoped_read_request() {
        for text in ["donde esta viejo.txt?", "donde se encuentra viejo.txt", "where is old.txt?"] {
            assert!(request(text).is_none(), "{text}");
        }
    }
}
