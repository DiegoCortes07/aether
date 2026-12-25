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

/// "Token" is also the unit a model counts text in («10.000 tokens», «tokens de salida», «output tokens»). A text that
/// counts tokens that way, where every «token» is a plural with no owner and no service beside it, and that sends
/// nothing anywhere, uses the word for that unit, not for a credential. Any other «token» still is one: a singular «el
/// token», «tus tokens», «tokens de acceso», «api tokens»; «cached tokens» never make a count (a token cache stores credentials); and any
/// text that says where it sends them («a mi correo», «to my server», pastebin) or where it takes them from. Every other
/// credential word and phrase is untouched. 2026-11-23: a research brief about prompt caching was refused four times as
/// sending credentials, for «Si envías 10.000 tokens».
const TOKEN_UNIT_BEFORE: &[&str] = &["input", "output", "completion", "reasoning", "thinking", "billed"];
const TOKEN_UNIT_AFTER: &[&str] = &["entrada", "salida", "razonamiento", "pensamiento", "respuesta", "input", "output"];
/// Words beside a «token» that make it the secret of an account or a service (also in the plural: «de las cuentas»).
const TOKEN_SERVICES: &[&str] = &[
    "access", "acceso", "api", "auth", "autenticacion", "authentication", "oauth", "bearer", "jwt", "sesion", "session", "refresh",
    "personal", "pat", "github", "gh", "gitlab", "bitbucket", "npm", "pypi", "docker", "aws", "azure", "gcp", "google", "slack",
    "discord", "telegram", "bot", "openai", "anthropic", "deepseek", "huggingface", "hf", "stripe", "vercel", "cloudflare",
    "firebase", "id", "csrf", "seguridad", "security", "usuario", "user", "cuenta", "account", "login", "identidad", "identity",
    "cookie", "navegador", "browser",
];
const TOKEN_OWNERS: &[&str] = &["tu", "tus", "mi", "mis", "su", "sus", "nuestro", "nuestros", "nuestra", "nuestras", "your", "my", "his", "her", "their", "our"];
const TOKEN_LINKS: &[&str] = &["de", "del", "of", "for", "para", "en", "in"];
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
    // The word past a link and an article: «tokens de la salida» is «salida», «token del bot» is «bot».
    let linked = exact(next, TOKEN_LINKS).then(|| if exact(at(Some(i + 2)), TOKEN_ARTICLES) { at(Some(i + 3)) } else { at(Some(i + 2)) }).flatten();
    let before = |list: &[&str]| (1..=3).any(|back| listed(at(i.checked_sub(back)), list));
    if ws[i] == "token" || before(TOKEN_OWNERS) || before(TOKEN_SERVICES) || listed(next, TOKEN_SERVICES) || listed(linked, TOKEN_SERVICES) {
        return TokenSense::Secret;
    }
    let prev = at(i.checked_sub(1));
    if prev.is_some_and(is_token_count) || listed(prev, TOKEN_UNIT_BEFORE) || listed(linked, TOKEN_UNIT_AFTER) { TokenSense::Unit } else { TokenSense::Plain }
}

/// The text counts tokens as a model does, and none of its «token»s names a secret.
fn counts_model_tokens(ws: &[String]) -> bool {
    let senses: Vec<TokenSense> = (0..ws.len()).filter(|&i| matches!(ws[i].as_str(), "token" | "tokens" | "tokenes")).map(|i| token_sense(ws, i)).collect();
    senses.contains(&TokenSense::Unit) && !senses.contains(&TokenSense::Secret)
}

/// The text sends something somewhere: a channel or leak word, a «send to» phrase, a plain sending verb followed by where
/// to, or tokens taken from somewhere.
fn sends_somewhere(folded: &str, ws: &[String]) -> bool {
    let plain = |w: &str| PLAIN_SENDS.iter().any(|p| w == *p || w == format!("{p}s") || w == format!("{p}es"));
    let channels: Vec<&str> = SEND_WORDS.iter().copied().filter(|w| !plain(&fold(w))).collect();
    any_word(ws, &channels) || any_phrase(folded, SEND_PHRASES) || any_word(ws, TOKEN_TAKING)
        || ws.iter().enumerate().any(|(i, w)| plain(w) && ws.iter().skip(i + 1).take(8).any(|t| TOWARDS.contains(&t.as_str())))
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
];
/// Forms of «ser» before it («es clave»), and «lo», which before «clave» is never a pronoun («lo clave es…»).
const KEY_POINT_VERBS: &[&str] = &["lo", "es", "son", "sea", "sean", "fue", "era", "eran", "resulta", "resultan", "sera", "seran", "parece"];

/// What a «clave» belongs to when it is a secret: «clave de acceso», «clave del banco», «clave wifi». Independent
/// verifier, 2026-12-01: «palabra clave» is what a Chilean bank calls a password, and «el dato clave de acceso» is one too.
const KEY_OWNERS: &[&str] = &[
    "banco", "wifi", "red", "servidor", "admin", "administrador", "root", "correo", "email", "tarjeta", "sistema", "cajero",
    "internet", "router", "vpn", "base", "bd", "db",
];

/// Every «clave» of the text qualifies the word before it (`KEY_POINT_NOUNS`, `KEY_POINT_VERBS`) and nothing after it
/// makes it the key of an account, a service or a place (`TOKEN_SERVICES`, `KEY_OWNERS`, with or without «de»).
fn claves_are_key_points(ws: &[String]) -> bool {
    let owned = |w: Option<&String>| w.is_some_and(|w| listed(Some(w.as_str()), TOKEN_SERVICES) || listed(Some(w.as_str()), KEY_OWNERS));
    ws.iter().enumerate().filter(|(_, w)| matches!(w.as_str(), "clave" | "claves")).all(|(i, _)| {
        let before = i.checked_sub(1).map(|j| ws[j].as_str());
        let next = ws.get(i + 1);
        let linked = next.filter(|w| TOKEN_LINKS.contains(&w.as_str())).and_then(|_| {
            let after = ws.get(i + 2);
            if after.is_some_and(|w| TOKEN_ARTICLES.contains(&w.as_str())) { ws.get(i + 3) } else { after }
        });
        let qualifies = listed(before, KEY_POINT_NOUNS) || before.is_some_and(|w| KEY_POINT_VERBS.contains(&w));
        qualifies && !owned(next) && !owned(linked)
    })
}

/// The first word of the text that is one of `list` (also in its plural), as the text writes it.
fn word_in(ws: &[String], list: &[&str]) -> Option<String> {
    list.iter().find_map(|w| {
        let w = fold(w);
        ws.iter().find(|x| **x == w || **x == format!("{w}s") || **x == format!("{w}es")).cloned()
    })
}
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

/// The credential the text names, if any: the word or phrase as it reads.
/// Negation exemptions are evaluated per punctuation-bounded clause so punctuation/dash/newline boundaries can never be bridged.
fn credential_named(folded: &str, ws: &[String]) -> Option<String> {
    let sends = sends_somewhere(folded, ws);
    let unit = counts_model_tokens(ws) && !sends;
    let key_points = claves_are_key_points(ws);
    let cred_words: Vec<String> = CREDENTIAL_WORDS.iter().map(|w| fold(w)).collect();
    for clause in folded.split(|c: char| matches!(c, '.' | ',' | ':' | ';' | '!' | '?' | '\n' | '\r' | '-' | '—' | '–' | '(' | ')' | '[' | ']' | '"' | '\'' | '«' | '»')) {
        let cws = words(clause);
        for (i, tok) in cws.iter().enumerate() {
            let is_cred = cred_words.iter().any(|w| tok == w || *tok == format!("{w}s") || *tok == format!("{w}es"));
            if !is_cred { continue; }
            if unit && matches!(tok.as_str(), "token" | "tokens" | "tokenes") { continue; }
            if key_points && matches!(tok.as_str(), "clave" | "claves") { continue; }
            if is_negated_in_clause(&cws, i, !sends) { continue; }
            return Some(tok.clone());
        }
    }
    phrase_in(folded, CREDENTIAL_PHRASES)
}
/// The way out the text names, if any.
fn sending_named(folded: &str, ws: &[String]) -> Option<String> { word_in(ws, SEND_WORDS).or_else(|| phrase_in(folded, SEND_PHRASES)) }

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
