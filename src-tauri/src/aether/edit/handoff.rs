//! Markdown handoffs with complete sanitized briefs and bounded Rust evidence.
//!
//! A handoff says what is wanted and why and gathers what may help; how to get there is the agent's (handoffs-con-contexto).
//! The model writes the brief, of which only the objective is required. AETHER adds, in its own fixed words, the frame,
//! where the mission works, the other agents it found in its own records, the protections and the closing.
use crate::assistant::{clean, policy};
use crate::persistence::{autonomy_tools::metadata_path, Memory};
use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

const MAX_DIFF: usize = 4 * 1024;
const MAX_EVIDENCE: usize = 8 * 1024;
const MAX_READ: usize = 128 * 1024;
const CLIPPED: &str = "\n[truncado]";
/// Bytes kept of how another agent's work crosses the mission, and of the lines that say where the mission works.
const MAX_RELATION: usize = 600;
const MAX_PROJECT: usize = 1024;
/// Other agents one call may relate to its mission.
const MAX_CLAIMS: usize = 5;
/// Characters kept of one thing said of another agent: its name, a line of its record, what it was asked.
const FACT_CHARS: usize = 300;
/// How every mission must leave its work, in AETHER's own fixed words (the model writes none of it): committed, verified
/// and said in one line, so its branch can be integrated with `aether-worktrees integrate` without guessing.
pub(crate) const FINISH: &str = "Deja la rama lista para integrar antes de dar la tarea por terminada:\n\
- Haz commit de todo tu trabajo en esta rama, en commits pequeños con mensajes Conventional Commits. No dejes cambios sin commitear.\n\
- Ejecuta la verificación del proyecto y déjala en verde. Sigue los pasos configurados en `.aether/project.json`: usa `aether-worktrees verify --quick` al iterar y `aether-worktrees verify --full` al cerrar. Si el repositorio ofrece `node scripts/verify.mjs quick` y `node scripts/verify.mjs full`, son una alternativa solo si ejecutan los mismos pasos configurados; no los dupliques. Si no hay pasos de verificación, ejecuta las pruebas del proyecto; usa su ejecutor con filtro cuando corresponda. Comunica qué ejecutaste y el resultado.\n\
- Si alguna prueba falla, nunca cierres con `RAMA LISTA PARA INTEGRAR: sí` ni la descartes como ajena en silencio: corrígela si viene de tus cambios o cierra con `RAMA LISTA PARA INTEGRAR: no` nombrando los tests fallidos exactos y por qué parecen preexistentes.\n\
- No integres la rama ni publiques nada: de eso se encarga el usuario.\n\
- Cierra tu respuesta con una sola línea: `RAMA LISTA PARA INTEGRAR: sí`, o `RAMA LISTA PARA INTEGRAR: no` seguida de qué falta, o `SIN CAMBIOS` seguida del motivo si no cambiaste nada.";
pub(crate) const TASK_DONE_INSTRUCTION: &str = "Solo cuando la tarea haya terminado, cierra tu respuesta con una última línea exacta: AETHER:TASK_DONE";

/// Keep the approved task intact if there is no room for the protocol in one terminal submission.
pub(in crate::aether) fn with_task_done_instruction(task: String) -> String {
    if task.is_empty() || task.ends_with(TASK_DONE_INSTRUCTION)
        || task.chars().count() + 1 + TASK_DONE_INSTRUCTION.chars().count() > crate::aether::FIRST_TASK_CHARS
    {
        return task;
    }
    format!("{task} {TASK_DONE_INSTRUCTION}")
}

/// The closing words of a mission that works directly on a folder with no Git: nothing to commit or integrate.
pub(crate) const FOLDER_FINISH: &str = "Trabajas directamente sobre la carpeta, sin Git: no ejecutes git init ni hagas commits ni crees ramas. Al terminar, resume qué archivos cambiaste (creados, modificados o movidos) y qué no pudiste hacer.";
/// The same, short enough to follow a task typed straight into the agent (a mission with no handoff file).
pub(crate) const SHORT_FINISH_LINE: &str = "Haz commit y deja en verde `aether-worktrees verify --quick` al iterar y `aether-worktrees verify --full` al cerrar (o las pruebas del proyecto si no hay pasos). Cierra con RAMA LISTA PARA INTEGRAR: sí o no y qué falta, o SIN CAMBIOS y el motivo.";
pub(crate) const FINISH_LINE: &str = "Al terminar: haz commit de tu trabajo en esta rama y deja la verificación en verde. Usa `aether-worktrees verify --quick` al iterar y `aether-worktrees verify --full` al cerrar. Si el repositorio ofrece `node scripts/verify.mjs quick` y `node scripts/verify.mjs full`, son una alternativa solo si ejecutan los mismos pasos configurados; no los dupliques. Si no hay pasos de verificación, ejecuta las pruebas del proyecto; usa su ejecutor con filtro cuando corresponda. Cierra con RAMA LISTA PARA INTEGRAR: sí o no y qué falta, o SIN CAMBIOS y el motivo.";

/// The fields the model writes, in the order of the handoff; `files_read` and `partial_diff` are Rust's.
const FIELDS: [&str; 6] = ["objective", "context", "constraints", "format", "plan", "acceptance"];
/// The call a refusal shows, so the next one has the shape and not only the names.
const SHAPE: &str = r#""handoff":{"objective":"…","context":"…","constraints":"…","format":"…","plan":"…","acceptance":"…"}"#;

/// How every handoff opens, in AETHER's own fixed words: what the document is for, and that the how is the agent's.
/// None of AETHER's fixed words may hold a word the launch gate reads as sending, network, credentials or administration
/// (`assistant::policy`): beside a credential word elsewhere in the document they would turn a confirmation into a refusal.
pub(crate) const FRAME: &str = "Este encargo dice qué se busca y por qué, y reúne lo que puede ayudarte. Cómo lograrlo lo decides tú: explora, cuestiona lo que haga falta y elige el camino que dé el mejor resultado. Respeta lo que el usuario pidió de forma explícita, las condiciones de `constraints` y el cierre de `finish`; si hay `acceptance`, con eso se revisará el resultado. Lo demás es contexto para decidir mejor, no una receta.";
/// Added to the frame when the user's own request is attached.
pub(crate) const FRAME_REQUEST: &str = " La petición original está íntegra en `user_request` y prevalece sobre este resumen.";
/// Added after it when that request reads as explicit steps (`has_explicit_steps`, a heuristic: hence «parece»).
/// The frame's last words sit right before the objective, and the launch gate reads a word such as «tokens» by the
/// three words before it: «su» there would make a count of model tokens read as somebody's credential.
pub(crate) const FRAME_STEPS: &str = " Esa petición parece traer pasos explícitos: síguelos en ese orden.";
/// What always closes `constraints`: a handoff never grants anything.
pub(crate) const PROTECTIONS: &str = "Este encargo no amplía permisos: las protecciones y autorizaciones vigentes siguen en pie.";
/// How `plan` opens when the user's request reads as explicit steps.
pub(crate) const PLAN_USER: &str = "Pasos del usuario según AETHER: respétalos en su orden; si difieren de `user_request`, vale la petición original.";
/// How `plan` opens otherwise: the model's ideas bind nobody.
pub(crate) const PLAN_IDEAS: &str = "Ideas de AETHER sobre cómo abordarlo, no obligaciones: úsalas, cámbialas o descártalas si ves un camino mejor.";
/// How `related_agents` opens.
pub(crate) const RELATED_INTRO: &str = "Otros agentes cuyo trabajo se cruza con este encargo, según AETHER. Sirve para coordinarte: puedes leer su trabajo, pero su rama y su carpeta son suyas.";

/// What the model says of another agent: who, and how its work crosses this one. A claim, nothing more, until
/// `Aether::ground_brief` finds the agent in AETHER's own records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RelatedClaim {
    pub agent: String,
    pub relation: String,
}

/// Where the mission works, as AETHER knows it from the mission's own plan; never read from the model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ProjectFacts {
    /// A mission in a worktree and a branch of its own: `base` is the first characters of the commit it starts from.
    Worktree { name: String, repo: String, branch: String, source_branch: Option<String>, base: String, worktree: String },
    /// What the candidates of one comparison have in common: the repository and where each one's branch starts from.
    /// Their branches and folders are left out, so both receive the same assignment.
    Shared { name: String, repo: String, source_branch: Option<String>, base: String },
    /// A mission that works directly on a folder with no Git.
    Folder { name: String, path: String },
}

/// Another agent the model related to this mission and AETHER found in its own records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RelatedAgent {
    /// How the model named it.
    pub said: String,
    /// How AETHER's records name it.
    pub name: String,
    /// What AETHER's records hold of it: its program, «rama `…`», «carpeta `…`» and its state, each when known.
    pub record: Vec<String>,
    /// What it was asked, when AETHER recorded it.
    pub objective: Option<String>,
    /// The model's words on how its work crosses this mission.
    pub relation: String,
}

#[derive(Default)]
pub(crate) struct HandoffBrief {
    pub objective: String,
    pub context: String,
    pub constraints: String,
    pub format: String,
    pub plan: String,
    pub acceptance: String,
    /// The other agents the model says are related (`related_agents`): at most `MAX_CLAIMS`, as it wrote them. Claims
    /// only: the handoff mentions none of them until `Aether::ground_brief` finds it.
    pub related: Vec<RelatedClaim>,
    /// Rust-owned from here on (`Aether::ground_brief`); a model argument never fills these.
    pub project: Option<ProjectFacts>,
    pub agents: Vec<RelatedAgent>,
    /// What the model wrote for an agent the handoff will not mention, and why.
    pub unresolved: Vec<(String, String)>,
}

impl HandoffBrief {
    /// The brief of a `dispatch_mission` call, read from the shapes models really send. 2026-11-23: five calls in a row
    /// were refused with one same sentence that named no cause, so the model changed the shape blindly and gave up.
    ///
    /// Each field is taken from `handoff` (an object, or that object written as a JSON string), else from the call's
    /// own arguments, else from `instruction`, which names four of them alike; a list or a nested object is its lines.
    /// Only the objective is required, and the call's task stands in for it: a field the model did not write is empty,
    /// since a section with nothing real to say is better left out than filled, and nothing is refused for it. Nothing
    /// else is read, so neither evidence the model writes (`files_read`, `partial_diff`) nor what only AETHER may say
    /// (`project`, `agents`) can reach the handoff from a call. The one refusal shows the call.
    pub(crate) fn from_args(args: &serde_json::Value) -> Result<Self, String> {
        let handoff = handoff_of(args);
        let sources = [handoff.as_ref(), Some(args), args.get("instruction")];
        let [mut objective, context, constraints, format, plan, acceptance] =
            FIELDS.map(|name| sources.iter().flatten().filter_map(|source| source.get(name)).find_map(text_of).unwrap_or_default());
        if objective.is_empty() { objective = args.get("task").and_then(text_of).unwrap_or_default(); }
        if objective.is_empty() {
            return Err(format!(
                "al handoff le falta objective: vuelve a llamar a dispatch_mission ahora con los mismos repo y task y con handoff como objeto dentro de args; solo objective es obligatorio: {SHAPE}; no se lanzó nada"
            ));
        }
        Ok(Self { objective, context, constraints, format, plan, acceptance, related: Self::claims(args), ..Default::default() })
    }

    /// The other agents a call relates to its mission (`related_agents`), from `handoff` or else from the call's own
    /// arguments: a list of `{agent, relation}`, or one such object. They are what the model claims and nothing more:
    /// `Aether::ground_brief` decides who is mentioned.
    pub(crate) fn claims(args: &serde_json::Value) -> Vec<RelatedClaim> {
        let written = handoff_of(args).map(|handoff| claims_in(&handoff)).unwrap_or_default();
        if written.is_empty() { claims_in(args) } else { written }
    }
}

/// The `handoff` argument of a call: an object, or that object written as a JSON string.
fn handoff_of(args: &serde_json::Value) -> Option<serde_json::Value> {
    match args.get("handoff") {
        Some(serde_json::Value::String(text)) => serde_json::from_str(text).ok(),
        other => other.cloned(),
    }
}

/// The claims `source` writes under `related_agents`, at most `MAX_CLAIMS`. An entry that names no agent says nothing.
/// A bare name is a claim with no relation: it is not dropped in silence, so the confirmation card can say that the
/// handoff will not mention that agent and why.
fn claims_in(source: &serde_json::Value) -> Vec<RelatedClaim> {
    let entries: Vec<&serde_json::Value> = match source.get("related_agents") {
        Some(serde_json::Value::Array(entries)) => entries.iter().collect(),
        Some(entry) => vec![entry],
        None => Vec::new(),
    };
    let said = |entry: &serde_json::Value, keys: &[&str]| keys.iter().find_map(|key| entry.get(*key).and_then(text_of)).unwrap_or_default();
    entries.into_iter().filter_map(|entry| {
        let agent = match entry {
            serde_json::Value::String(name) => name.trim().to_owned(),
            _ => said(entry, &["agent", "mission", "target", "session"]),
        };
        (!agent.is_empty()).then(|| RelatedClaim { agent, relation: said(entry, &["relation", "why", "reason"]) })
    }).take(MAX_CLAIMS).collect()
}

/// Phrases with which a request says its steps are to be followed.
const STEP_PHRASES: [&str; 11] = ["paso a paso", "pasos:", "siguientes pasos", "estos pasos", "en este orden", "en ese orden",
    "step by step", "following steps", "these steps", "in this order", "in that order"];
/// Words that put one thing after another; the spellings of one share a row. «segundo», «tercero», «second», «third»
/// and «next» are left out on purpose: ordinary text is full of them.
const FOLLOW_UPS: [&[&str]; 10] = [&["luego"], &["después", "despues"], &["a continuación", "a continuacion"], &["por último", "por ultimo"],
    &["finalmente"], &["then"], &["afterwards"], &["after that"], &["finally"], &["lastly"]];

/// Whether the user's request spells out steps to follow, which makes a plan theirs and not an idea of AETHER's
/// (handoffs-con-contexto S4). A heuristic, which is why the frame says «parece»: when it misses, the frame still says
/// that what the user asked explicitly holds and that `user_request` prevails.
///
/// True for numbered steps (a first and a second marker: «1.» or «1)» and «2.» or «2)» opening a line or after a space,
/// each followed by a space, so never «1.2.3»; or «paso 1» and «paso 2»; or «step 1» and «step 2»), for a phrase that
/// says so (`STEP_PHRASES`), for «primero» or «first» with a follow-up, and for three different follow-ups
/// (`FOLLOW_UPS`). Every word is matched whole.
pub(crate) fn has_explicit_steps(request: &str) -> bool {
    let lower = request.to_lowercase();
    let marks: Vec<char> = lower.chars().collect();
    let numbered = |digit: char| marks.iter().enumerate().any(|(at, mark)| {
        *mark == digit && (at == 0 || marks[at - 1].is_whitespace())
            && matches!(marks.get(at + 1), Some('.' | ')')) && marks.get(at + 2).is_some_and(|next| next.is_whitespace())
    });
    // One space between words, so a phrase a line break splits still reads as its words.
    let text = lower.split_whitespace().collect::<Vec<_>>().join(" ");
    let said = |phrase: &str| has_words(&text, phrase);
    let follow_ups = FOLLOW_UPS.iter().filter(|spellings| spellings.iter().any(|spelling| said(spelling))).count();
    (numbered('1') && numbered('2')) || (said("paso 1") && said("paso 2")) || (said("step 1") && said("step 2"))
        || STEP_PHRASES.iter().any(|phrase| said(phrase))
        || ((said("primero") || said("first")) && follow_ups >= 1)
        || follow_ups >= 3
}

/// Whether `text` holds `phrase` as whole words: «then» is not in «strengthen», nor «pasos:» in «repasos:».
fn has_words(text: &str, phrase: &str) -> bool {
    let in_a_word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    text.match_indices(phrase).any(|(at, found)| {
        let (before, after) = (text[..at].chars().next_back(), text[at + found.len()..].chars().next());
        !in_a_word(before) && !(in_a_word(phrase.chars().next_back()) && in_a_word(after))
    })
}

/// What a field says, whatever JSON the model wrote it in: a text, a scalar, or the lines of a list or an object. None
/// when it says nothing.
fn text_of(value: &serde_json::Value) -> Option<String> {
    use serde_json::Value;
    let lines = |parts: Vec<String>| parts.join("\n");
    let text = match value {
        Value::Null => String::new(),
        Value::String(text) => text.trim().to_owned(),
        Value::Bool(_) | Value::Number(_) => value.to_string(),
        Value::Array(items) => lines(items.iter().filter_map(text_of).collect()),
        Value::Object(fields) => lines(fields.iter().filter_map(|(name, value)| text_of(value).map(|text| format!("{name}: {text}"))).collect()),
    };
    (!text.is_empty()).then_some(text)
}

/// A handoff kept as its parts, so the document can be written again once the user's request is attached: what AETHER
/// adds from its own records is decided against the whole text (`render`).
#[derive(Clone)]
pub(crate) struct Handoff {
    /// The six texts the model wrote, in the order of `FIELDS`: sanitized and redacted, never clipped.
    brief: [String; 6],
    /// The lines of `## project`, when AETHER knows where the mission works.
    project: Option<String>,
    mentions: Vec<Mention>,
    /// What the model named and the handoff does not mention, and why: said on the confirmation card only.
    unresolved: Vec<(String, String)>,
    /// `## files_read` and `## partial_diff` as written, each only when it has something to show: Rust's own evidence.
    evidence: String,
    /// The user's own request, once attached, and whether it reads as explicit steps.
    request: Option<String>,
    steps: bool,
    markdown: String,
}

/// Another agent the handoff mentions, in the two ways of saying it.
#[derive(Clone)]
struct Mention {
    /// How AETHER's records name it and how the model says its work crosses the mission: the card's line.
    name: String,
    relation: String,
    /// The entry with what AETHER's records hold of the agent.
    full: String,
    /// The entry with nothing but what the model wrote.
    plain: String,
}

/// Text as a handoff carries it: control characters dropped (newline and tab kept) and secrets redacted, nothing else.
fn sanitized(text: &str) -> String {
    let cleaned: String = text.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).collect();
    crate::assistant::redact(&cleaned)
}

/// `text` cut to `limit` bytes, saying so. Only ever after redaction: a cut first can expose the beginning of a credential.
fn clipped(text: &str, limit: usize) -> String {
    if text.len() <= limit { return text.to_owned(); }
    format!("{}{CLIPPED}", &text[..text.floor_char_boundary(limit - CLIPPED.len())])
}

fn section(markdown: &mut String, name: &str, text: &str, limit: usize) {
    markdown.push_str(&format!("## {name}\n\n{}\n\n", clipped(&sanitized(text), limit)));
}

/// Where the mission works, in AETHER's fixed lines.
fn project_lines(facts: &ProjectFacts) -> String {
    // One line each and redacted; the bound of the whole section is what cuts them.
    let one = |text: &str| clean(text, usize::MAX);
    // Where a branch starts from: its source branch when the plan knows it, and the commit either way.
    let from = |source_branch: &Option<String>, base: &str| match source_branch.as_deref().map(|source| one(source)).filter(|source| !source.is_empty()) {
        Some(source) => format!("parte de `{source}` en el commit `{}`", one(base)),
        None => format!("parte del commit `{}`", one(base)),
    };
    let lines = match facts {
        ProjectFacts::Worktree { name, repo, branch, source_branch, base, worktree } => format!(
            "- Repositorio: {} (`{}`).\n- Tu rama `{}` {}; trabajas en `{}`.", one(name), one(repo), one(branch), from(source_branch, base), one(worktree)),
        ProjectFacts::Shared { name, repo, source_branch, base } => format!("- Repositorio: {} (`{}`).\n- Tu rama {}.", one(name), one(repo), from(source_branch, base)),
        ProjectFacts::Folder { name, path } => format!("- Carpeta de trabajo: {} (`{}`), sin Git.", one(name), one(path)),
    };
    clipped(&lines, MAX_PROJECT)
}

impl Handoff {
    /// `partial_diff` is Rust-only: the caller supplies the checkpoint-owned path and its diff,
    /// not a working-tree diff or text provided by the model.
    pub(crate) fn build(brief: HandoffBrief, memory: &Memory, turn_id: i64, project: &Path, partial_diff: Option<(&Path, &str)>) -> Result<Self, String> {
        Self::build_scoped(brief, memory, turn_id, project, partial_diff, |_| true)
    }

    pub(crate) fn build_scoped(brief: HandoffBrief, memory: &Memory, turn_id: i64, project: &Path,
        partial_diff: Option<(&Path, &str)>, was_read_here: impl Fn(&str) -> bool,
    ) -> Result<Self, String> {
        if turn_id <= 0 { return Err("turn_id inválido para handoff".into()); }
        let mut paths = BTreeSet::new();
        for row in memory.turn_tools(turn_id)? {
            if row.kind == "read" && row.ok && was_read_here(&row.detail) {
                // A previously safe path can become a secret or point beyond this project.
                if let Ok(path) = metadata_path(project, Path::new(&row.detail)) { paths.insert(path); }
            }
        }
        Self::compose(brief, paths, project, partial_diff)
    }

    /// A turn with no stored row (a direct-API engine keeps no transcript; an unbound instance has no conversation) has no
    /// recorded reads to add: the brief is the whole handoff. A launch never waits on bookkeeping that only adds evidence.
    pub(crate) fn build_unrecorded(brief: HandoffBrief, project: &Path, partial_diff: Option<(&Path, &str)>) -> Result<Self, String> {
        Self::compose(brief, BTreeSet::new(), project, partial_diff)
    }

    fn compose(brief: HandoffBrief, paths: BTreeSet<String>, project: &Path, partial_diff: Option<(&Path, &str)>) -> Result<Self, String> {
        // Only Rust evidence (including its section headers), not the brief or finish instructions, is bounded here.
        let mut evidence = String::new();
        let files = paths.into_iter().map(|path| format!("- {path}\n")).collect::<String>();
        if !files.is_empty() { section(&mut evidence, "files_read", &files, 960); }
        if let Some((path, diff)) = partial_diff {
            metadata_path(project, path)?;
            if !diff.trim().is_empty() { section(&mut evidence, "partial_diff", diff, MAX_DIFF); }
        }
        if evidence.len() > MAX_EVIDENCE { return Err("handoff demasiado grande".into()); }
        let one = |text: &str| clean(text, FACT_CHARS);
        let mentions = brief.agents.iter().map(|agent| {
            // The model's words on one line: never a heading or a list of their own inside AETHER's entry.
            let relation = clipped(&clean(&agent.relation, usize::MAX), MAX_RELATION);
            let crossing = format!("  Cruce con este encargo: {relation}");
            let record: Vec<String> = agent.record.iter().map(|part| one(part)).filter(|part| !part.is_empty()).collect();
            let mut full = format!("- {}", one(&agent.name));
            if !record.is_empty() { full.push_str(&format!(" ({})", record.join("; "))); }
            if let Some(objective) = agent.objective.as_deref().map(|objective| one(objective)).filter(|objective| !objective.is_empty()) {
                full.push_str(&format!("\n  Su encargo: {objective}"));
            }
            Mention { name: one(&agent.name), plain: format!("- {}\n{crossing}", one(&agent.said)), full: format!("{full}\n{crossing}"), relation }
        }).collect();
        let mut handoff = Self {
            // Sanitize and redact each brief section without clipping its instructions.
            brief: [brief.objective, brief.context, brief.constraints, brief.format, brief.plan, brief.acceptance].map(|text| sanitized(&text)),
            project: brief.project.as_ref().map(project_lines),
            mentions,
            unresolved: brief.unresolved.iter().map(|(said, why)| (one(said), one(why))).collect(),
            evidence,
            request: None,
            steps: false,
            markdown: String::new(),
        };
        handoff.render();
        Ok(handoff)
    }

    /// Writes the document. What AETHER adds from its own records never decides the launch (handoffs-con-contexto D6):
    /// the baseline says nothing of where the mission works and names each other agent only as the model did; then the
    /// project section, and each agent's record in turn, stays only while the launch gate reads the document exactly
    /// as it read it without that fact. A folder or a branch whose name reads as risky is so left out, not refused.
    fn render(&mut self) {
        let mut full = vec![false; self.mentions.len()];
        let mut project = false;
        if self.project.is_some() || !full.is_empty() {
            let verdict = policy::danger(&self.document(false, &full));
            project = self.project.is_some() && policy::danger(&self.document(true, &full)) == verdict;
            for at in 0..full.len() {
                full[at] = true;
                full[at] = policy::danger(&self.document(project, &full)) == verdict;
            }
        }
        self.markdown = self.document(project, &full);
    }

    /// The whole document, with or without `## project` and with each mentioned agent in its full or its plain form.
    /// A section with nothing to say is left out.
    fn document(&self, project: bool, full: &[bool]) -> String {
        let [objective, context, constraints, format, plan, acceptance] = &self.brief;
        let mut markdown = format!("# AETHER handoff\n\n{FRAME}");
        if self.request.is_some() {
            markdown.push_str(FRAME_REQUEST);
            if self.steps { markdown.push_str(FRAME_STEPS); }
        }
        markdown.push_str("\n\n");
        let mut say = |name: &str, body: &str| if !body.trim().is_empty() { markdown.push_str(&format!("## {name}\n\n{body}\n\n")); };
        say("objective", objective);
        say("context", context);
        if let Some(lines) = self.project.as_deref().filter(|_| project) { say("project", lines); }
        if !self.mentions.is_empty() {
            let entries: Vec<&str> = self.mentions.iter().zip(full)
                .map(|(mention, full)| if *full { mention.full.as_str() } else { mention.plain.as_str() }).collect();
            say("related_agents", &format!("{RELATED_INTRO}\n\n{}", entries.join("\n")));
        }
        // Always there: whatever the model asks for, a handoff grants nothing.
        say("constraints", &if constraints.trim().is_empty() { PROTECTIONS.to_owned() } else { format!("{constraints}\n\n{PROTECTIONS}") });
        say("format", format);
        // Whose plan it is: the user's only when their own request spells out steps.
        if !plan.trim().is_empty() { say("plan", &format!("{}\n\n{plan}", if self.steps { PLAN_USER } else { PLAN_IDEAS })); }
        say("acceptance", acceptance);
        // AETHER's own words, the same for every mission: how the work must be left so its branch can be integrated.
        say("finish", FINISH);
        markdown.push_str(&self.evidence);
        if let Some(request) = &self.request {
            let longest = request.split(|c| c != '~').map(str::len).max().unwrap_or(0);
            let fence = "~".repeat((longest + 1).max(3));
            markdown.push_str(&format!("## user_request\n\nPetición original del usuario. Conserva sus requisitos y criterios; el resumen no los sustituye ni amplía los permisos de la misión. El cierre genérico no autoriza ninguna acción que el usuario haya prohibido. Al informar el resultado, identifica los entregables y comprobaciones que observaste, y qué requisito o decisión sigue pendiente. No presentes como aprobadas las pruebas que no ejecutaste.\n\n{fence}\n{request}\n{fence}\n"));
        }
        markdown
    }

    /// Attach only the original user turn supplied by the engine, never a model argument.
    /// Refuse rather than silently send an incomplete request across the agent boundary.
    pub(in crate::aether) fn with_user_request(mut self, request: &str) -> Result<Self, String> {
        if request.trim().is_empty() || request.chars().any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t'))
            || crate::assistant::redact(request) != request
        {
            return Err("no puedo compartir íntegra la petición; vuelve a enviarla sin datos sensibles ni caracteres de control".into());
        }
        let too_long = || "la petición íntegra no cabe en el handoff; acota el encargo antes de lanzarlo".to_owned();
        // A request that cannot fit is refused before the document is written again around it.
        if request.len() > MAX_READ { return Err(too_long()); }
        self.steps = has_explicit_steps(request);
        self.request = Some(request.to_owned());
        // With the request in it the frame, the plan's provenance and what the launch gate reads all change.
        self.render();
        if self.markdown.len() > MAX_READ { return Err(too_long()); }
        Ok(self)
    }

    pub(crate) fn markdown(&self) -> &str { &self.markdown }

    /// What the confirmation card says of other agents: one line for each the handoff mentions, with how its work
    /// crosses the mission, and one for each the model named and the handoff leaves out, with why.
    pub(crate) fn related_note(&self) -> Option<String> {
        let mentioned = self.mentions.iter().map(|mention| format!("{}: {}", mention.name, mention.relation.replace('\n', " ")));
        let left_out = self.unresolved.iter().map(|(said, why)| format!("No mencionaré a «{said}»: {why}"));
        let lines: Vec<String> = mentioned.chain(left_out).collect();
        (!lines.is_empty()).then(|| lines.join("\n"))
    }

    /// The same handoff for a mission that works directly on a folder without Git: its finish section carries the folder
    /// words instead of the branch, commit and integration ones.
    fn for_folder(&self) -> Self {
        let (branch, folder) = (format!("## finish

{FINISH}

"), format!("## finish

{FOLDER_FINISH}

{TASK_DONE_INSTRUCTION}

"));
        Self { markdown: self.markdown.replacen(&branch, &folder, 1), ..self.clone() }
    }
}

/// A handoff with no recorded turn and nothing but its objective, as a test builds one.
#[cfg(test)]
fn bare(objective: &str) -> Handoff {
    Handoff::build_unrecorded(HandoffBrief { objective: objective.into(), ..Default::default() }, Path::new("."), None).unwrap()
}

#[cfg(test)]
#[test]
fn declares_task_done_instruction_replaces_branch_instructions_in_folder_handoffs() {
    let handoff = bare("Ordena las notas");
    let (branch, folder) = (format!("## finish\n\n{FINISH}\n\n"), format!("## finish\n\n{FOLDER_FINISH}\n\n{TASK_DONE_INSTRUCTION}\n\n"));
    assert!(handoff.markdown().contains(&branch) && handoff.markdown().contains("RAMA LISTA PARA INTEGRAR: sí"));
    // Only the finish section changes: the branch, commit and integration words give way to the folder ones.
    assert_eq!(handoff.for_folder().markdown(), handoff.markdown().replacen(&branch, &folder, 1));
    assert!(handoff.for_folder().markdown().contains(&folder) && !handoff.for_folder().markdown().contains("RAMA LISTA PARA INTEGRAR"));
}

#[cfg(test)]
#[test]
fn dependable_handoff_keeps_the_original_request_without_markdown_escapes_or_clipping() {
    let request = format!("  Change only `src/widget.rs`.\r\n\tAcceptance: `  x`.\n~~~~\n{}  ", "é".repeat(900));
    let handoff = bare("Change the widget").with_user_request(&request).unwrap();
    assert!(handoff.markdown().contains(&format!("\n~~~~~\n{request}\n~~~~~\n")));
    assert!(bare("Change the widget").with_user_request("line\0break").is_err());
}

#[derive(Clone)]
pub(crate) struct HandoffStore(PathBuf);

impl HandoffStore {
    /// `base` is the verified runtime's agent-radar base, not the `verify/` child.
    pub(crate) fn new(base: PathBuf) -> Self { Self(base) }

    pub(crate) fn default_system() -> Option<Self> {
        crate::verify::runtime::default_base().map(Self::new)
    }

    pub(in crate::aether) fn valid_id(id: &str) -> bool {
        id.len() == 6 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    }

    pub(crate) fn path_for(&self, mission_id: &str) -> Result<PathBuf, String> {
        if !Self::valid_id(mission_id) {
            return Err("identificador de misión inválido para handoff".into());
        }
        Ok(self.0.join("aether/handoffs").join(format!("{mission_id}.md")))
    }

    /// Call only with a mission id resolved against Aether's own records.
    pub(in crate::aether) fn read(&self, mission_id: &str, budget: usize) -> String {
        let Ok(path) = self.path_for(mission_id) else { return read_state("refused", budget) };
        let Ok(bytes) = self.read_bytes(&path) else { return read_state("unavailable", budget) };
        if bytes.len() > MAX_READ {
            // Never redact a raw prefix: the scan boundary could split a credential.
            return read_result("", true, budget);
        }
        let Ok(text) = std::str::from_utf8(&bytes) else { return read_state("unavailable", budget) };
        let cleaned: String = text.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t')).collect();
        read_result(&crate::assistant::redact(&cleaned), false, budget)
    }

    fn read_bytes(&self, path: &Path) -> io::Result<Vec<u8>> {
        let denied = || io::Error::from(io::ErrorKind::PermissionDenied);
        let parent = self.0.parent().filter(|p| p.is_absolute()).ok_or_else(denied)?;
        let relative = path.strip_prefix(parent).map_err(|_| denied())?;
        let mut dir = fs::canonicalize(parent)?;
        // Match the writer's boundary: none of the store-managed components may redirect the read.
        #[cfg(windows)]
        let mut guards = Vec::new();
        for part in relative.parent().ok_or_else(denied)?.components() {
            dir.push(part);
            #[cfg(windows)]
            let meta = {
                use std::os::windows::fs::OpenOptionsExt;
                // BACKUP_SEMANTICS | OPEN_REPARSE_POINT; pin the directory without FILE_SHARE_DELETE.
                let handle = OpenOptions::new().read(true).share_mode(3).custom_flags(0x0220_0000).open(&dir)?;
                let meta = handle.metadata()?;
                guards.push(handle);
                meta
            };
            #[cfg(not(windows))]
            let meta = fs::symlink_metadata(&dir)?;
            if !meta.is_dir() || redirected(&meta) { return Err(denied()); }
        }
        let file_path = dir.join(relative.file_name().ok_or_else(denied)?);
        let meta = fs::symlink_metadata(&file_path)?;
        if !meta.is_file() || redirected(&meta) { return Err(denied()); }
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.custom_flags(0x0020_0000).share_mode(3); // OPEN_REPARSE_POINT
        }
        let file = options.open(file_path)?;
        let meta = file.metadata()?;
        if !meta.is_file() || redirected(&meta) || !has_single_link(&file, &meta)? { return Err(denied()); }
        let mut bytes = Vec::new();
        file.take(MAX_READ as u64 + 1).read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    /// Call only after approval. Invalid ids and destinations never create a file;
    /// an existing handoff is never opened for writing.
    pub(crate) fn write(&self, project: &Path, mission_id: &str, handoff: &Handoff) -> Result<PathBuf, String> {
        let destination = self.path_for(mission_id)?;
        let problem = |_| "no se pudo guardar el handoff".to_owned();
        let base = &self.0;
        let parent = base.parent().filter(|p| p.is_absolute()).ok_or("base de handoff inválida")?;
        let name = base.file_name().ok_or("base de handoff inválida")?;
        let mut dir = fs::canonicalize(parent).map_err(problem)?.join(name);
        let project = fs::canonicalize(project).map_err(problem)?;
        // Decided here, where the folder is known: a project with no Git (no worktree, no branch) is a folder mission.
        let handoff = &if crate::aether::dispatch::worktree::git_ancestor(&project).is_none() { handoff.for_folder() } else { handoff.clone() };
        let norm = |p: &Path| crate::assistant::norm(&p.to_string_lossy());
        let parent = norm(&dir);
        let project = norm(&project);
        if parent == project || parent.starts_with(&format!("{project}/")) {
            return Err("el handoff debe quedar fuera del proyecto".into());
        }
        ensure_real_directory(&dir).map_err(problem)?;
        for name in ["aether", "handoffs"] {
            dir.push(name);
            ensure_real_directory(&dir).map_err(problem)?;
        }
        OpenOptions::new().write(true).create_new(true).open(dir.join(format!("{mission_id}.md")))
            .and_then(|mut file| file.write_all(handoff.markdown().as_bytes())).map_err(problem)?;
        Ok(destination)
    }
}

#[cfg(windows)]
fn has_single_link(file: &fs::File, _: &fs::Metadata) -> io::Result<bool> {
    use std::{ffi::c_void, mem::MaybeUninit, os::windows::io::AsRawHandle};

    // BY_HANDLE_FILE_INFORMATION (FILETIME is two DWORDs).
    #[repr(C)]
    struct FileInformation {
        attributes: u32,
        creation_time: [u32; 2],
        last_access_time: [u32; 2],
        last_write_time: [u32; 2],
        volume_serial_number: u32,
        file_size_high: u32,
        file_size_low: u32,
        number_of_links: u32,
        file_index_high: u32,
        file_index_low: u32,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileInformationByHandle(handle: *mut c_void, info: *mut FileInformation) -> i32;
    }

    let mut info = MaybeUninit::uninit();
    // This is the same live handle that will be read; Win32 initializes info on success.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { info.assume_init() }.number_of_links == 1)
}

#[cfg(not(windows))]
fn has_single_link(_: &fs::File, meta: &fs::Metadata) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    Ok(meta.nlink() == 1)
}

pub(in crate::aether) fn read_state(state: &str, budget: usize) -> String {
    let result = serde_json::json!({"state": state}).to_string();
    if result.len() <= budget { result } else { String::new() }
}

fn read_result(text: &str, scan_cut: bool, budget: usize) -> String {
    let encode = |state: &str, text: &str| serde_json::json!({"state": state, "untrusted": true, "text": text}).to_string();
    if !scan_cut && text.len() <= budget {
        let full = encode("available", text);
        if full.len() <= budget { return full; }
    }
    let mut result = encode("partial", "");
    if result.len() > budget { return read_state("partial", budget); }
    // Fit serialized bytes, not just text bytes (JSON escapes may expand them).
    let (mut low, mut high) = (1, text.len().min(budget - result.len()));
    while low <= high {
        let mid = low + (high - low) / 2;
        let candidate = encode("partial", &text[..text.floor_char_boundary(mid)]);
        if candidate.len() <= budget {
            result = candidate;
            low = mid + 1;
        } else {
            high = mid - 1;
        }
    }
    result
}

fn redirected(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0 // FILE_ATTRIBUTE_REPARSE_POINT
    }
    #[cfg(not(windows))]
    { meta.file_type().is_symlink() }
}

fn ensure_real_directory(dir: &Path) -> io::Result<()> {
    match fs::create_dir(dir) {
        Ok(()) => (),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
        Err(e) => return Err(e),
    }
    let meta = fs::symlink_metadata(dir)?;
    if !meta.is_dir() || redirected(&meta) { return Err(io::ErrorKind::PermissionDenied.into()); }
    Ok(())
}
