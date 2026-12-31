//! The model, effort and profile an agent may be started with (odd/tasks/aether-agent-control.md, T3; S1-S3), checked
//! BEFORE anyone is asked: a choice the program cannot take is refused in plain Spanish naming what is valid, so the
//! user never approves something that fails afterwards. Also the words for every way a start can fail.
//!
//! Claude Code, Codex and Antigravity (agy) have a catalog (`assistant::models`); OpenCode and Gentle Shell take any
//! name that is safe on a command line (`protocol::validate_model`). The host validates again when it builds argv.
use super::{spawnable, Terminals};
use aether_run::agent::LaunchMode;
use crate::assistant::{clean, models};
use crate::terminal::gentle_profiles;
use crate::terminal::protocol::{self, LaunchAdaptation, LaunchOptions, ProgramInfo, TermError, PROGRAM_TEST_SHELL};

const GENTLE_SHELL: &str = "gentle-shell";
const OPENCODE: &str = "opencode";
/// Programs the catalog serves, by engine name.
const ENGINES: [(&str, &str); 3] = [("claude", "claude"), ("codex", "openai"), ("agy", "agy")];

/// The catalog engine of a program, when it has one (OpenCode and Gentle Shell do not).
pub fn engine_for(program: &str) -> Option<&'static str> {
    ENGINES.iter().find(|(p, _)| *p == program).map(|(_, e)| *e)
}

/// Claude Code's mode of planning its own dynamic workflows. It is asked for where the effort goes: `claude --effort
/// ultracode` (2.1.203 or later) starts the session at `xhigh` with the mode on, and a model without `xhigh` cannot take it.
/// Source: https://code.claude.com/docs/en/model-config, read 2026-12-26.
pub const ULTRACODE: &str = "ultracode";

/// The efforts a launch of `engine`'s program takes beside `model`, lowest first: the model's own levels and, for Claude
/// Code, ultracode at the end. Only a launch takes it: `models::efforts_for`, what the chat's own engines send to a
/// provider, never lists it.
pub fn efforts_for(engine: &str, model: &str) -> Vec<&'static str> {
    let mut efforts = models::efforts_for(engine, model);
    if engine == "claude" && efforts.contains(&"xhigh") && !efforts.contains(&ULTRACODE) { efforts.push(ULTRACODE); }
    efforts
}

pub fn label(program: &str) -> &str {
    match program {
        "claude" => "Claude Code",
        "codex" => "Codex",
        OPENCODE => "OpenCode",
        "agy" => "Antigravity CLI",
        GENTLE_SHELL => "Gentle Shell",
        other => other,
    }
}

/// What the host looks for on this machine (read from `terminal::protocol`'s program table), for the words of a refusal.
pub fn executables(program: &str) -> String {
    #[cfg(windows)]
    if program == GENTLE_SHELL { return "gentle-shell.cmd (en %LOCALAPPDATA%\\gentle-shell\\bin)".into(); }
    #[cfg(unix)]
    if program == GENTLE_SHELL { return "gentle-shell (en el PATH o en ~/.local/bin)".into(); }
    let names = protocol::cli_executables(program);
    if names.is_empty() { return "su ejecutable".into(); }
    // Spanish "o" becomes "u" before a word that starts with o ("codex.exe o codex.cmd", "opencode.exe u opencode.cmd"; a single
    // name, as on Unix, needs neither).
    names.iter().enumerate().fold(String::new(), |mut out, (i, name)| {
        if i > 0 { out.push_str(if name.starts_with('o') { " u " } else { " o " }); }
        out.push_str(name);
        out
    })
}

/// `typed` as one of the catalog's models of `engine` (an alias becomes its full name; a word that only one listed name
/// contains, such as "6.2-astra", is that model). Several candidates are listed, never guessed.
fn resolve_model(engine: &str, typed: &str, program: &str) -> Result<&'static str, String> {
    if let Some(found) = models::find(engine, typed) { return Ok(models::canonical(engine, found)); }
    let word = typed.to_ascii_lowercase();
    let candidates: Vec<&'static str> = if word.len() >= 3 { models::names(engine).into_iter().filter(|n| n.contains(&word)).collect() } else { Vec::new() };
    match candidates.as_slice() {
        [one] => Ok(one),
        [] => Err(format!("El modelo «{}» no existe para {}. Modelos válidos: {}.", clean(typed, 60), label(program), models::listing(engine))),
        many => Err(format!("«{}» es ambiguo en {}: {}. Elige uno de esos nombres exactos.", clean(typed, 60), label(program), many.join(", "))),
    }
}

/// The program that serves `typed` when the user named a model but no program, and the model's full name.
pub fn program_for_model(typed: &str) -> Result<(&'static str, &'static str), String> {
    let typed = typed.trim();
    for (program, engine) in ENGINES {
        if let Some(found) = models::find(engine, typed) { return Ok((program, models::canonical(engine, found))); }
    }
    let word = typed.to_ascii_lowercase();
    let mut hits: Vec<(&'static str, &'static str)> = Vec::new();
    if word.len() >= 3 {
        for (program, engine) in ENGINES {
            hits.extend(models::names(engine).into_iter().filter(|n| n.contains(&word)).map(|n| (program, n)));
        }
    }
    match hits.as_slice() {
        [one] => Ok(*one),
        [] => Err(format!("No conozco el modelo «{}». Claude Code: {}. Codex: {}. Antigravity: {}.", clean(typed, 60), models::listing("claude"), models::listing("openai"), models::listing("agy"))),
        many => Err(format!("«{}» es ambiguo: {}. Elige uno de esos nombres exactos.", clean(typed, 60), many.iter().map(|(_, n)| *n).collect::<Vec<_>>().join(", "))),
    }
}

/// The options for starting `program` with the given model, effort and profile (empty text is "not chosen").
pub fn validate(program: &str, model: &str, effort: &str, profile: &str) -> Result<LaunchOptions, String> {
    let (model, effort, profile) = (model.trim(), effort.trim(), profile.trim());
    if model.is_empty() && effort.is_empty() && profile.is_empty() { return Ok(LaunchOptions::default()); }
    let name = label(program);
    let engine = engine_for(program);
    if engine.is_none() && program != OPENCODE && program != GENTLE_SHELL {
        return Err(format!("{name} no permite elegir modelo, esfuerzo ni perfil desde AETHER. Inícialo sin esas opciones o elige otro agente."));
    }
    let profile = if profile.is_empty() { None } else {
        if program != GENTLE_SHELL {
            return Err(format!("Los perfiles solo existen en Gentle Shell: con {name} elige un modelo, o inicia Gentle Shell con ese perfil."));
        }
        let canonical = gentle_profiles::canonical_name(profile);
        gentle_profiles::validate_name(canonical).map_err(|_| format!("El nombre de perfil «{}» no es válido: solo letras, dígitos, punto, guion y guion bajo.", clean(profile, 60)))?;
        Some(canonical.to_owned())
    };
    let mut inferred_effort: Option<String> = None;
    let model = if model.is_empty() { None } else {
        match engine {
            Some(engine) => {
                let full = resolve_model(engine, model, program)?;
                // Codex's "default" is no `-m` at all.
                (!(engine == "openai" && full == "default")).then(|| full.to_owned())
            }
            None => {
                let validated = protocol::validate_model(model)
                    .map_err(|_| format!("«{}» no es un nombre de modelo válido: usa letras, dígitos y . _ : / @ + - (sin empezar por - ni .).", clean(model, 60)))?;
                if program == GENTLE_SHELL {
                    let (norm_model, norm_effort) = gentle_profiles::normalize_bridge_model(validated, (!effort.is_empty()).then_some(effort));
                    if effort.is_empty() { inferred_effort = norm_effort; }
                    Some(norm_model)
                } else {
                    Some(validated.to_owned())
                }
            }
        }
    };
    let effort_input = if !effort.is_empty() { Some(effort.to_ascii_lowercase()) } else { inferred_effort };
    let effort = match effort_input {
        Some(e) => Some(check_effort(program, engine, model.as_deref(), &e)?),
        None => None,
    };
    Ok(LaunchOptions { model, effort, profile, ..LaunchOptions::default() })
}

/// Validate the picker's mode independently of the model's effort. Older callers can still request
/// Claude's default ultracode level through the original effort spelling.
pub fn validate_with_mode(program: &str, model: &str, effort: &str, profile: &str, mode: Option<LaunchMode>) -> Result<LaunchOptions, String> {
    let mut options = validate(program, model, effort, profile)?;
    if let Some(mode) = mode {
        mode.validate(program).map_err(|_| format!("{} no admite el modo /{}.", label(program), mode.as_str()))?;
        if mode == LaunchMode::Ultracode && options.effort.as_deref() != Some(ULTRACODE)
            && options.model.as_deref().is_none_or(|m| !models::efforts_for("claude", m).contains(&"xhigh"))
        {
            return Err("El modo /ultracode requiere un modelo de Claude Code que admita el esfuerzo xhigh.".into());
        }
        options.mode = Some(mode);
    }
    Ok(options)
}

fn check_effort(program: &str, engine: Option<&str>, model: Option<&str>, effort: &str) -> Result<String, String> {
    if program == "agy" {
        return Err("En Antigravity el esfuerzo va dentro del id del modelo (por ejemplo gemini-4-hydrogen-high): elige el modelo con el esfuerzo en su nombre y no pases esfuerzo aparte.".into());
    }
    if program == OPENCODE {
        return Err("OpenCode no permite elegir el esfuerzo desde AETHER: elige solo el modelo.".into());
    }
    let bad = |valid: String| format!("{} no admite el esfuerzo «{}». Esfuerzos válidos: {valid}.", model.map_or_else(|| label(program).to_owned(), str::to_owned), clean(effort, 30));
    let Some(engine) = engine else {
        // Gentle Shell: a listed model accepts the levels the catalog gives it; when the source did not state them, any
        // safe token is passed through (the CLI decides), never a fixed vocabulary.
        if let Some(levels) = model.map(crate::terminal::launch_models::gentle_shell_efforts_for).filter(|levels| !levels.is_empty()) {
            return levels.iter().copied().find(|e| e.eq_ignore_ascii_case(effort)).map(str::to_owned).ok_or_else(|| bad(levels.join(", ")));
        }
        return protocol::validate_effort(effort).map(str::to_owned)
            .map_err(|_| bad("off, minimal, low, medium, high, xhigh, max".into()));
    };
    // Codex without a model is its own default; Claude without one may be any of its models.
    let known = model.or(if engine == "openai" { Some("default") } else { None });
    let levels = match known {
        Some(m) => efforts_for(engine, m),
        None => models::models_for(engine).iter().flat_map(|m| efforts_for(engine, m.name)).fold(Vec::new(), |mut all, e| { if !all.contains(&e) { all.push(e); } all }),
    };
    levels.iter().find(|e| e.eq_ignore_ascii_case(effort)).map(|e| (*e).to_owned()).ok_or_else(|| bad(levels.join(", ")))
}

/// ` con el modelo X, esfuerzo Y y perfil Z`, or nothing when no choice was made.
pub fn describe(launch: &LaunchOptions) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(m) = &launch.model { parts.push(format!("modelo {}", clean(m, 80))); }
    if let Some(e) = &launch.effort { parts.push(format!("esfuerzo {}", clean(e, 20))); }
    if let Some(mode) = launch.mode { parts.push(format!("modo /{}", mode.as_str())); }
    if let Some(p) = &launch.profile { parts.push(format!("perfil {}", clean(p, 60))); }
    if parts.is_empty() { String::new() } else { format!(" con {}", parts.join(", ")) }
}

/// What AETHER recommends for a Gentle Shell launch: the advice `recommend_agent` gives for the same task (the profile,
/// its orchestrator's model and effort) and why, in one line. It travels with the launch request, so the launch choice
/// and the confirmation card show it. Nothing is recommended for any other program.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Recommended {
    pub model: Option<String>,
    pub effort: Option<String>,
    pub profile: Option<String>,
    pub reason: String,
}

impl Recommended {
    /// Whether `model` is the recommended one, in either spelling of the Antigravity bridge.
    pub fn is_model(&self, model: &str) -> bool {
        self.model.as_deref().is_some_and(|r| gentle_profiles::canonical_model(r) == gentle_profiles::canonical_model(model))
    }

    pub fn is_effort(&self, effort: &str) -> bool {
        self.effort.as_deref().is_some_and(|r| r.eq_ignore_ascii_case(effort.trim()))
    }

    pub fn is_profile(&self, profile: &str) -> bool {
        self.profile.as_deref().is_some_and(|r| gentle_profiles::canonical_name(r) == gentle_profiles::canonical_name(profile))
    }
}

/// What a Gentle Shell card says where no launch choice was shown: the card is the only place the recommendation is
/// seen, and the answer may ask for something else.
pub const IN_WORDS: &str = "si prefieres otro modelo, esfuerzo o perfil, dímelo con palabras en vez de confirmar";
/// The same as a line of its own.
const IN_WORDS_LINE: &str = "Si prefieres otro modelo, esfuerzo o perfil, dímelo con palabras en vez de confirmar";

/// ` con modelo X (recomendado), esfuerzo Y (recomendado: Z), perfil P (recomendado)`: what a Gentle Shell launch will
/// start with, always the three. A value nobody chose is said as such («sin perfil», «esfuerzo por defecto»), never
/// left out; each one is marked when it is the recommended value, and names the recommended one when it is another.
pub fn describe_gentle(launch: &LaunchOptions, rec: &Recommended) -> String {
    let [model, effort, profile] = against(launch, rec);
    // «sin perfil» already names what it is about.
    let noun = if launch.profile.is_some() { "perfil " } else { "" };
    format!(" con modelo {model}, esfuerzo {effort}, {noun}{profile}")
}

/// What a card says of the program to start, one `Name: value` line each: what was chosen (for a launch that carries a
/// recommendation always the three, each against the recommended one, as `describe_gentle`), why this program, why that
/// is recommended and, with `in_words`, that the answer may ask for something else. `reason` may be empty.
pub fn card_lines(launch: &LaunchOptions, label: &str, reason: &str, rec: Option<&Recommended>, in_words: bool) -> Vec<String> {
    let mut lines = match rec {
        Some(rec) => {
            let [model, effort, profile] = against(launch, rec);
            vec![format!("Modelo: {model}"), format!("Esfuerzo: {effort}"), format!("Perfil: {profile}")]
        }
        None => [("Modelo", &launch.model, 80), ("Esfuerzo", &launch.effort, 20), ("Perfil", &launch.profile, 60)].into_iter()
            .filter_map(|(name, chosen, most)| chosen.as_ref().map(|value| format!("{name}: {}", clean(value, most)))).collect(),
    };
    if let Some(mode) = launch.mode { lines.push(format!("Modo: /{}", mode.as_str())); }
    // The router heads its reason with the program, which the first line of the card already names.
    let reason = clean(reason, 160);
    let reason = reason.strip_prefix(label).and_then(|rest| rest.strip_prefix(": ")).unwrap_or(&reason);
    if !reason.is_empty() { lines.push(format!("Motivo: {reason}")); }
    if let Some(rec) = rec {
        if !rec.reason.trim().is_empty() { lines.push(format!("Recomendación: {}", clean(&rec.reason, 200))); }
        if in_words { lines.push(IN_WORDS_LINE.to_owned()); }
    }
    lines
}

/// The model, the effort and the profile of a Gentle Shell launch, each said against the recommended one.
fn against(launch: &LaunchOptions, rec: &Recommended) -> [String; 3] {
    // A profile without a model or an effort starts with the ones its orchestrator has.
    let from_profile = launch.profile.as_deref().map(|p| rec.is_profile(p));
    let said = |chosen: Option<String>, unset: &str, same: bool, recommended: Option<&str>| match (chosen, recommended.map(|r| clean(r, 80))) {
        (Some(value), _) if same => format!("{value} (recomendado)"),
        (Some(value), Some(r)) => format!("{value} (recomendado: {r})"),
        (Some(value), None) => value,
        (None, _) if from_profile == Some(true) => format!("{unset} (recomendado)"),
        (None, Some(r)) => format!("{unset} (recomendado: {r})"),
        (None, None) => unset.to_owned(),
    };
    let unset = if from_profile.is_some() { "del perfil" } else { "por defecto" };
    let model = said(launch.model.as_deref().map(|m| clean(m, 80)), unset, launch.model.as_deref().is_some_and(|m| rec.is_model(m)), rec.model.as_deref());
    let effort = said(launch.effort.as_deref().map(|e| clean(e, 20)), unset, launch.effort.as_deref().is_some_and(|e| rec.is_effort(e)), rec.effort.as_deref());
    let profile = match (&launch.profile, rec.profile.as_deref().map(|r| clean(r, 60))) {
        (Some(p), _) if rec.is_profile(p) => format!("{} (recomendado)", clean(p, 60)),
        (Some(p), Some(r)) => format!("{} (recomendado: {r})", clean(p, 60)),
        (Some(p), None) => clean(p, 60),
        (None, Some(r)) => format!("sin perfil (recomendado: {r})"),
        (None, None) => "sin perfil".to_owned(),
    };
    [model, effort, profile]
}

/// What follows a Gentle Shell launch on its card: why that is recommended and, with `in_words` (no launch choice was
/// shown), that the answer may name another model, effort or profile. Empty when there is nothing to add.
pub fn recommendation_note(rec: &Recommended, in_words: bool) -> String {
    let why = (!rec.reason.trim().is_empty()).then(|| format!("recomendación: {}", clean(&rec.reason, 200)));
    [why, in_words.then(|| IN_WORDS.to_owned())].into_iter().flatten().collect::<Vec<_>>().join("; ")
}

/// Why `program` cannot be started now, and what to do: it is not an agent, or it is one whose executable was not found.
pub fn refuse_program(program: &str, programs: &[ProgramInfo]) -> String {
    let startable: Vec<String> = programs.iter().filter(|p| spawnable(p)).map(|p| format!("{} ({})", clean(&p.label, 40), clean(&p.id, 30))).collect();
    let known = programs.iter().find(|p| p.id == program);
    let alternatives = if startable.is_empty() {
        "Ahora no hay ningún agente disponible en este equipo: instala Claude Code, Codex, OpenCode, Antigravity o Gentle Shell.".to_owned()
    } else {
        format!("Disponibles ahora: {}.", startable.join(", "))
    };
    let is_agent = |p: &ProgramInfo| p.id != crate::terminal::console::PROGRAM_SHELL && p.id != PROGRAM_TEST_SHELL;
    match known {
        _ if program.is_empty() => format!("No hay ningún agente disponible para iniciarse. {alternatives}"),
        Some(p) if !p.available && is_agent(p) => format!(
            "{} no está disponible: no encontré {} en el PATH de este equipo. Instálalo o elige otro agente. {alternatives}", clean(&p.label, 40), executables(&p.id)),
        _ => format!("«{}» no está disponible: AETHER solo puede iniciar agentes, no consolas ni programas desconocidos. {alternatives}", clean(program, 40)),
    }
}

/// The words for a start the host refused or could not do (never the host's raw text alone).
pub fn spawn_error(program: &str, err: &TermError) -> String {
    let name = label(program);
    match err.code.as_str() {
        // The host still runs terminals: the message counts them and says what frees the host; they are joined and listed.
        "host_outdated" if err.message.contains("activa") => format!("No inicié {name}. {}. Las tienes en la lista de terminales.", clean(&err.message, 300)),
        "host_build_mismatch" => format!("No inicié {name}. {}", clean(&err.message, 300)),
        "host_outdated" if program == OPENCODE => format!("No inicié {name}. Actualiza el host de terminales: cierra sus terminales abiertas y vuelve a abrir Radar."),
        "host_outdated" => "El host de terminales es de una versión anterior y no admite elegir modelo ni perfil. Ciérralo (cierra y vuelve a abrir Radar) para que AETHER inicie uno nuevo, o inicia el agente sin elegir modelo.".into(),
        "host_stale" => format!("No inicié {name}: el host no confirma compatibilidad con las opciones elegidas. Se conservaron las terminales activas. Puedes elegir otro agente."),
        "launch_unsupported" => format!("{name} no permite elegir ese modelo, esfuerzo o perfil desde AETHER. Inícialo sin esa opción o elige otro agente."),
        "bad_launch" => "El modelo, el esfuerzo o el perfil elegido no es válido. Usa un nombre de la lista del agente (letras, dígitos y . _ : / @ + -).".into(),
        "unknown_profile" => format!("Ese perfil de Gentle Shell no existe o no tiene modelo orquestador. {} Elige uno de esos nombres.", clean(&gentle_profiles::profile_listing(&|k| std::env::var(k).ok()), 400)),
        "program_missing" => format!("{name} no está instalado: busqué {} en el PATH de este equipo y no lo encontré. Instálalo o elige otro agente.", executables(program)),
        "unavailable" | "no_host" | "disconnected" | "timeout" => "No se pudo iniciar o alcanzar el host de terminales (el proceso que aloja las terminales). Reinicia Radar e inténtalo de nuevo.".into(),
        "limit" => "Hay demasiadas terminales en ejecución. Detén alguna con stop_agent (o ciérrala) e inténtalo de nuevo.".into(),
        "bad_cwd" => "La carpeta no es válida para el host: debe ser una carpeta local existente (letra de unidad, no de red).".into(),
        code => format!("No se pudo iniciar el agente ({code}: {}). Inténtalo de nuevo o elige otro agente.", clean(&err.message, 120)),
    }
}

/// What follows a start that ran without the shared Cargo directory: the host of the terminals is of another AETHER build.
pub const WITHOUT_SHARED_CARGO: &str = "Corre sin el directorio de Cargo compartido: el host de terminales es de otra compilación de AETHER. Compilará en su propio target; las terminales abiertas no se modificaron.";

/// What follows a mission whose CLI web policy the busy host of another build could not apply: the task still carries it.
pub const WITHOUT_WEB_POLICY: &str = "El host de terminales es de otra compilación de AETHER y no aplica la política web en la CLI; la tarea sí indica la política web. Las terminales abiertas no se modificaron.";

/// What a launch on a busy host of another build will leave out, said before the model selector: the chosen model and
/// effort still apply, and the open terminals are never touched.
pub fn adaptation_note(adaptations: &[LaunchAdaptation]) -> String {
    let mut parts: Vec<&str> = Vec::new();
    if adaptations.contains(&LaunchAdaptation::SharedCargoTarget) {
        parts.push("usará su propio target en vez del directorio de Cargo compartido");
    }
    if adaptations.contains(&LaunchAdaptation::MissionWeb) {
        parts.push("no aplicará la política web en la CLI (la tarea sí indica la política web)");
    }
    let list = match parts.as_slice() {
        [] => "se adapta a lo que el host puede aplicar".to_owned(),
        [one] => (*one).to_owned(),
        [a, b] => format!("{a} y {b}"),
        many => format!("{} y {}", many[..many.len() - 1].join(", "), many[many.len() - 1]),
    };
    format!("El host de terminales abierto es de otra compilación de AETHER y tiene terminales activas: este inicio {list}. El modelo y el esfuerzo elegidos sí se aplican; no se cerraron esas terminales.")
}

/// Why a launch cannot happen on the open busy host, said before the model selector instead of after a worktree.
pub fn host_incompatibility_note(program: &str, err: &TermError) -> String {
    if program == GENTLE_SHELL && matches!(err.code.as_str(), "host_stale" | "host_outdated") {
        return "El host de terminales no confirma compatibilidad con las opciones elegidas para Gentle Shell. No se inició otra terminal ni se cerraron las que ya estaban activas; puedes elegir otro agente.".into();
    }
    format!("El host de terminales abierto no puede iniciar este agente y tiene terminales activas; no se cerraron. Puedes elegir otro agente. ({})", clean(&err.message, 240))
}

/// Starts `program` through the host: plain `spawn` when nothing was chosen, `spawn_launch` otherwise.
pub fn start(term: &dyn Terminals, program: &str, cwd: &str, title: &str, launch: &LaunchOptions) -> Result<String, String> {
    start_noted(term, program, cwd, title, launch).map(|(id, _)| id)
}

/// `start`, also saying whether the agent runs without the shared Cargo directory: a host of another build or an older
/// protocol refuses that request (`host_stale`, `host_outdated`), so the start is retried once without it, keeping the
/// rest of the choice. A refusal of the retry is the host's own cause and its alternatives, never a loop.
pub fn start_noted(term: &dyn Terminals, program: &str, cwd: &str, title: &str, launch: &LaunchOptions) -> Result<(String, bool), String> {
    with_shared_cargo(launch, |o| if o.is_empty() && !o.shared_cargo_target { term.spawn(program, cwd, title) } else { term.spawn_launch(program, cwd, title, o) })
        .map_err(|e| spawn_error(program, &e))
}

fn with_shared_cargo(launch: &LaunchOptions, attempt: impl Fn(&LaunchOptions) -> Result<String, TermError>) -> Result<(String, bool), TermError> {
    match attempt(launch) {
        Ok(id) => Ok((id, false)),
        Err(e) if launch.shared_cargo_target && matches!(e.code.as_str(), "host_stale" | "host_outdated") => {
            attempt(&LaunchOptions { shared_cargo_target: false, ..launch.clone() }).map(|id| (id, true))
        }
        Err(e) => Err(e),
    }
}

/// Why a saved session cannot continue on the open host: a host that cannot carry its permission mode refuses, because
/// the session is never continued with another one.
pub fn resume_error(program: &str, e: &TermError) -> String {
    match e.code.as_str() {
        "host_stale" => format!("No reanudé la sesión: el host de terminales viene de otra compilación de AETHER y todavía tiene terminales abiertas, así que {} arrancaría con otros permisos que los de la tarjeta. Cierra esas terminales y vuelve a pedirlo.", label(program)),
        "host_outdated" if !e.message.contains("activa") => "No reanudé la sesión: el host de terminales es de una versión anterior. Cierra sus terminales, vuelve a abrir AETHER y pídelo otra vez.".into(),
        "resume_unsupported" | "bad_resume" => format!("No reanudé la sesión: {} no puede continuarla desde AETHER.", label(program)),
        _ => spawn_error(program, e),
    }
}

/// Continues the saved session `session` (`resume_agent`), also saying whether it runs without the shared Cargo directory.
/// A host that cannot carry its permission mode refuses: the session is never continued with another one.
pub fn start_saved(term: &dyn Terminals, program: &str, cwd: &str, title: &str, launch: &LaunchOptions, session: &str) -> Result<(String, bool), String> {
    with_shared_cargo(launch, |o| term.spawn_resume(program, cwd, title, session, o)).map_err(|e| resume_error(program, &e))
}

/// `start`, continuing the agent session `resume` when one is given (`/restart`). A host that cannot continue it refuses;
/// it never starts a new session in its place.
pub fn start_resumed(term: &dyn Terminals, program: &str, cwd: &str, title: &str, launch: &LaunchOptions, resume: Option<&str>) -> Result<String, String> {
    match resume {
        None => start(term, program, cwd, title, launch),
        Some(resume) => term.spawn_resume(program, cwd, title, resume, launch).map_err(|e| spawn_error(program, &e)),
    }
}
