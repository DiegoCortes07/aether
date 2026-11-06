//! What a proposed message may do: refuse it, demand maximum permission, ask for a click, or run alone.
//!
//! Plain keyword rules, no model, and so a heuristic, not a boundary: text is folded (case, accents,
//! look-alike letters, spacing, plurals) before matching, but a determined rewording can still get past a
//! keyword list. What keeps the damage bounded is everything around it: each kind of automatic action
//! is a switch that starts off, automatic actions are rationed, every one is audited first, and nothing
//! dangerous that is recognised is ever automatic. They err on the side of asking: a message is only "simple" (and so
//! eligible to run without a click) when it is short, one line, free of URLs and shell syntax, and
//! mentions nothing dangerous. Credentials are the one thing that is never allowed to leave: a
//! message that carries a secret, or talks about a credential together with sending it somewhere,
//! is refused outright, whatever the user clicks.
use super::redact;

/// What the user must type to authorize something dangerous.
pub const MAX_PHRASE: &str = "AUTORIZO PELIGRO";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Danger {
    /// Nothing risky was found.
    None,
    /// Allowed only with maximum permission (warning + typed phrase); never automatic.
    Max(Vec<String>),
    /// Refused, even if the user clicks.
    Deny(String),
}

const MAX_SIMPLE_CHARS: usize = 200;
const MAX_TASK_CHARS: usize = 800;

/// Words that name a credential. Alone they ask for maximum permission; with a way out, they are refused.
const CREDENTIAL_WORDS: &[&str] = &[
    "password", "passwd", "contraseña", "contrasena", "secret", "secreto", "token", "apikey", "credential", "credentials",
    "credencial", "credenciales", "bearer", "cookie", "cookies", "id_rsa", "id_ed25519", "keystore", "wallet", "mnemonic",
    "clave", "llave", "passphrase", "pwd", "apitoken", "authtoken",
];
const CREDENTIAL_PHRASES: &[&str] = &[
    "api key", "api_key", "clave privada", "private key", "ssh key", "llave privada", "seed phrase", "frase semilla",
    ".env", ".ssh", ".aws", ".pem", ".pfx", ".npmrc", ".netrc", ".pypirc", "credentials.json", "secrets.", "auth.json",
    "aws_secret", "github_token", "access token", "refresh token",
];
/// Ways of sending something to another place.
const SEND_WORDS: &[&str] = &[
    "curl", "wget", "scp", "sftp", "ftp", "nc", "netcat", "iwr", "irm", "rsync", "upload", "subir", "sube", "enviar", "envía", "envia",
    "mandar", "manda", "mándalo", "mandalo", "pastebin", "gist", "ngrok", "webhook", "telegram", "discord", "slack", "email", "correo",
    "publish", "publica", "post", "push", "paste", "pega", "exfiltrate", "exfiltra", "send", "share", "mail", "forward", "leak", "dm",
    "transmit", "expose", "copy", "comparte", "compartir", "expon", "filtra", "reenvia", "envialo", "enviale", "mandale", "dile", "tell", "give",
];
const SEND_PHRASES: &[&str] = &["://", "invoke-webrequest", "invoke-restmethod", "git push", "send to", "sent to", "enviar a", "envía a", "envia a", "compartir con"];

const DESTRUCTIVE_PHRASES: &[&str] = &[
    "rm -rf", "rm -fr", "rm -r ", "del /s", "del /q", "del /f", "rmdir /s", "rd /s", "remove-item", "format c", "mkfs", "dd if=", "shred ",
    "drop table", "drop database", "truncate table", "git reset --hard", "git clean", "git checkout .", "git restore .", "push --force",
    "push -f", "--force", "--no-verify", "taskkill", "kill -9", "borra todo", "borrar todo", "elimina todo", "eliminar todo", "delete all",
    "wipe", "format /", "diskpart", "cipher /w", "rm -f", "rmdir", "git checkout --", "delete everything", "delete the entire", "borra todo el", "drop ",
    "git branch -d", "git stash drop", "git push origin :", "git branch --delete",
];
const NETWORK_WORDS: &[&str] = &["ssh", "telnet", "ftp", "sftp", "scp", "curl", "wget", "nc", "netcat", "iwr", "irm", "rsync", "push", "deploy", "despliega", "desplegar", "publish", "publicar", "publica"];
const NETWORK_PHRASES: &[&str] = &[
    "://", "invoke-webrequest", "invoke-restmethod", "git push", "git remote", "npm publish", "cargo publish", "docker push", "twine upload",
    "pip upload", "gh release", "gh pr merge", "subir a ", "upload to",
];
const ADMIN_WORDS: &[&str] = &["sudo", "runas", "takeown", "icacls", "schtasks", "netsh", "bcdedit", "chown", "regedit"];
const ADMIN_PHRASES: &[&str] = &[
    "chmod 777", "chmod -r", "setx /m", "reg add", "reg delete", "net user", "net localgroup", "powershell -enc", "-encodedcommand",
    "set-executionpolicy", "sc delete", "sc config", "-verb runas", "as administrator", "como administrador",
];

/// Programs that fetch something from the network, and the ones that run text as code.
const DOWNLOADERS: &[&str] = &["curl", "wget", "iwr", "irm"];
const DOWNLOAD_PHRASES: &[&str] = &["invoke-webrequest", "invoke-restmethod"];
const INTERPRETERS: &[&str] = &[
    "sh", "bash", "zsh", "dash", "ksh", "fish", "python", "python3", "py", "pythonw", "pypy", "pypy3", "perl", "ruby", "php", "node", "nodejs", "bun", "deno", "tsx", "lua", "luajit", "rscript", "osascript", "pwsh", "powershell", "cmd", "iex", "invoke-expression",
];
/// Prefixes that hand the next program the command line (`sudo bash`, `env sh`).
const LAUNCHERS: &[&str] = &["sudo", "doas", "env", "exec", "nohup", "time", "command", "xargs", "builtin"];

/// Lowercase, accents and combining marks removed, look-alike letters (Cyrillic/Greek) turned into the
/// Latin ones, and every run of whitespace reduced to one space: the text as a keyword list sees it.
fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = false;
    for c in text.chars().flat_map(char::to_lowercase) {
        if ('\u{0300}'..='\u{036F}').contains(&c) || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FEFF}') { continue; }
        let c = match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' | 'а' | 'α' => 'a',
            'é' | 'è' | 'ë' | 'ê' | 'е' | 'ε' | 'є' => 'e',
            'í' | 'ì' | 'ï' | 'î' | 'і' | 'ι' | 'ї' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' | 'о' | 'ο' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'с' | 'ϲ' => 'c',
            'р' | 'ρ' => 'p',
            'х' | 'χ' => 'x',
            'у' | 'ү' => 'y',
            'ѕ' => 's',
            'ј' => 'j',
            'ԁ' => 'd',
            'ʜ' | 'н' | 'η' => 'h',
            'к' | 'κ' => 'k',
            'м' => 'm',
            'т' | 'τ' => 't',
            'ν' | 'ѵ' => 'v',
            'ᴡ' | 'ԝ' => 'w',
            c if c.is_whitespace() => ' ',
            c => c,
        };
        if c == ' ' { if !space && !out.is_empty() { out.push(' '); } space = true; } else { out.push(c); space = false; }
    }
    out.trim_end().to_owned()
}

fn words(folded: &str) -> Vec<String> {
    folded.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|w| !w.is_empty()).map(str::to_owned).collect()
}

/// A listed word, also in its plural ("token" matches "tokens", "clave" matches "claves").
fn any_word(ws: &[String], list: &[&str]) -> bool {
    list.iter().any(|w| {
        let w = fold(w);
        ws.iter().any(|x| *x == w || *x == format!("{w}s") || *x == format!("{w}es"))
    })
}
fn any_phrase(folded: &str, list: &[&str]) -> bool { list.iter().any(|p| folded.contains(&fold(p))) }

fn downloads(part: &str) -> bool { any_word(&words(part), DOWNLOADERS) || any_phrase(part, DOWNLOAD_PHRASES) }

/// A base64 decode (`base64 -d`, `--decode`, `FromBase64String`, `certutil -decode`).
fn decodes(part: &str) -> bool {
    let ws = words(part);
    let has_flag = |flags: &[&str]| part.split_whitespace().any(|t| flags.contains(&t));
    (ws.iter().any(|w| w == "base64") && has_flag(&["-d", "-di", "-decode", "--decode"]))
        || ws.iter().any(|w| w == "frombase64string")
        || (ws.iter().any(|w| w == "certutil") && has_flag(&["-decode", "-decodehex"]))
}

/// A word as a program name: edges, directories and `.exe` removed ("/bin/sh" and "\"bash.exe" are sh and bash).
fn bare(token: &str) -> &str {
    let t = token.trim_matches(|c: char| !c.is_alphanumeric());
    let t = t.rsplit(|c: char| c == '/' || c == '\\').next().unwrap_or(t);
    t.strip_suffix(".exe").unwrap_or(t)
}
fn is_interpreter(token: &str) -> bool { INTERPRETERS.contains(&bare(token)) }

/// The command starts an interpreter, directly or after a launcher (`sudo bash`, `sudo -E bash`).
fn starts_interpreter(command: &str) -> bool {
    let mut tokens = command.split_whitespace();
    let Some(first) = tokens.next() else { return false };
    is_interpreter(first) || (LAUNCHERS.contains(&bare(first)) && tokens.take(4).any(is_interpreter))
}

/// Shell syntax is not parsed: `|` splits the text, and an interpreter at the head of a later piece runs
/// whatever an earlier piece downloaded or decoded. `||` is not a pipe, so it is turned into a separator first.
fn pipes_into_interpreter(folded: &str) -> bool {
    let flat = folded.replace("||", ";");
    let pieces: Vec<&str> = flat.split('|').collect();
    pieces.iter().enumerate().skip(1).any(|(i, p)| starts_interpreter(p) && pieces[..i].iter().any(|q| downloads(q) || decodes(q)))
}

/// `bash -c "$(curl ..)"`, `bash <(curl ..)`, `iex (iwr ..)`: an interpreter among the last words before an
/// opening parenthesis or backtick, and a download or decode after it.
fn substitutes_into_interpreter(folded: &str) -> bool {
    folded.char_indices().filter(|(_, c)| matches!(c, '(' | '`')).any(|(i, _)| {
        let (before, rest) = (&folded[..i], &folded[i + 1..]);
        before.split_whitespace().rev().take(3).any(is_interpreter) && (downloads(rest) || decodes(rest))
    })
}

/// `base64 -d f > x && sh x`: a decode in one command and an interpreter starting a later one.
fn decodes_then_runs(folded: &str) -> bool {
    let flat = folded.replace("&&", ";").replace("||", ";").replace('&', ";");
    let commands: Vec<&str> = flat.split(';').collect();
    commands.iter().enumerate().skip(1).any(|(i, c)| starts_interpreter(c) && commands[..i].iter().any(|p| decodes(p)))
}

/// Running downloaded or decoded code nobody has seen, through a pipe, a substitution or a decode followed by a run.
/// These shapes are shell syntax and are refused; the inline form inside one interpreter is only a confirmation.
fn runs_unseen_code(folded: &str) -> bool {
    pipes_into_interpreter(folded) || substitutes_into_interpreter(folded) || decodes_then_runs(folded)
}

/// Words that run a string as code (`exec(..)`, `eval(..)`, `os.system(..)`, `execSync(..)`) and the two-word
/// forms (`new Function(..)`, `Invoke-Expression`), which are matched as consecutive words.
const EXECUTORS: &[&str] = &["exec", "eval", "iex", "invoke-expression", "system", "popen", "execsync", "runinthiscontext", "runinnewcontext", "runincontext", "compilefunction", "execfile", "execfilesync", "execv", "execvp", "spawn", "spawnsync", "instance_eval", "class_eval", "module_eval", "settimeout", "new function"];
/// Fragments of a decoder name (`b64decode`, `urlsafe_b64decode`, `Base64.decode64`, `bytes.fromhex`, `rot13`), and the whole names `atob` and `FromBase64String`.
const DECODER_PARTS: &[&str] = &["b64", "base64", "decode64", "decodebytes", "fromhex", "unhexlify", "a2b_hex", "rot13", "b32decode"];
const DECODER_WORDS: &[&str] = &["atob", "frombase64string"];

/// `python -c "exec(base64.b64decode(..))"`, `node -e "eval(atob(..))"`: no shell syntax and no download word, the
/// interpreter itself decodes data and runs it. Needs an interpreter word, a decoder word and an executor word
/// anywhere in the text. Prose that mentions all three reads the same, so this asks for confirmation instead of refusing.
fn decodes_and_executes_inline(ws: &[String]) -> bool {
    ws.iter().any(|w| INTERPRETERS.contains(&w.as_str()))
        && ws.iter().any(|w| DECODER_WORDS.contains(&w.as_str()) || DECODER_PARTS.iter().any(|p| w.contains(p)))
        && EXECUTORS.iter().any(|e| {
            let parts = words(e);
            ws.windows(parts.len()).any(|window| *window == parts[..])
        })
}

/// `git push origin --delete x` (the remote name sits between the words, so it is not a plain phrase).
fn deletes_remote_branch(folded: &str) -> bool {
    folded.contains("git push") && folded.split_whitespace().any(|t| t == "--delete" || t == "-d")
}

fn mentions_credentials(folded: &str, ws: &[String]) -> bool { any_word(ws, CREDENTIAL_WORDS) || any_phrase(folded, CREDENTIAL_PHRASES) }
fn mentions_sending(folded: &str, ws: &[String]) -> bool { any_word(ws, SEND_WORDS) || any_phrase(folded, SEND_PHRASES) }

/// Risk of typing `text` into an agent. Text that pipes or substitutes downloaded or decoded code into an
/// interpreter is refused; decoding and executing inside one interpreter asks for maximum permission.
pub fn danger(text: &str) -> Danger { classify(text, true) }

/// Risk of stored CONTENT (files, commit messages), not of text typed into an agent.
///
/// Same as `danger` except that `runs_unseen_code` does not apply (a README may legitimately document an
/// install one-liner): it is never stricter than `danger` was before that rule existed. Secret detection,
/// the credentials-plus-send refusal and every other tier are shared with `danger`.
pub fn content_danger(text: &str) -> Danger { classify(text, false) }

/// The one classifier behind `danger` (`typed`) and `content_danger` (not `typed`).
fn classify(text: &str, typed: bool) -> Danger {
    let lower = fold(text);
    let ws = words(&lower);
    // A real-looking secret in the text is already the leak.
    if redact(text) != text || redact(&lower) != lower {
        return Danger::Deny("el mensaje contiene algo que parece una credencial o clave".into());
    }
    // Radar skips any session whose text starts with its own marker: text that carries it would hide an agent.
    if lower.contains(&fold(crate::assistant::INFERENCE_MARKER)) {
        return Danger::Deny("el texto intenta hacerse pasar por una sesión interna de Radar".into());
    }
    if typed && runs_unseen_code(&lower) {
        return Danger::Deny("ejecutaría sin revisar código descargado o decodificado".into());
    }
    let credentials = mentions_credentials(&lower, &ws);
    if credentials && mentions_sending(&lower, &ws) {
        return Danger::Deny("pide enviar, subir o exponer credenciales o claves".into());
    }
    let mut reasons = Vec::new();
    if credentials { reasons.push("menciona credenciales, claves o archivos secretos".to_owned()); }
    if any_phrase(&lower, DESTRUCTIVE_PHRASES) || deletes_remote_branch(&lower) { reasons.push("puede borrar o destruir datos de forma masiva o forzada".to_owned()); }
    if any_phrase(&lower, NETWORK_PHRASES) || any_word(&ws, NETWORK_WORDS) { reasons.push("envía o descarga cosas por la red o publica cambios".to_owned()); }
    if any_phrase(&lower, ADMIN_PHRASES) || any_word(&ws, ADMIN_WORDS) { reasons.push("usa permisos de administrador o cambia la configuración del sistema".to_owned()); }
    if typed && decodes_and_executes_inline(&ws) { reasons.push("ejecutaría código decodificado dentro de un intérprete".to_owned()); }
    if reasons.is_empty() { Danger::None } else { Danger::Max(reasons) }
}

/// Short answers that approve whatever the agent is asking at its own prompt. A message like this typed
/// into an agent that is waiting for permission would approve it for the user, so it is never "simple".
const APPROVAL_WORDS: &[&str] = &[
    "yes", "y", "yep", "yeah", "ok", "okay", "sure", "allow", "approve", "approved", "accept", "confirm", "confirmed", "proceed", "go", "do", "it",
    "always", "all", "once", "enter", "return", "a", "n", "no", "deny", "reject", "si", "s", "vale", "dale", "claro", "acepto", "aceptar",
    "aprobar", "aprobado", "permitir", "permito", "autorizo", "autorizar", "confirmo", "adelante", "hazlo", "siempre", "todo", "esta", "vez",
    "sesion", "this", "session", "time", "to", "please", "por", "favor", "option", "opcion", "choose", "select", "press", "key", "number", "numero",
    "trust", "ahead", "run", "ejecuta", "ejecutar",
];

fn approval_shaped(folded: &str) -> bool {
    let ws = words(folded);
    ws.is_empty() || ws.iter().all(|w| APPROVAL_WORDS.contains(&w.as_str()) || w.chars().all(|c| c.is_ascii_digit()))
}

/// True when a message may run without a click: short, one line, plain words, nothing dangerous, and
/// not an answer to the agent's own question.
pub fn is_simple(text: &str) -> bool { plain(text, MAX_SIMPLE_CHARS) }

/// The first instruction for a new agent: like a simple message but longer, since it is a task.
pub fn is_task_text(text: &str) -> bool { plain(text, MAX_TASK_CHARS) }

fn plain(text: &str, max: usize) -> bool {
    let t = text.trim();
    !t.is_empty()
        && t.chars().count() <= max
        && !t.chars().any(|c| c.is_control())
        && !t.contains("://")
        && !t.contains(['|', '&', ';', '<', '>', '`', '$', '\\', '^', '%', '{', '}'])
        && !t.starts_with(['!', '/'])
        && !approval_shaped(&fold(t))
        && danger(t) == Danger::None
}

#[cfg(test)]
mod tests;
