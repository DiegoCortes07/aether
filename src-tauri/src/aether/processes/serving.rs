//! How a server tells, in what it writes, that it already answers. Its port is not probed: which one it opens, if any, is
//! only in its own words.
use super::{clean, whole_lines};

/// How an address names this computer. With any other name it is documentation, or somebody else's service.
const HOSTS: [&str; 5] = ["localhost", "127.0.0.1", "0.0.0.0", "[::1]", "[::]"];
const SCHEMES: [&str; 2] = ["http://", "https://"];
/// What it says once it is up, for the ones that name no address.
const UP: [&str; 9] = ["listening", "ready in", "ready on", "started server", "started on", "running on",
    "escuchando", "corriendo en", "iniciado en"];
/// A line with one of these tells of a failure, or of the debugger's own port.
const NOT_UP: [&str; 6] = ["error", "fail", "in use", "refused", "bind:", "debugger"];
/// A line with one of these names an address the server looks for, unless it also says that it is up.
const ELSEWHERE: [&str; 5] = ["connected", "connecting", "connect ", "proxy", "waiting for"];
const ADDRESS_CHARS: usize = 120;

/// What the end of its output (`ManagedChild::tail`) tells: that it answers, with the address when it gives one.
pub(super) fn state(tail: &str) -> Option<String> {
    let answers = |address: &str| format!("ya responde en {}", clean(address, ADDRESS_CHARS));
    let (mut bare, mut up) = (None, false);
    for line in whole_lines(tail) {
        // As long as `line`, so that a place in one is the same place in the other.
        let low = line.to_ascii_lowercase();
        let has = |words: &[&str]| words.iter().any(|word| low.contains(*word));
        if has(&NOT_UP) { continue; }
        let says_up = UP.iter().any(|words| says(&low, words));
        // A script its package manager repeats (`> vite`, `$ vite`), or code a compiler quotes (`5 | ...`).
        let quoted = low.trim_start_matches(|c: char| c == ' ' || c.is_ascii_digit()).starts_with(['>', '$', '|']);
        if (quoted || has(&ELSEWHERE)) && !says_up { continue; }
        up |= says_up;
        match address(&line, &low) {
            Some((true, found)) => return Some(answers(found)),
            Some((false, found)) if bare.is_none() => bare = Some(answers(found)),
            _ => {}
        }
    }
    bare.or_else(|| up.then(|| "ya está en marcha".to_owned()))
}

/// Whether `line` has `words` as they are: «already installed» is not «ready in».
fn says(line: &str, words: &str) -> bool {
    line.match_indices(words).any(|(at, _)| !line[..at].ends_with(char::is_alphanumeric)
        && !line[at + words.len()..].starts_with(char::is_alphanumeric))
}

/// An address of this computer in `line` (`low` in lower case), and whether it has its scheme: one that does goes first.
fn address<'a>(line: &'a str, low: &str) -> Option<(bool, &'a str)> {
    HOSTS.iter().flat_map(|host| low.match_indices(*host)).filter_map(|(at, host)| {
        let start = SCHEMES.iter().find_map(|scheme| low[..at].strip_suffix(*scheme)).map_or(at, str::len);
        // `API_URL=http://localhost:4000`, `postgres://me@localhost:5432`: the settings of something else.
        if low[..start].ends_with(|c: char| c.is_alphanumeric() || "=@/.-_".contains(c)) { return None; }
        let (schemed, from) = (start < at, at + host.len());
        let rest = &line[from..];
        // A query may carry a key, and nobody needs it to reach the server.
        let end = rest.find(|c: char| !c.is_ascii_graphic() || "\"'`<>()[]{}|\\,;?#".contains(c)).unwrap_or(rest.len());
        let rest = rest[..end].trim_end_matches(['.', ':', '!', '*']);
        let rest = rest.strip_suffix('/').filter(|root| !root.contains('/')).unwrap_or(rest);
        let port = rest.strip_prefix(':').is_some_and(|port| port.starts_with(|c: char| c.is_ascii_digit()));
        (port || schemed && (rest.is_empty() || rest.starts_with('/'))).then(|| (schemed, &line[start..from + rest.len()]))
    }).min_by_key(|(schemed, _)| !*schemed)
}
