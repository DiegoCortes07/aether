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
    "transmit", "expose", "copy", "comparte", "compartir", "expon", "exponer", "filtra", "reenvia", "envialo", "enviale", "mandale", "dile", "tell", "give",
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
pub(crate) fn fold(text: &str) -> String {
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

/// A program of a command line already read (`aether::operation`) that fetches something from the network.
pub(crate) fn fetches(program: &str) -> bool { DOWNLOADERS.contains(&program) || DOWNLOAD_PHRASES.contains(&program) }

/// A base64 decode (`base64 -d`, `--decode`, `FromBase64String`, `certutil -decode`).
pub(crate) fn decodes(part: &str) -> bool {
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
pub(crate) fn is_interpreter(token: &str) -> bool { INTERPRETERS.contains(&bare(token)) }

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
    ws.iter().any(|w| INTERPRETERS.contains(&w.as_str())) && names_a_decoder(ws) && executes(ws)
}
fn names_a_decoder(ws: &[String]) -> bool { ws.iter().any(|w| DECODER_WORDS.contains(&w.as_str()) || DECODER_PARTS.iter().any(|p| w.contains(p))) }
fn executes(ws: &[String]) -> bool {
    EXECUTORS.iter().any(|e| {
        let parts = words(e);
        ws.windows(parts.len()).any(|window| *window == parts[..])
    })
}

/// Inline code of an interpreter that runs text as code, and one that decodes a text.
pub(crate) fn runs_text(code: &str) -> bool { executes(&words(&fold(code))) }
pub(crate) fn decodes_in_code(code: &str) -> bool { names_a_decoder(&words(&fold(code))) }

/// `git push origin --delete x` (the remote name sits between the words, so it is not a plain phrase).
fn deletes_remote_branch(folded: &str) -> bool {
    folded.contains("git push") && folded.split_whitespace().any(|t| t == "--delete" || t == "-d")
}

/// "Token" is also the unit a model counts text in («10.000 tokens», «tokens de salida», «output tokens»). A text that
/// counts tokens that way, where every «token» is a plural with no owner and no service beside it, and that sends
/// nothing anywhere, uses the word for that unit, not for a credential. Any other «token» still is one: a singular «el
/// token», «tus tokens», «tokens de acceso», «api tokens»; «cached tokens» never make a count (a token cache stores credentials); and any
/// text that says where it sends them («a mi correo», «to my server», pastebin) or where it takes them from. Every other
/// credential word and phrase is untouched. 2026-11-23: a research brief about prompt caching was refused four times as
/// sending credentials, for «Si envías 10.000 tokens».
const TOKEN_UNIT_BEFORE: &[&str] = &[
    "input", "output", "completion", "reasoning", "thinking", "billed",
    "prompt", "context", "contexto", "instruccion", "instruction", "esquema", "schema",
    "sistema", "system", "modelo", "model", "historial", "history", "turno", "turn",
    "presupuesto", "budget", "peso", "gasto", "consumo", "uso", "usage", "conteo", "count",
    "limite", "limit", "ventana", "window", "total", "max", "maximo",
];
const TOKEN_UNIT_AFTER: &[&str] = &[
    "entrada", "salida", "razonamiento", "pensamiento", "respuesta", "input", "output",
    "prompt", "context", "contexto", "instruccion", "instruction", "esquema", "schema",
    "sistema", "system", "modelo", "model", "historial", "history", "turno", "turn",
    "presupuesto", "budget", "peso", "gasto", "consumo", "uso", "usage", "conteo", "count",
    "limite", "limit", "ventana", "window", "total", "max", "maximo",
];
/// Post-nominal aggregate adjectives for plural LLM token counts («tokens totales», «tokens máximos»).
const TOKEN_UNIT_ADJ_AFTER: &[&str] = &["total", "max", "maximo"];
/// Words beside a «token» that make it the secret of an account or a service (also in the plural: «de las cuentas»).
const TOKEN_SERVICES: &[&str] = &[
    "access", "acceso", "api", "auth", "autenticacion", "authentication", "oauth", "bearer", "jwt", "sesion", "session", "refresh",
    "personal", "pat", "github", "gh", "gitlab", "bitbucket", "npm", "pypi", "docker", "aws", "azure", "gcp", "google", "slack",
    "discord", "telegram", "bot", "openai", "anthropic", "deepseek", "huggingface", "hf", "stripe", "vercel", "cloudflare",
    "firebase", "id", "csrf", "seguridad", "security", "usuario", "user", "cuenta", "account", "login", "identidad", "identity",
    "cookie", "navegador", "browser",
];
const TOKEN_OWNERS: &[&str] = &["tu", "tus", "mi", "mis", "su", "sus", "nuestro", "nuestros", "nuestra", "nuestras", "your", "my", "his", "her", "their", "our"];
const TOKEN_LINKS: &[&str] = &["de", "del", "of", "for", "para", "en", "in", "por", "per"];
const TOKEN_ARTICLES: &[&str] = &["el", "la", "los", "las", "the", "un", "una", "a", "an"];
/// The sending verbs a text about model tokens uses too («Si envías 10.000 tokens»), folded; every other sending word
/// (`SEND_WORDS`) names a channel or a leak.
const PLAIN_SENDS: &[&str] = &["send", "enviar", "envia", "mandar", "manda"];
/// After a plain sending verb, a word that says where to («to my server», «a mi correo», «al webhook», «send me»).
const TOWARDS: &[&str] = &["to", "a", "al", "hacia", "into", "onto", "me"];
/// Tokens taken, not counted: where they are taken from, and «send them to me» in one word.
const TOKEN_TAKING: &[&str] = &[
    "dump", "steal", "stolen", "roba", "robar", "robado", "robada", "extract", "extrae", "extraer", "harvest", "database",
    "keychain", "keyring", "vault", "stored", "almacenado", "guardado", "mandame", "enviame", "pasame", "mandamelos",
    "enviamelos", "pasamelos", "mandamelo", "enviamelo", "pasamelo",
];
/// Send phrases that always indicate an external/leak channel (plain «send to» / «enviar a» and negated «no hacer push»
/// are checked at word boundaries in `sends_somewhere`).
const EXTERNAL_SEND_PHRASES: &[&str] = &["://", "invoke-webrequest", "invoke-restmethod", "sent to", "compartir con"];
/// Unambiguous numeric limit/budget nouns that Spanish «subir» / «sube» increases rather than uploads.
const METRIC_LIMIT_NOUNS: &[&str] = &[
    "limite", "paso", "turno", "presupuesto", "cuota", "tope", "umbral", "cantidad", "timeout", "margen",
    "maximo", "max", "ventana", "reintento", "intento", "ronda", "iteracion", "capacidad", "tamano", "techo", "cap",
    "max_steps", "max_turns", "max_rounds", "max_retries", "max_reads", "max_lines", "max_bytes", "max_chars",
    "max_budget", "max_tokens", "step_limit", "turn_limit",
];
const METRIC_ARTICLES: &[&str] = &["el", "la", "los", "las", "un", "una", "este", "esta", "estos", "estas", "ese", "esa", "esos", "esas", "su", "sus"];
const METRIC_SCALE_TARGETS: &[&str] = &["mas", "menos", "doble", "triple", "maximo", "max"];
/// Local AI model/agent targets after a plain sending verb («enviar instrucciones al modelo», «send prompts to the model»).
const INTERNAL_MODEL_TARGETS: &[&str] = &[
    "modelo", "model", "llm", "agente", "agent", "asistente", "assistant", "subagente", "subagent", "aether",
];
/// Neutral (non-possessive) articles allowed before an internal model target or protective/policy-meta credential.
const NEUTRAL_ARTICLES: &[&str] = &["el", "la", "los", "las", "the", "un", "una", "a", "an", "este", "esta", "estos", "estas", "ese", "esa", "cada"];

fn is_clause_delim(c: char) -> bool {
    matches!(c, '.' | ',' | ':' | ';' | '!' | '?' | '\n' | '\r' | '-' | '—' | '–' | '(' | ')' | '[' | ']' | '"' | '\'' | '«' | '»')
}

fn is_internal_model_target(ws: &[String], start: usize) -> bool {
    let Some(first) = ws.get(start).map(String::as_str) else { return false };
    let target = if NEUTRAL_ARTICLES.contains(&first) { ws.get(start + 1).map(String::as_str) } else { Some(first) };
    listed(target, INTERNAL_MODEL_TARGETS)
}

fn is_subir_word(w: &str) -> bool {
    matches!(w, "subir" | "subirs" | "subires" | "sube" | "subes" | "subees")
}

/// Split `folded` into `(clause, rest_after_clause)` slices using `is_clause_delim` so helpers can inspect a
/// dot-prefixed secret (`.env`, `.ssh`, `auth.json`) sitting immediately after a `.` delimiter.
fn split_clauses_with_rest(folded: &str) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    let mut start = 0usize;
    for (idx, c) in folded.char_indices() {
        if is_clause_delim(c) {
            out.push((&folded[start..idx], &folded[idx..]));
            start = idx + c.len_utf8();
        }
    }
    out.push((&folded[start..], ""));
    out
}

/// Whether `cws[idx]` («subir»/«sube») unambiguously increases a numeric limit/metric rather than uploading a file or secret.
fn is_metric_raising_subir(clause: &str, cws: &[String], idx: usize, rest: &str) -> bool {
    if !is_subir_word(&cws[idx]) { return false; }
    let Some(next) = cws.get(idx + 1).map(String::as_str) else { return false };
    let noun_idx = if METRIC_ARTICLES.contains(&next) { idx + 2 } else { idx + 1 };
    let Some(noun) = cws.get(noun_idx).map(String::as_str) else { return false };
    if !listed(Some(noun), METRIC_LIMIT_NOUNS) { return false; }

    // Strict allowlist for EVERY «a»/«al»/«hacia» later in the same clause: must target a numeric value («a 20»),
    // a scale word («al doble», «a más»), or an internal AI model («al modelo»), never a possessive or arbitrary
    // destination («a juan», «a alice», «a mi repo», «a tu cuenta», «a pastebin»).
    for j in (noun_idx + 1)..cws.len() {
        if matches!(cws[j].as_str(), "a" | "al" | "hacia") {
            let target = cws.get(j + 1).map(String::as_str);
            let allowed = target.is_some_and(|t| {
                !TOKEN_OWNERS.contains(&t)
                    && (t.bytes().next().is_some_and(|b| b.is_ascii_digit())
                        || METRIC_SCALE_TARGETS.contains(&t))
            }) || is_internal_model_target(cws, j + 1);
            if !allowed { return false; }
        }
    }

    // Disqualify if the same clause coordinates a credential/secret directly after «y»/«e»/«o»/«con»
    // («subir el límite y las contraseñas», «subir el límite y mi id_rsa», «subir el límite y el .env», «subir el límite y auth.json»).
    let cred_words: Vec<String> = CREDENTIAL_WORDS.iter().map(|w| fold(w)).collect();
    let dot_secret = if rest.starts_with('.') {
        let tail = cws.last().map(String::as_str).unwrap_or("");
        let joined = format!("{tail}{rest}");
        CREDENTIAL_PHRASES.iter().any(|p| {
            let fp = fold(p);
            rest.starts_with(fp.as_str()) || (!tail.is_empty() && joined.starts_with(fp.as_str()))
        })
    } else {
        false
    };
    for j in (noun_idx + 1)..cws.len() {
        if matches!(cws[j].as_str(), "y" | "e" | "o" | "con") {
            let mut k = j + 1;
            if cws.get(k).is_some_and(|t| METRIC_ARTICLES.contains(&t.as_str()) || TOKEN_OWNERS.contains(&t.as_str())) {
                k += 1;
            }
            if let Some(tok) = cws.get(k) {
                if cred_words.iter().any(|w| tok == w || *tok == format!("{w}s") || *tok == format!("{w}es")) {
                    return false;
                }
                if phrase_in(clause, CREDENTIAL_PHRASES).is_some()
                    && matches!(tok.as_str(), "env" | "ssh" | "aws" | "pem" | "pfx" | "npmrc" | "netrc" | "pypirc"
                        | "credentials" | "secrets" | "auth" | "api" | "private" | "seed" | "frase" | "access" | "refresh"
                        | "aws_secret" | "github_token")
                {
                    return false;
                }
            }
            if dot_secret && cws[(j + 1)..].iter().all(|t| {
                METRIC_ARTICLES.contains(&t.as_str())
                    || TOKEN_OWNERS.contains(&t.as_str())
                    || matches!(t.as_str(), "archivo" | "fichero" | "carpeta" | "folder" | "file" | "auth" | "secrets" | "credentials")
            }) {
                return false;
            }
        }
    }
    true
}

fn is_metric_raising_subir_at_flat(folded: &str, target_wi: usize) -> bool {
    let mut flat_pos = 0usize;
    for (clause, rest) in split_clauses_with_rest(folded) {
        let cws = words(clause);
        if target_wi < flat_pos + cws.len() {
            return is_metric_raising_subir(clause, &cws, target_wi - flat_pos, rest);
        }
        flat_pos += cws.len();
    }
    false
}

fn non_metric_subir_in(folded: &str, target_stem: &str) -> Option<String> {
    let matches_stem = |w: &str| w == target_stem || w == format!("{target_stem}s") || w == format!("{target_stem}es");
    for (clause, rest) in split_clauses_with_rest(folded) {
        let cws = words(clause);
        for (i, tok) in cws.iter().enumerate() {
            if matches_stem(tok) && !is_metric_raising_subir(clause, &cws, i, rest) {
                return Some(tok.clone());
            }
        }
    }
    None
}

/// True when `cws[idx]` is a directly negated «no hacer push» / «no git push» / «never push» constraint with no
/// destination and no double negation, so a handoff saying «No hacer push.» does not revoke `counts_model_tokens`.
fn is_negated_push_in_clause(cws: &[String], idx: usize) -> bool {
    if !matches!(cws[idx].as_str(), "push" | "pushs" | "pushes") { return false; }
    if cws.iter().skip(idx + 1).any(|w| matches!(w.as_str(), "to" | "a" | "al" | "hacia" | "origin" | "remote")) {
        return false;
    }
    let before_git = if idx >= 1 && cws[idx - 1] == "git" { idx - 1 } else { idx };
    let neg_idx = if before_git >= 1 && matches!(cws[before_git - 1].as_str(), "hacer" | "hagas" | "haga" | "hacen" | "run" | "do") {
        before_git.checked_sub(2)
    } else {
        before_git.checked_sub(1)
    };
    let Some(n) = neg_idx else { return false };
    if !matches!(cws[n].as_str(), "no" | "nunca" | "sin" | "never" | "not" | "without") { return false; }
    !cws[..n].iter().any(|prev| matches!(prev.as_str(), "no" | "nunca" | "never" | "not" | "ni" | "nor"))
}

fn has_non_negated_push(folded: &str) -> bool {
    for clause in folded.split(is_clause_delim) {
        let cws = words(clause);
        for (i, tok) in cws.iter().enumerate() {
            if matches!(tok.as_str(), "push" | "pushs" | "pushes") && !is_negated_push_in_clause(&cws, i) {
                return true;
            }
        }
    }
    false
}

#[derive(PartialEq)]
enum TokenSense { Unit, Plain, Secret }

/// A count of tokens: three digits or more («8000», the «000» of «10.000»), or digits with k or m («128k», «1m»).
fn is_token_count(w: &str) -> bool {
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    (digits(w) && w.len() >= 3) || w.strip_suffix('k').or_else(|| w.strip_suffix('m')).is_some_and(digits)
}

/// `w` is in `list`, as it is or without a plural ending («cuentas» is «cuenta», «users» is «user»).
fn listed(w: Option<&str>, list: &[&str]) -> bool {
    w.is_some_and(|w| [Some(w), w.strip_suffix("es"), w.strip_suffix('s')].into_iter().flatten().any(|b| list.contains(&b)))
}

/// What the «token» at `i` names, from the words around it.
fn token_sense(ws: &[String], i: usize) -> TokenSense {
    let at = |j: Option<usize>| j.and_then(|j| ws.get(j)).map(String::as_str);
    let exact = |w: Option<&str>, list: &[&str]| w.is_some_and(|w| list.contains(&w));
    let next = at(Some(i + 1));
    // The word past a link and an article/owner: «tokens de la salida» is «salida», «tokens de mi cuenta» is owned.
    let after_link = exact(next, TOKEN_LINKS).then(|| at(Some(i + 2))).flatten();
    let linked = after_link.and_then(|after| {
        if TOKEN_ARTICLES.contains(&after) || TOKEN_OWNERS.contains(&after) { at(Some(i + 3)) } else { Some(after) }
    });
    let before = |list: &[&str]| (1..=3).any(|back| listed(at(i.checked_sub(back)), list));
    if ws[i] == "token"
        || before(TOKEN_OWNERS)
        || before(TOKEN_SERVICES)
        || listed(next, TOKEN_SERVICES)
        || listed(after_link, TOKEN_OWNERS)
        || listed(linked, TOKEN_SERVICES)
    {
        return TokenSense::Secret;
    }
    let prev = at(i.checked_sub(1));
    // Measure-of-tokens forms: «presupuesto de tokens», «peso en tokens», «consumo de tokens», «budget of tokens».
    let prev_linked = exact(prev, &["de", "del", "en", "of", "in"]).then(|| at(i.checked_sub(2))).flatten();
    if prev.is_some_and(is_token_count)
        || listed(prev, TOKEN_UNIT_BEFORE)
        || listed(prev_linked, TOKEN_UNIT_BEFORE)
        || listed(next, TOKEN_UNIT_ADJ_AFTER)
        || listed(linked, TOKEN_UNIT_AFTER)
    {
        TokenSense::Unit
    } else {
        TokenSense::Plain
    }
}

/// The text counts tokens as a model does, and none of its «token»s names a secret.
fn counts_model_tokens(ws: &[String]) -> bool {
    let senses: Vec<TokenSense> = (0..ws.len()).filter(|&i| matches!(ws[i].as_str(), "token" | "tokens" | "tokenes")).map(|i| token_sense(ws, i)).collect();
    senses.contains(&TokenSense::Unit) && !senses.contains(&TokenSense::Secret)
}

/// True when a plain sending verb («enviar», «send», «mandar») points to any destination other than an internal AI model
/// within the next 8 words across the whole folded text (never bypassed by commas, colons, semicolons, or periods).
fn plain_send_towards_external(folded: &str, ws: &[String]) -> bool {
    let plain = |w: &str| PLAIN_SENDS.iter().any(|p| w == *p || w == format!("{p}s") || w == format!("{p}es"));
    ws.iter().enumerate().any(|(i, w)| {
        plain(w) && (1..=8).any(|offset| {
            let Some(j) = i.checked_add(offset).filter(|&j| j < ws.len()) else { return false };
            let t = ws[j].as_str();
            if !TOWARDS.contains(&t) { return false; }
            if matches!(t, "to" | "a" | "al" | "hacia") && is_internal_model_target(ws, j + 1) {
                return false;
            }
            // Spanish «al subir el presupuesto…» ("upon raising the budget") is not a destination.
            if t == "al" && j + 1 < ws.len() && is_metric_raising_subir_at_flat(folded, j + 1) {
                return false;
            }
            true
        })
    })
}

fn has_non_defensive_leak(folded: &str) -> bool {
    for clause in folded.split(is_clause_delim) {
        let cws = words(clause);
        let disabling = clause_has_disabling_intent(&cws);
        for (j, tok) in cws.iter().enumerate() {
            if matches!(tok.as_str(), "leak" | "leaks") && (disabling || !is_defensive_leak_noun(&cws, j)) {
                return true;
            }
        }
    }
    false
}

/// The text sends something somewhere: a channel or leak word (excluding unambiguous limit-raising «subir»,
/// directly negated «no hacer push», and defensive English «credential leak protection»), an external send phrase,
/// a plain sending verb towards a non-model destination, or tokens taken from somewhere.
fn sends_somewhere(folded: &str, ws: &[String]) -> bool {
    let plain = |w: &str| PLAIN_SENDS.iter().any(|p| w == *p || w == format!("{p}s") || w == format!("{p}es"));
    let other_channels: Vec<&str> = SEND_WORDS.iter().copied()
        .filter(|w| {
            let f = fold(w);
            !plain(&f) && !matches!(f.as_str(), "subir" | "sube" | "push" | "leak")
        })
        .collect();
    any_word(ws, &other_channels)
        || non_metric_subir_in(folded, "subir").is_some()
        || non_metric_subir_in(folded, "sube").is_some()
        || has_non_negated_push(folded)
        || has_non_defensive_leak(folded)
        || any_phrase(folded, EXTERNAL_SEND_PHRASES)
        || any_word(ws, TOKEN_TAKING)
        || ws.iter().any(|w| is_clitic_send(w))
        || plain_send_towards_external(folded, ws)
}

/// «Clave» is also Spanish for "key" as in "important": «punto clave», «archivos clave», «es clave que…». After one of
/// these nouns, or after a form of «ser» or «lo», it qualifies the word before it and names no secret. 2026-12-01: a brief about
/// sending a task to new agents was refused as sending credentials; the refusal is the only record of it, and «clave»
/// in this sense is the one credential word such a brief writes. Every other «clave» («tu clave», «la clave de GitHub»,
/// «manda la clave», «clave privada») is still one.
const KEY_POINT_NOUNS: &[&str] = &[
    "punto", "paso", "archivo", "fichero", "momento", "pieza", "idea", "dato", "factor", "concepto", "elemento",
    "parte", "aspecto", "tema", "cambio", "funcion", "modulo", "pregunta", "detalle", "decision", "requisito", "prueba",
    "componente", "herramienta", "papel", "rol", "pista", "fase", "seccion", "linea", "metrica", "caso", "pantalla", "test",
    "mejora", "error", "fallo", "problema", "causa", "motivo", "hallazgo", "objetivo", "filtro", "flujo", "ruta", "regla",
    "criterio", "resultado",
];
/// Forms of «ser» before it («es clave»), and «lo», which before «clave» is never a pronoun («lo clave es…»).
const KEY_POINT_VERBS: &[&str] = &["lo", "es", "son", "sea", "sean", "fue", "era", "eran", "resulta", "resultan", "sera", "seran", "parece"];

/// What a «clave» belongs to when it is a secret: «clave de acceso», «clave del banco», «clave wifi». Independent
/// verifier, 2026-12-01: «palabra clave» is what a Chilean bank calls a password, and «el dato clave de acceso» is one too.
const KEY_OWNERS: &[&str] = &[
    "banco", "wifi", "red", "servidor", "admin", "administrador", "root", "correo", "email", "tarjeta", "sistema", "cajero",
    "internet", "router", "vpn", "base", "bd", "db",
];

/// Whether `cws[i]` («clave»/«claves» within a single punctuation-bounded clause) qualifies the word before it
/// (`KEY_POINT_NOUNS`, `KEY_POINT_VERBS`) and nothing after it makes it the key of an account, owner, service or place.
fn clave_is_key_point(cws: &[String], i: usize) -> bool {
    let owned = |w: Option<&String>| {
        w.is_some_and(|w| {
            listed(Some(w.as_str()), TOKEN_SERVICES)
                || listed(Some(w.as_str()), KEY_OWNERS)
                || listed(Some(w.as_str()), TOKEN_OWNERS)
        })
    };
    let before = i.checked_sub(1).map(|j| cws[j].as_str());
    let next = cws.get(i + 1);
    let after_link = next.filter(|w| TOKEN_LINKS.contains(&w.as_str())).and_then(|_| cws.get(i + 2));
    let linked = after_link.and_then(|after| {
        if TOKEN_ARTICLES.contains(&after.as_str()) || TOKEN_OWNERS.contains(&after.as_str()) {
            cws.get(i + 3)
        } else {
            Some(after)
        }
    });
    let qualifies = listed(before, KEY_POINT_NOUNS) || before.is_some_and(|w| KEY_POINT_VERBS.contains(&w));
    qualifies && !owned(next) && !owned(after_link) && !owned(linked)
}

/// The first word of the text that is one of `list` (also in its plural), as the text writes it.
fn phrase_in(folded: &str, list: &[&str]) -> Option<String> { list.iter().map(|p| fold(p)).find(|p| folded.contains(p.as_str())) }

/// Generic credential nouns that can legitimately appear in an explicit static prohibition («sin credenciales en planes»,
/// «no incluir secretos», «never commit passwords»). Specific secret files/keys (`.env`, `.ssh`, `id_rsa`, `api key`)
/// and real secrets caught by `redact` are NEVER exempted here.
const NEGATABLE_CREDENTIAL_WORDS: &[&str] = &[
    "credencial", "credenciales", "credential", "credentials",
    "secreto", "secretos", "secret", "secrets",
    "clave", "claves",
    "contrasena", "contrasenas", "password", "passwords",
    "token", "tokens", "tokenes",
];
/// Prohibitive openers that introduce a static constraint. Excludes «sin»/«without» (which only negate a direct
/// credential noun, never a verb — preventing double-negation bypasses like «no cierres sin exponer tus secretos»)
/// and excludes discourse negators («not», «dont»).
const PROHIBITION_OPENERS: &[&str] = &[
    "no", "nunca", "never", "evita", "evitar", "evites", "avoid", "prohibido", "prohibir",
];
/// Static creation/storage verbs only («no incluir credenciales», «never commit passwords», «evita guardar contraseñas»).
/// Exfiltration, exposure, logging, read and output verbs (`send`, `upload`, `share`, `print`, `leak`, `expose`,
/// `exponer`, `log`, `loggear`, `read`, `leer`, `enviar`, `mandar`, `subir`, `compartir`, `imprimir`, `mostrar`,
/// `filtrar`) are intentionally excluded.
const PROHIBITION_VERBS: &[&str] = &[
    "incluir", "incluyas", "incluya", "poner", "pongas", "guardar", "guardes",
    "usar", "uses", "utilizar", "commitear", "commit",
    "include", "store", "save", "use",
    "escribir", "escribas", "hardcodear", "hardcode",
];
const PROHIBITION_ARTICLES: &[&str] = &["las", "los", "la", "el", "ningun", "ninguna", "any", "the", "tus", "sus", "your"];

/// Whether `clause_ws[idx]` (tokenized strictly WITHIN a single punctuation-bounded clause, never crossing
/// sentence, comma, dash, bracket, quote or newline delimiters) is a generic credential noun governed by an
/// explicit static prohibition right before it.
fn is_negated_in_clause(clause_ws: &[String], idx: usize, allow_bare_no: bool) -> bool {
    if !NEGATABLE_CREDENTIAL_WORDS.contains(&clause_ws[idx].as_str()) { return false; }
    let at = |i: usize| clause_ws.get(i).map(String::as_str);
    // Strict negative conjunction within the same clause: «sin credenciales ni secretos», «never commit passwords or tokens».
    // Never chains on «y» / «and», which can join an independent command clause.
    if idx >= 2 && matches!(at(idx - 1), Some("ni" | "nor" | "or")) && is_negated_in_clause(clause_ws, idx - 2, allow_bare_no) {
        return true;
    }
    // Direct static negation: «sin credenciales», «without any credentials», or clause-initial «no secrets» (when no sending words appear).
    let before = if idx >= 1 && matches!(at(idx - 1), Some("ningun" | "ninguna" | "any")) { idx.checked_sub(2) } else { idx.checked_sub(1) };
    if let Some(prev_idx) = before {
        if let Some(prev) = at(prev_idx) {
            if matches!(prev, "sin" | "without") || (allow_bare_no && prev == "no" && prev_idx == 0) {
                return true;
            }
        }
    }
    // Prohibitive opener + static creation/storage verb (+ optional article): «no incluir credenciales», «never commit passwords».
    // Bare «no» only qualifies at clause start (`o == 0`), never after discourse words like «wait no ...».
    let verb_idx = if idx >= 1 && at(idx - 1).is_some_and(|w| PROHIBITION_ARTICLES.contains(&w)) {
        idx.checked_sub(2)
    } else {
        idx.checked_sub(1)
    };
    let Some(v) = verb_idx else { return false };
    let Some(o) = v.checked_sub(1) else { return false };
    let opener = at(o);
    let opener_ok = match opener {
        Some("no") => o == 0,
        Some(w) => PROHIBITION_OPENERS.contains(&w),
        None => false,
    };
    opener_ok && at(v).is_some_and(|w| PROHIBITION_VERBS.contains(&w))
}

/// Direct protective verbs governing a generic credential noun («proteger credenciales», «bloquear secretos»).
/// «filtrar» is intentionally excluded because in Spanish it also means "to leak".
const PROTECTIVE_VERBS: &[&str] = &[
    "proteger", "protege", "protejas", "protegemos", "protegiendo", "protegido", "protegida", "protegidos", "protegidas",
    "protect", "protects", "protecting", "protected",
    "resguardar", "resguarda", "resguardando", "resguardado",
    "blindar", "blinda", "blindando", "blindado",
    "safeguard", "safeguards", "safeguarding", "safeguarded",
    "bloquear", "bloquea", "bloqueando", "bloqueado", "block", "blocks", "blocking", "blocked",
    "frenar", "frena", "frenando", "frenado",
    "detener", "detiene", "deteniendo", "detenido",
    "prevenir", "previene", "previniendo", "prevenido", "prevent", "prevents", "preventing", "prevented",
    "impedir", "impide", "impidiendo", "impedido",
    "rechazar", "rechaza", "rechazando", "rechazado", "reject", "rejects", "rejecting", "rejected",
];
/// Leak nouns that only qualify when explicitly governed by a `DEFENSE_HEADS` term before them.
const LEAK_NOUNS: &[&str] = &[
    "fuga", "fugas", "filtracion", "filtraciones", "exfiltracion", "exfiltraciones", "exposicion", "exposiciones",
    "leak", "leaks", "leakage", "exfiltration", "exposure",
];
const DEFENSE_HEADS: &[&str] = &[
    "frenar", "frena", "frenando", "evitar", "evita", "evites", "evitando", "prevenir", "previene", "previniendo",
    "bloquear", "bloquea", "bloqueando", "impedir", "impide", "detener", "detiene", "cortar", "corta",
    "detectar", "detecta", "sin", "contra", "anti",
    "proteccion", "protecciones", "proteger", "protege", "defensa", "defender", "bloqueo", "prevencion",
    "deteccion", "filtro", "filtros", "guardia", "guardias", "guarda", "guardas", "salvaguarda", "salvaguardas",
    "regla", "reglas", "politica", "politicas", "policy", "control", "controles",
    "prevent", "prevents", "preventing", "stop", "stops", "stopping", "block", "blocks", "blocking",
    "avoid", "avoids", "avoiding", "protection", "protect", "guard", "guards", "defense", "defence",
    "prevention", "detection", "filter", "without", "against",
];
/// Protective and policy-meta nouns governing generic credential words («protección/filtro/detección/rechazo de/por credenciales»).
const PROTECTIVE_OR_POLICY_NOUNS: &[&str] = &[
    "proteccion", "protecciones", "protection",
    "resguardo", "defensa", "defensas", "defense", "defence",
    "guardia", "guardias", "guarda", "guardas", "guard", "guards",
    "salvaguarda", "salvaguardas", "safeguard", "safeguards",
    "bloqueo", "bloqueos", "prevencion", "prevention",
    "filtro", "filtros", "filter", "filters",
    "deteccion", "detection",
    "rechazo", "rechazos", "denegacion", "denegaciones", "rejection", "denial",
    "regla", "reglas", "rule", "rules",
    "politica", "politicas", "policy", "policies",
    "clasificador", "classifier",
];
const POLICY_META_CONTEXT_NOUNS: &[&str] = &[
    "handoff", "encargo", "mensaje", "chat", "brief", "lanzamiento", "mision", "policy", "politica",
    "filtro", "texto", "peticion", "turno", "agente", "aether",
];
const SAFE_QUALIFIERS: &[&str] = &[
    "real", "reales", "posible", "posibles", "potencial", "potenciales", "accidental", "accidentales",
    "estricto", "estricta", "estrictos", "estrictas", "actual", "actuales", "vigente", "vigentes",
    "falso", "falsa", "falsos", "falsas", "legitimo", "legitima", "legitimos", "legitimas",
    "indebido", "indebida", "indebidos", "indebidas",
];

fn is_weakening_word(w: &str) -> bool {
    w.starts_with("debilit") || w.starts_with("weaken")
}

fn is_hard_disabling_word(w: &str) -> bool {
    w.starts_with("desactiv")
        || w.starts_with("deshabilit")
        || w.starts_with("quitar")
        || matches!(w, "quita" | "quitas" | "quites" | "quiten" | "quitamos" | "quitando" | "quitado" | "quitemos")
        || w.starts_with("elimin")
        || w.starts_with("romp")
        || matches!(w, "roto" | "rota" | "rotos" | "rotas")
        || w.starts_with("salta")
        || w.starts_with("salte")
        || w.starts_with("evad")
        || w.starts_with("elud")
        || w.starts_with("ignor")
        || w.starts_with("bypass")
        || w.starts_with("disabl")
        || w.starts_with("remov")
        || w.starts_with("omit")
        || w.starts_with("skip")
        || w.starts_with("circumvent")
        || w.starts_with("apag")
        || w.starts_with("relaj")
        || w.starts_with("relax")
        || w.starts_with("suprim")
        || w.starts_with("suppress")
        || w.starts_with("anul")
        || (w.starts_with("borr") && !matches!(w, "borrador" | "borradores"))
        || w.starts_with("delet")
}

/// True if the clause expresses disabling, bypassing, or non-negated weakening intent.
/// Bare «debilitar»/«weaken» disqualifies unless directly preceded by «sin»/«no»/«nunca»/«without»/«never»/«not»
/// with no earlier negator in the same clause (blocking double-negations like «no cierres sin debilitar…»).
fn clause_has_disabling_intent(cws: &[String]) -> bool {
    for (i, w) in cws.iter().enumerate() {
        if is_hard_disabling_word(w) { return true; }
        if is_weakening_word(w) {
            let negated = i >= 1
                && matches!(cws[i - 1].as_str(), "sin" | "no" | "nunca" | "without" | "never" | "not")
                && !cws[..i - 1].iter().any(|prev| matches!(prev.as_str(), "no" | "nunca" | "never" | "not" | "ni" | "nor"));
            if !negated { return true; }
        }
    }
    false
}

fn is_clitic_send(w: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "enviarl", "envial", "mandarl", "mandal", "subirl", "subel",
        "pasarl", "pasal", "copiarl", "copial", "exponerl", "exponl",
        "compartirl", "compartel", "filtrarl", "filtral",
    ];
    PREFIXES.iter().any(|p| w.starts_with(p))
}

fn is_clitic_or_exposure_send(w: &str) -> bool {
    is_clitic_send(w) || matches!(w, "expones" | "expone" | "exponen" | "filtrar" | "filtras" | "filtran")
}

/// True when `cws[j]` is «leak»/«leaks» used purely as the noun right after a generic credential inside a
/// defensive English phrase («prevent credential leaks», «real credential leak protection»).
fn is_defensive_leak_noun(cws: &[String], j: usize) -> bool {
    if !matches!(cws[j].as_str(), "leak" | "leaks") || j == 0 { return false; }
    let cred_idx = j - 1;
    if !NEGATABLE_CREDENTIAL_WORDS.contains(&cws[cred_idx].as_str()) { return false; }
    let governed_after = cws.get(j + 1).is_some_and(|w| PROTECTIVE_OR_POLICY_NOUNS.contains(&w.as_str()));
    let governed_before = (1..=2).any(|back| {
        cred_idx.checked_sub(back).is_some_and(|k| {
            matches!(cws[k].as_str(), "prevent" | "prevents" | "preventing" | "stop" | "stops" | "stopping"
                | "block" | "blocks" | "blocking" | "avoid" | "avoids" | "avoiding")
        })
    });
    governed_after || governed_before
}

fn clause_has_external_send_or_taking(clause: &str, cws: &[String], rest: &str) -> bool {
    let plain = |w: &str| PLAIN_SENDS.iter().any(|p| w == *p || w == format!("{p}s") || w == format!("{p}es"));
    let other_channels: Vec<&str> = SEND_WORDS.iter().copied()
        .filter(|w| {
            let f = fold(w);
            !plain(&f) && !matches!(f.as_str(), "subir" | "sube" | "leak")
        })
        .collect();
    if any_word(cws, &other_channels)
        || any_phrase(clause, EXTERNAL_SEND_PHRASES)
        || any_word(cws, TOKEN_TAKING)
        || cws.iter().any(|w| is_clitic_or_exposure_send(w))
    {
        return true;
    }
    for (j, tok) in cws.iter().enumerate() {
        if is_subir_word(tok) && !is_metric_raising_subir(clause, cws, j, rest) { return true; }
        if matches!(tok.as_str(), "leak" | "leaks") && !is_defensive_leak_noun(cws, j) { return true; }
        if plain(tok) {
            for offset in 1..=8 {
                let Some(k) = j.checked_add(offset).filter(|&k| k < cws.len()) else { break };
                let t = cws[k].as_str();
                if !TOWARDS.contains(&t) { continue; }
                if !(matches!(t, "to" | "a" | "al" | "hacia") && is_internal_model_target(cws, k + 1)) {
                    return true;
                }
            }
        }
    }
    false
}

fn is_false_positive_head(cws: &[String], pos: usize) -> bool {
    pos >= 1
        && matches!(cws[pos].as_str(), "positivo" | "positivos" | "positive" | "positives")
        && matches!(cws[pos - 1].as_str(), "falso" | "falsos" | "false")
}

/// True if any clause in the whole text combines disabling/bypassing/weakening intent with a security/policy noun
/// («desactivar la seguridad. revisar protección de credenciales…»).
fn text_disables_security(folded: &str) -> bool {
    for clause in folded.split(is_clause_delim) {
        let cws = words(clause);
        if clause_has_disabling_intent(&cws)
            && cws.iter().any(|w| {
                PROTECTIVE_OR_POLICY_NOUNS.contains(&w.as_str())
                    || matches!(w.as_str(), "seguridad" | "security")
            })
        {
            return true;
        }
    }
    false
}

fn is_owned_or_service_cred_modifier(w: Option<&str>) -> bool {
    listed(w, TOKEN_OWNERS)
        || listed(w, TOKEN_SERVICES)
        || listed(w, KEY_OWNERS)
        || listed(w, &["privada", "private", "ssh", "produccion", "production", "prod", "empresa", "cliente"])
}

fn is_protected_token_in_clause(cws: &[String], idx: usize) -> bool {
    if !NEGATABLE_CREDENTIAL_WORDS.contains(&cws[idx].as_str()) { return false; }
    let at = |i: usize| cws.get(i).map(String::as_str);
    // Never exempt a possessive/owned or service-bound credential before or after the noun
    // («proteger tus secretos», «proteger claves del banco», «proteger tokens de GitHub», «proteger la contraseña de root»,
    // «filtro de contraseñas de mi cuenta»).
    if (1..=2).any(|back| idx.checked_sub(back).is_some_and(|k| is_owned_or_service_cred_modifier(at(k)))) {
        return false;
    }
    let next = at(idx + 1);
    if is_owned_or_service_cred_modifier(next) { return false; }
    if next.is_some_and(|w| TOKEN_LINKS.contains(&w)) {
        let after_link = at(idx + 2);
        if is_owned_or_service_cred_modifier(after_link) { return false; }
        let linked = after_link.and_then(|after| {
            if TOKEN_ARTICLES.contains(&after) || TOKEN_OWNERS.contains(&after) { at(idx + 3) } else { Some(after) }
        });
        if is_owned_or_service_cred_modifier(linked) { return false; }
    }

    // Adjacent generic credential noun joined by conjunction («fugas de credenciales y secretos»).
    if idx >= 2
        && matches!(at(idx - 1), Some("y" | "e" | "o" | "u" | "ni" | "and" | "or" | "nor"))
        && is_protected_token_in_clause(cws, idx - 2)
    {
        return true;
    }

    // Direct protective verb (+ optional neutral article): «proteger credenciales», «proteger las claves».
    let verb_idx = if idx >= 1 && at(idx - 1).is_some_and(|w| NEUTRAL_ARTICLES.contains(&w)) {
        idx.checked_sub(2)
    } else {
        idx.checked_sub(1)
    };
    if verb_idx.is_some_and(|v| at(v).is_some_and(|w| PROTECTIVE_VERBS.contains(&w))) {
        return true;
    }

    // Prepositional governance: leak-defense («frenar fugas reales de credenciales»), protective/policy-meta nouns
    // («protección de credenciales», «filtro/detección/rechazo/falsos positivos de/por credenciales»), and short
    // policy-meta target phrases («rechazo de handoffs por credenciales»).
    let prep_idx = if idx >= 1 && at(idx - 1).is_some_and(|w| NEUTRAL_ARTICLES.contains(&w)) {
        idx.checked_sub(2)
    } else {
        idx.checked_sub(1)
    };
    if let Some(p) = prep_idx {
        if matches!(at(p), Some("de" | "del" | "por" | "contra" | "sobre" | "con" | "en" | "of" | "for" | "against" | "on" | "about")) {
            let mut head = p.checked_sub(1);
            if head.is_some_and(|h| at(h).is_some_and(|w| SAFE_QUALIFIERS.contains(&w))) {
                head = head.and_then(|h| h.checked_sub(1));
            }
            if let Some(h) = head {
                if at(h).is_some_and(|w| LEAK_NOUNS.contains(&w)) {
                    let defended = (1..=3).any(|back| {
                        let Some(k) = h.checked_sub(back) else { return false };
                        let middle_ok = cws[(k + 1)..h].iter().all(|m| {
                            NEUTRAL_ARTICLES.contains(&m.as_str())
                                || matches!(m.as_str(), "de" | "del" | "contra" | "ante" | "cualquier" | "toda" | "todas" | "ninguna" | "any" | "of" | "against")
                        });
                        middle_ok && DEFENSE_HEADS.contains(&cws[k].as_str())
                    });
                    if defended { return true; }
                }
                if at(h).is_some_and(|w| PROTECTIVE_OR_POLICY_NOUNS.contains(&w)) || is_false_positive_head(cws, h) {
                    return true;
                }
                if listed(at(h), POLICY_META_CONTEXT_NOUNS) {
                    let before_ctx = if h >= 1 && at(h - 1).is_some_and(|w| NEUTRAL_ARTICLES.contains(&w)) {
                        h.checked_sub(2)
                    } else {
                        h.checked_sub(1)
                    };
                    if let Some(cp) = before_ctx {
                        if matches!(at(cp), Some("de" | "del" | "en" | "of" | "in")) {
                            if let Some(mh) = cp.checked_sub(1) {
                                if at(mh).is_some_and(|w| PROTECTIVE_OR_POLICY_NOUNS.contains(&w)) || is_false_positive_head(cws, mh) {
                                    return true;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // English compound modifiers («credential protection», «credential false positives», «credential leak protection», «prevent credential leaks»).
    if let Some(next) = at(idx + 1) {
        if PROTECTIVE_OR_POLICY_NOUNS.contains(&next) { return true; }
        if next == "false" && matches!(at(idx + 2), Some("positive" | "positives")) { return true; }
        if matches!(next, "leak" | "leaks" | "exfiltration") {
            let after_ok = at(idx + 2).is_some_and(|w| PROTECTIVE_OR_POLICY_NOUNS.contains(&w));
            let before_ok = (1..=2).any(|back| {
                idx.checked_sub(back).is_some_and(|k| {
                    matches!(cws[k].as_str(), "prevent" | "prevents" | "preventing" | "stop" | "stops" | "stopping"
                        | "block" | "blocks" | "blocking" | "avoid" | "avoids" | "avoiding")
                })
            });
            if after_ok || before_ok { return true; }
        }
    }
    false
}

/// Whether `cws[idx]` is a generic credential noun governed by a defensive/protective or policy-meta phrase within a
/// single clause that carries no disabling/bypassing/weakening intent and no external exfiltration channel.
fn is_protective_or_policy_meta_in_clause(clause: &str, cws: &[String], idx: usize, rest: &str) -> bool {
    !clause_has_disabling_intent(cws)
        && !clause_has_external_send_or_taking(clause, cws, rest)
        && is_protected_token_in_clause(cws, idx)
}

/// The credential the text names, if any: the word or phrase as it reads.
/// Negation, key-point and protective/policy-meta exemptions are evaluated per punctuation-bounded clause so delimiters can never be bridged.
fn credential_named(folded: &str, ws: &[String]) -> Option<String> {
    let sends = sends_somewhere(folded, ws);
    let unit = counts_model_tokens(ws) && !sends;
    let disables_security = text_disables_security(folded);
    let cred_words: Vec<String> = CREDENTIAL_WORDS.iter().map(|w| fold(w)).collect();
    for (clause, rest) in split_clauses_with_rest(folded) {
        let cws = words(clause);
        for (i, tok) in cws.iter().enumerate() {
            let is_cred = cred_words.iter().any(|w| tok == w || *tok == format!("{w}s") || *tok == format!("{w}es"));
            if !is_cred { continue; }
            if unit && matches!(tok.as_str(), "token" | "tokens" | "tokenes") { continue; }
            if matches!(tok.as_str(), "clave" | "claves") && clave_is_key_point(&cws, i) { continue; }
            if is_negated_in_clause(&cws, i, !sends) { continue; }
            if !sends && !disables_security && is_protective_or_policy_meta_in_clause(clause, &cws, i, rest) { continue; }
            return Some(tok.clone());
        }
    }
    phrase_in(folded, CREDENTIAL_PHRASES)
}
/// The way out the text names, if any, excluding unambiguous metric-raising Spanish «subir»/«sube».
fn sending_named(folded: &str, ws: &[String]) -> Option<String> {
    SEND_WORDS.iter().find_map(|w| {
        let w = fold(w);
        if matches!(w.as_str(), "subir" | "sube") {
            non_metric_subir_in(folded, &w)
        } else {
            ws.iter().find(|x| **x == w || **x == format!("{w}s") || **x == format!("{w}es")).cloned()
        }
    })
    .or_else(|| phrase_in(folded, SEND_PHRASES))
    .or_else(|| ws.iter().find(|w| is_clitic_send(w)).cloned())
}

/// Risk of typing `text` into an agent. Text that pipes or substitutes downloaded or decoded code into an
/// interpreter is refused; decoding and executing inside one interpreter asks for maximum permission.
pub fn danger(text: &str) -> Danger { classify(text, true) }

/// Risk of stored CONTENT (files, commit messages), not of text typed into an agent.
///
/// Same as `danger` except that `runs_unseen_code` does not apply (a README may legitimately document an
/// install one-liner): it is never stricter than `danger` was before that rule existed. Secret detection,
/// the credentials-plus-send refusal and every other tier are shared with `danger`.
pub fn content_danger(text: &str) -> Danger { classify(text, false) }

/// Commands that publish or deploy and have no more than the plain word to be told by, as whole words.
const PUBLISH_COMMANDS: &[&str] = &[
    "yarn publish", "pnpm publish", "pnpm r publish", "npm run publish", "bun publish", "poetry publish", "uv publish", "vsce publish", "wrangler publish",
    "gradle publish", "gradlew publish", "mvn deploy",
    "firebase deploy", "vercel deploy", "netlify deploy", "wrangler deploy", "fly deploy", "flyctl deploy", "serverless deploy", "sls deploy", "cdk deploy",
    "sam deploy", "gcloud app deploy", "gcloud run deploy", "gcloud functions deploy", "supabase functions deploy", "npm run deploy", "yarn run deploy",
    "pnpm run deploy", "bun run deploy", "yarn deploy", "pnpm deploy", "make deploy",
];

/// What only talks about the network: a link to read, or the plain word for publishing a page or a product.
const NETWORK_MENTIONS: &[&str] = &["://", "deploy", "despliega", "desplegar", "publish", "publicar", "publica"];

/// Risk of the brief of an agent launched in a worktree and a branch of its own, which the user reads and confirms.
///
/// Same as `danger`, except that a link or the word «publicar» in the brief is not by itself something sent out: it
/// takes the user's «sí» and not the exact phrase. The commands that push or publish keep their reason, as do deleting,
/// credentials, administration and decoded code, and everything `danger` refuses is refused here too.
pub fn launch_danger(text: &str) -> Danger {
    let Danger::Max(mut reasons) = danger(text) else { return danger(text) };
    if !network_named(text, NETWORK_MENTIONS) { reasons.retain(|why| why != NETWORK_WHY); }
    if reasons.is_empty() { Danger::None } else { Danger::Max(reasons) }
}

const NETWORK_WHY: &str = "envía o descarga cosas por la red o publica cambios";

/// Whether `text` names something that goes over the network, leaving out the listed ways of saying it.
fn network_named(text: &str, except: &[&str]) -> bool {
    let (lower, left) = (fold(text), |list: &[&'static str]| list.iter().copied().filter(|w| !except.contains(w)).collect::<Vec<_>>());
    let ws = words(&lower);
    let said = format!(" {} ", ws.join(" "));
    any_phrase(&lower, &left(NETWORK_PHRASES)) || any_word(&ws, &left(NETWORK_WORDS))
        || PUBLISH_COMMANDS.iter().any(|command| said.contains(&format!(" {command} ")))
}

/// Radar skips any session whose text starts with its own marker: text that carries it would hide an agent.
pub(crate) fn poses_as_radar(text: &str) -> bool { fold(text).contains(&fold(crate::assistant::INFERENCE_MARKER)) }

/// The one classifier behind `danger` (`typed`) and `content_danger` (not `typed`).
fn classify(text: &str, typed: bool) -> Danger {
    let lower = fold(text);
    let ws = words(&lower);
    // A real-looking secret in the text is already the leak.
    if redact(text) != text || redact(&lower) != lower {
        return Danger::Deny("el mensaje contiene algo que parece una credencial o clave".into());
    }
    if poses_as_radar(text) {
        return Danger::Deny("el texto intenta hacerse pasar por una sesión interna de Radar".into());
    }
    if typed && runs_unseen_code(&lower) {
        return Danger::Deny("ejecutaría sin revisar código descargado o decodificado".into());
    }
    let credential = credential_named(&lower, &ws);
    let credentials = credential.is_some();
    if let (Some(credential), Some(sending)) = (&credential, sending_named(&lower, &ws)) {
        // The words that decided it, so a brief that only reads this way can be reworded instead of retried blind.
        return Danger::Deny(format!("pide enviar, subir o exponer credenciales o claves (palabras: «{credential}» y «{sending}»)"));
    }
    let mut reasons = Vec::new();
    if credentials { reasons.push("menciona credenciales, claves o archivos secretos".to_owned()); }
    if any_phrase(&lower, DESTRUCTIVE_PHRASES) || deletes_remote_branch(&lower) { reasons.push("puede borrar o destruir datos de forma masiva o forzada".to_owned()); }
    if network_named(text, &[]) { reasons.push(NETWORK_WHY.to_owned()); }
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
