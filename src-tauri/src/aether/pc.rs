//! This PC for the model: how much of it is in use, by whom, and closing one program when the user asked for it.
//!
//! Reading needs no project and no permission. It names programs, never their command lines, folders or environment, which
//! can hold a key. Closing is for a program of the user and nothing else: not Aether, not an agent, not the system.
use super::{refusal::Because, Aether, AetherEvent, Op, ToolOutcome};
use crate::{assistant::clean, terminal::protocol::SessionInfo};
use aether_worktrees::resources::{self, Look, Process, Use, Used};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

mod close;
#[cfg(test)]
pub(super) mod tests;

pub(super) const TOOL: &str = "pc_status";
/// Short cold fallback window when no recent prior snapshot exists (~120 ms instead of blocking 1,000 ms).
const COLD_MEASURED: Duration = Duration::from_millis(120);
/// Rolling snapshot age bounds for zero-sleep delta measurement (`resources::between`).
const WARM_MIN_AGE: Duration = Duration::from_millis(120);
const WARM_MAX_AGE: Duration = Duration::from_secs(10);
/// Sub-second cache for back-to-back calls (e.g. Turn-1 prefetch followed by a tool call) so repeated reads take 0 ms.
const FRESH_USE_TTL: Duration = Duration::from_millis(900);
/// Programs listed by processor, and as many by memory.
const SHOWN: usize = 10;
/// Between the start of a program and the moment that the terminals say theirs began.
const SAME_START_MS: u64 = 5_000;
/// How the programs of Aether are called. The second is the one that keeps the terminals, cut as Linux cuts a name.
const OURS: [&str; 3] = ["aether", "agent-radar", "agent_radar"];
const HOST: &str = "agent-radar-hos";
/// Agents, also the ones opened outside Aether.
const AGENTS: [&str; 8] = ["claude", "codex", "opencode", "agy", "antigravity", "gemini", "gentle-shell", "pi"];
/// Programs of the user's own session that it cannot do without. Those of the system belong to other users.
const SYSTEM: &[&str] = &[
    "explorer", "sihost", "svchost", "taskhostw", "ctfmon", "dwm", "csrss", "wininit", "winlogon", "services", "lsass", "smss", "logonui",
    "fontdrvhost", "runtimebroker", "startmenuexperiencehost", "shellexperiencehost", "searchhost", "textinputhost", "lockapp",
    "applicationframehost", "conhost", "openconsole", "dllhost", "consent", "securityhealthsystray", "system", "registry",
    "systemd", "init", "dbus-daemon", "dbus-broker", "xorg", "xwayland", "gnome-shell", "plasmashell", "kwin_wayland", "kwin_x11",
    "gnome-session-b", "pipewire", "wireplumber", "pulseaudio", "sshd", "login", "gdm-session-wor", "sddm-helper",
];

/// The PC itself. Tests put one of their own, so that nothing real is ever closed.
pub(super) trait Pc: Send + Sync {
    /// Every process there is now.
    fn all(&self) -> Vec<Process>;
    fn measure(&self) -> Use;
    /// The process Aether runs in.
    fn own(&self) -> u32;
    /// Why the system does not leave it to this user.
    fn barred(&self, process: &Process) -> Option<String>;
    /// Ends exactly that process, and comes back when it is gone.
    fn close(&self, process: &Process) -> Result<(), String>;
}

struct This;

struct RollingSnapshot {
    last_look: Option<(Instant, Look)>,
    last_use: Option<(Instant, Use)>,
}

static ROLLING_PC: OnceLock<Mutex<RollingSnapshot>> = OnceLock::new();

/// Drop cached PC snapshot after closing/stopping a process so the next `pc_status` reflects live changes immediately.
pub(in crate::aether) fn invalidate_cache() {
    if let Some(cache) = ROLLING_PC.get() {
        let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
        guard.last_use = None;
    }
}

fn rolling_measure() -> Use {
    let cache = ROLLING_PC.get_or_init(|| Mutex::new(RollingSnapshot { last_look: None, last_use: None }));
    let now_instant = Instant::now();
    // 1. Return immediately (<1 ms) when a fresh measurement was just taken (e.g. Turn-1 prefetch).
    let prev_look = {
        let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, ref used)) = guard.last_use {
            if now_instant.saturating_duration_since(at) <= FRESH_USE_TTL {
                return used.clone();
            }
        }
        match guard.last_look.take() {
            Some((at, look)) if {
                let age = now_instant.saturating_duration_since(at);
                age >= WARM_MIN_AGE && age <= WARM_MAX_AGE
            } => Some(look),
            Some((at, look)) if now_instant.saturating_duration_since(at) < WARM_MIN_AGE => {
                // Keep very young look; wait only the tiny remainder below rather than discarding it.
                guard.last_look = Some((at, look));
                None
            }
            _ => None,
        }
    };
    // 2. Warm rolling path (0 ms sleep): compare current counters against the recent prior Look.
    let (used, fresh_look) = if let Some(before) = prev_look {
        let after = resources::look();
        let used = resources::between(&before, &after);
        (used, after)
    } else {
        // 3. Cold fallback: short bounded delta (~180 ms) instead of blocking a full 1,000 ms.
        let before = resources::look();
        std::thread::sleep(COLD_MEASURED);
        let after = resources::look();
        let used = resources::between(&before, &after);
        (used, after)
    };
    let finished = Instant::now();
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    guard.last_look = Some((finished, fresh_look));
    guard.last_use = Some((finished, used.clone()));
    used
}

impl Pc for This {
    fn all(&self) -> Vec<Process> { resources::processes() }
    fn measure(&self) -> Use { rolling_measure() }
    fn own(&self) -> u32 { std::process::id() }
    fn barred(&self, process: &Process) -> Option<String> { close::barred(process) }
    fn close(&self, process: &Process) -> Result<(), String> { close::close(process) }
}

#[cfg(test)]
thread_local! { static FAKE: std::cell::RefCell<Option<Arc<dyn Pc>>> = const { std::cell::RefCell::new(None) }; }

/// Runs `work` on this thread over another PC.
#[cfg(test)]
pub(super) fn on<T>(pc: Arc<dyn Pc>, work: impl FnOnce() -> T) -> T {
    FAKE.set(Some(pc));
    let done = work();
    FAKE.set(None);
    done
}

fn this() -> Arc<dyn Pc> {
    #[cfg(test)]
    if let Some(fake) = FAKE.with_borrow(Clone::clone) { return fake; }
    Arc::new(This)
}

/// Who a process works for, as far as Aether can tell.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Who {
    Aether,
    /// Inside a terminal of Aether, or an agent opened elsewhere. What it is called, when that is known.
    Agent(String),
    /// A job that a chat started: what it is and its id. Its title is a command, so it stays out.
    Job(&'static str, String),
    User,
}

/// A name without its `.exe`, as it is compared.
fn stem(name: &str) -> String {
    let name = name.trim().to_lowercase();
    name.strip_suffix(".exe").map(str::to_owned).unwrap_or(name)
}

fn ours(name: &str) -> bool { OURS.iter().any(|start| stem(name).starts_with(start)) }

/// All the processes of one moment, by who opened whom.
struct Family<'a> {
    by_pid: HashMap<u32, &'a Process>,
    own: u32,
    terminals: Vec<SessionInfo>,
    jobs: Vec<(u32, &'static str, String)>,
}

impl<'a> Family<'a> {
    fn new(all: impl Iterator<Item = &'a Process>, own: u32, terminals: Vec<SessionInfo>, jobs: Vec<(u32, &'static str, String)>) -> Self {
        Self { by_pid: all.map(|process| (process.pid, process)).collect(), own, terminals, jobs }
    }

    /// Who opened it. The number of one that ended may belong to another by now, which then is younger than its «child».
    fn parent(&self, process: &Process) -> Option<&'a Process> {
        self.by_pid.get(&process.parent).copied().filter(|parent| parent.pid != process.pid && parent.born <= process.born)
    }

    /// The process and everyone above it, nearest first.
    fn line(&self, process: &'a Process) -> Vec<&'a Process> {
        let mut line = vec![process];
        while let Some(parent) = self.parent(line[line.len() - 1]).filter(|_| line.len() < 64) { line.push(parent); }
        line
    }

    fn who(&self, process: &'a Process) -> Who {
        let line = self.line(process);
        for (at, one) in line.iter().enumerate() {
            if let Some((_, what, id)) = self.jobs.iter().find(|(pid, ..)| *pid == one.pid) { return Who::Job(what, id.clone()); }
            if at > 0 && stem(&one.name).starts_with(HOST) { return Who::Agent(self.terminal(line[at - 1])); }
            if one.pid == self.own || ours(&one.name) { return Who::Aether; }
        }
        line.iter().find(|one| AGENTS.contains(&stem(&one.name).as_str())).map_or(Who::User, |agent| Who::Agent(stem(&agent.name)))
    }

    /// The terminal whose program is this one. They share no number, only the moment they started: two of the same moment
    /// stay without a name.
    fn terminal(&self, program: &Process) -> String {
        let mut same = self.terminals.iter().filter(|terminal| terminal.alive
            && program.started_ms.is_some_and(|at| at.abs_diff(terminal.started_ms) <= SAME_START_MS));
        let (Some(one), None) = (same.next(), same.next()) else { return String::new() };
        let title = if one.title.trim().is_empty() { &one.program } else { &one.title };
        format!("«{}» ({})", clean(title, 40), one.id)
    }

    /// Why this process is not to be closed, whoever asks.
    fn protects(&self, process: &'a Process) -> Option<String> {
        let name = clean(&process.name, 60);
        match self.who(process) {
            Who::Aether => return Some(Because::Safety.says(&format!("«{name}» es parte de Aether y no lo cierro. Para detener un trabajo del chat usa su identificador pN (background_status)."))),
            Who::Agent(_) => return Some(Because::Safety.says(&format!("«{name}» es de un agente o de su terminal. Un agente se cierra con stop_agent, que lo pregunta antes; el que se abrió fuera de Aether, desde su ventana."))),
            Who::Job(_, id) => return Some(Because::Arguments.says(&format!("«{name}» es del trabajo {id} de un chat: deténlo con stop_process y su id."))),
            Who::User => {}
        }
        if SYSTEM.contains(&stem(&process.name).as_str()) {
            return Some(Because::Safety.says(&format!("el sistema necesita «{name}» y no lo cierro.")));
        }
        let holds = self.by_pid.values().filter(|one| one.pid == self.own || ours(&one.name)).any(|one| self.line(one).iter().any(|above| above.pid == process.pid));
        holds.then(|| Because::Safety.says(&format!("Aether está abierto dentro de «{name}»: cerrarlo lo cerraría también.")))
    }
}

/// Several processes of the same program that work for the same one.
struct Group<'a> { name: &'a str, who: Who, cpu: f64, memory: u64, moved: u64, members: Vec<&'a Process> }

impl Group<'_> {
    /// The one to name: who opened the others or, when there are several of those, the three with most memory.
    fn pids(&self) -> String {
        if let [one] = self.members[..] { return format!("PID {}", one.pid); }
        let mut tops: Vec<_> = self.members.iter().filter(|one| !self.members.iter().any(|other| other.pid == one.parent && other.pid != one.pid)).collect();
        if let [top] = tops[..] { return format!("PID {} (abrió a los demás)", top.pid); }
        tops.sort_by_key(|one| std::cmp::Reverse(one.memory));
        let more = if tops.len() > 3 { "…" } else { "" };
        format!("PID {}{more}", tops.iter().take(3).map(|one| one.pid.to_string()).collect::<Vec<_>>().join(", "))
    }

    fn row(&self) -> String {
        let mut row = format!("- {}", clean(self.name, 60));
        if self.members.len() > 1 { row.push_str(&format!(" ×{}", self.members.len())); }
        row.push_str(&format!(" · CPU {} % · {}", tenths(self.cpu), size(self.memory)));
        if self.moved >= 1 << 20 { row.push_str(&format!(" · lee y escribe {}/s", size(self.moved))); }
        row.push_str(&format!(" · {}", self.pids()));
        match &self.who {
            Who::Aether => row.push_str(" · Aether"),
            Who::Agent(name) if name.is_empty() => row.push_str(" · terminal de un agente"),
            Who::Agent(name) => row.push_str(&format!(" · agente {name}")),
            Who::Job(what, id) => row.push_str(&format!(" · {what} {id} de un chat")),
            Who::User => {}
        }
        row
    }
}

fn groups<'a>(used: &'a [Used], family: &Family<'a>) -> Vec<Group<'a>> {
    let mut found: HashMap<(String, Who), Group<'a>> = HashMap::new();
    for one in used {
        let who = family.who(&one.process);
        let group = found.entry((stem(&one.process.name), who.clone())).or_insert_with(|| Group {
            name: &one.process.name, who, cpu: 0.0, memory: 0, moved: 0, members: Vec::new(),
        });
        group.cpu += one.cpu.unwrap_or(0.0);
        group.memory += one.process.memory;
        group.moved += one.moved.unwrap_or(0);
        group.members.push(&one.process);
    }
    found.into_values().collect()
}

fn tenths(number: f64) -> String { format!("{number:.1}").replace('.', ",") }

fn size(bytes: u64) -> String {
    let mb = bytes as f64 / f64::from(1 << 20);
    if mb >= 1024.0 { format!("{} GB", tenths(mb / 1024.0)) } else { format!("{mb:.0} MB") }
}

/// What the model reads: a few hundred words, whatever runs.
fn report(now: &Use, family: &Family<'_>) -> String {
    let unknown = || "no se pudo medir".to_owned();
    let mut lines = vec![format!("Este PC, medido durante un segundo. Procesador: {} ({} núcleos lógicos).", now.host.cpu.map_or_else(unknown, |cpu| format!("{cpu} % en uso")), now.cores)];
    lines.push(match (now.host.memory_free_mb, now.host.memory_mb) {
        (Some(free), Some(all)) => format!("Memoria: {} de {} en uso, {} libres.", size(all.saturating_sub(free) << 20), size(all << 20), size(free << 20)),
        _ => format!("Memoria: {}.", unknown()),
    });
    for disk in now.disks.iter().take(8) {
        let mut line = format!("Disco {}: {} libres de {}", clean(disk.name.trim_end_matches(':'), 40), size(disk.free_mb << 20), size(disk.size_mb << 20));
        match (disk.busy, disk.read, disk.written) {
            (Some(busy), Some(read), Some(written)) => line.push_str(&format!(", ocupado el {busy} % del tiempo (lee {}/s, escribe {}/s).", size(read), size(written))),
            _ => line.push_str("; el sistema no dice cuánto trabaja."),
        }
        lines.push(line);
    }
    let mut all = groups(&now.processes, family);
    if all.is_empty() {
        lines.push("No pude leer los procesos de este PC.".into());
        return lines.join("\n");
    }
    let kinds: [(&str, fn(&Who) -> bool); 3] = [
        ("Aether", |who| *who == Who::Aether),
        ("Los agentes, con lo que ellos ejecutan", |who| matches!(who, Who::Agent(_))),
        ("Los trabajos de los chats", |who| matches!(who, Who::Job(..))),
    ];
    for (whose, is) in kinds {
        let of = all.iter().filter(|group| is(&group.who));
        let (cpu, memory, count) = of.fold((0.0, 0, 0), |sum, group| (sum.0 + group.cpu, sum.1 + group.memory, sum.2 + group.members.len()));
        if count > 0 { lines.push(format!("{whose}: CPU {} % y {} en {count} {}.", tenths(cpu), size(memory), if count == 1 { "proceso" } else { "procesos" })); }
    }
    lines.push(format!("Más procesador, de {} procesos (el % es del procesador entero):", now.processes.len()));
    all.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then(b.memory.cmp(&a.memory)));
    let busy: Vec<String> = all.iter().filter(|group| group.cpu >= 0.05).take(SHOWN).map(Group::row).collect();
    if busy.is_empty() { lines.push("- ninguno destaca ahora".into()); }
    lines.extend(busy);
    lines.push("Más memoria:".into());
    all.sort_by(|a, b| b.memory.cmp(&a.memory));
    lines.extend(all.iter().take(SHOWN).map(Group::row));
    lines.join("\n")
}

/// One process of the user to close, bound to the moment it started: a later one with its number is another.
#[derive(Clone)]
pub(super) struct Target { pid: u32, name: String, born: u64 }

impl Target {
    pub(super) fn find(chat: &Aether, pid: u32, name: &str) -> Result<Self, String> {
        let pc = this();
        let all = pc.all();
        let gone = || Because::State.says(&format!("no hay ningún proceso con el PID {pid}: ya terminó. Mira otra vez con pc_status."));
        let process = all.iter().find(|one| one.pid == pid).ok_or_else(gone)?;
        if stem(name) != stem(&process.name) {
            return Err(Because::State.says(&format!("el PID {pid} es ahora de «{}», no de «{}». Mira otra vez con pc_status.", clean(&process.name, 60), clean(name, 60))));
        }
        if let Some(why) = chat.family(all.iter(), pc.own()).protects(process) { return Err(why); }
        if let Some(why) = pc.barred(process) { return Err(Because::Access.says(&why)); }
        Ok(Self { pid, name: clean(&process.name, 60), born: process.born })
    }

    /// Whether it is still that process, and still one that may be closed.
    pub(super) fn recheck(&self, chat: &Aether) -> Result<(), String> {
        let now = Self::find(chat, self.pid, &self.name)?;
        if now.born != self.born { return Err(Because::State.says(&format!("«{}» ya terminó y su número es de otro proceso. Mira otra vez con pc_status.", self.name))); }
        Ok(())
    }

    /// The words of the order have to ask for it, or the ones they just typed answer «sí» to the question that named it.
    pub(super) fn asked(&self, chat: &Aether, order: &str) -> Result<(), String> {
        if asks_to_close(&super::questionnaire::chosen(order), &self.name) { return Ok(()); }
        // In a turn that the news of an order opened, a yes of that order answered something else.
        let yes = !chat.waits.goes_on() && chat.order_text().lines().any(|line| matches!(super::protocol::parse_answer(line), super::protocol::Answer::Yes));
        if yes && chat.history().iter().rev().find(|turn| turn.role == "aether").is_some_and(|turn| offers_to_close(&turn.text, &self.name, self.pid)) { return Ok(()); }
        Err(Because::Permission.says(&format!("el usuario no ha pedido cerrar nada. Pregúntaselo así: «¿Cierro {} (PID {})? Lo que no haya guardado se pierde». Con su sí, llama otra vez.", self.name, self.pid)))
    }

    pub(super) fn said(&self) -> String { format!("{} (PID {})", self.name, self.pid) }

    pub(super) fn close(&self, chat: &Aether) -> Result<String, String> {
        self.recheck(chat)?;
        this().close(&Process { pid: self.pid, name: self.name.clone(), born: self.born, ..Process::default() })?;
        invalidate_cache();
        Ok(format!("Cerré {}. Era solo ese proceso.", self.said()))
    }
}

fn words(text: &str) -> Vec<String> {
    super::investigation_intent::fold(text).split(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '_'))).filter(|word| !word.is_empty()).map(str::to_owned).collect()
}

/// «Ciérralo» and «cierra» are the same verb.
fn verb(word: &str) -> &str {
    ["melo", "mela", "melos", "melas", "los", "las", "lo", "la", "me"].iter().find_map(|end| word.strip_suffix(end)).filter(|rest| rest.len() > 2).unwrap_or(word)
}

/// Whether these words order to close `name`, or something that could be it. Words, not meaning: what they do not say
/// clearly is asked, and a question about what could be closed orders nothing.
fn asks_to_close(text: &str, name: &str) -> bool {
    const CLOSE: &[&str] = &["cierra", "cierras", "cierren", "cierre", "cierres", "cerrar", "mata", "matas", "maten", "mates", "matar",
        "deten", "detienes", "detenga", "detengas", "detener", "kill", "close"];
    // They are also said of a task, or are a preposition: only next to a process or to its name.
    const MAYBE: &[&str] = &["termina", "termines", "terminar", "finaliza", "finalizar", "apaga", "apagar", "quita", "quitar", "para", "parar", "stop", "end", "terminate"];
    // An infinitive orders nothing by itself: «¿qué puedo cerrar?», «lo que se puede cerrar». Alone it does: «Cerrar Notas».
    const ORDERS: &[&str] = &["puedes", "podrias", "quiero", "quisiera", "necesito", "tienes", "hay", "ayudame", "favor", "debes", "vuelve"];
    const ASKS: &[&str] = &["puedo", "podria", "puede", "pueden", "conviene", "deberia", "saber", "dime", "cual", "cuales"];
    const PROCESS: &[&str] = &["proceso", "procesos", "pid", "process", "processes"];
    const ELSE: &[&str] = &["agente", "agentes", "terminal", "terminales", "sesion", "sesiones", "encargo", "encargos", "tarea", "tareas", "mision", "misiones",
        "rama", "ramas", "pr", "pull", "issue", "chat", "archivo", "archivos", "modal", "tarjeta", "agent", "session", "issues"];
    let name = stem(name);
    let has_port = words(text).windows(2).any(|pair| pair[0] == "puerto" && pair[1].parse::<u16>().is_ok_and(|n| n > 0));
    text.split_inclusive(['.', ';', '\n', '?', '!', ',']).any(|clause| {
        let (words, question) = (words(clause), clause.ends_with('?'));
        words.iter().enumerate().any(|(at, word)| {
            let word = verb(word);
            // «Libéralo» refers to the port in the previous clause, not to arbitrary resources.
            let port = has_port && !question && !text.contains(['¿', '?', '«', '»', '"', '`'])
                && (matches!(word, "libera" | "tumba" | "saca") && (words[at].ends_with("lo") || words[at + 1..].iter().any(|w| w == "puerto"))
                    || matches!(word, "apaga" | "para") && words[at + 1..].windows(3).any(|part| part[0] == "lo" && part[1] == "que" && matches!(part[2].as_str(), "usa" | "ocupa" | "tiene")));
            let sure = CLOSE.contains(&word) || port;
            if !(sure || MAYBE.contains(&word)) { return false; }
            let before = &words[at.saturating_sub(4)..at];
            let said = |of: &[&str]| before.iter().any(|word| of.contains(&word.as_str()));
            if before.iter().rev().take(2).any(|word| matches!(word.as_str(), "no" | "sin" | "nunca" | "ni" | "tampoco" | "not" | "never" | "don")) { return false; }
            // «Se cierra solo» tells what happens.
            if before.last().is_some_and(|word| matches!(word.as_str(), "se" | "me")) && !word.ends_with(['s', 'r']) { return false; }
            if word.ends_with('r') && (at > 0 || question) && (!said(ORDERS) || said(ASKS)) { return false; }
            let after = &words[at + 1..words.len().min(at + 9)];
            after.iter().any(|word| PROCESS.contains(&word.as_str()) || word.len() > 2 && name.starts_with(word.as_str()))
                || sure && !after.iter().any(|word| ELSE.contains(&word.as_str()))
        })
    })
}

/// Whether the last message of Aether asked about closing that very process.
fn offers_to_close(said: &str, name: &str, pid: u32) -> bool {
    let (words, name) = (words(said), stem(name));
    let has = |wanted: &str| words.iter().any(|word| word == wanted);
    said.contains('?') && ["cierro", "cierre", "cerrar", "cerrarlo", "mato", "detengo", "termino"].iter().any(|verb| has(verb))
        && (has(&pid.to_string()) || super::investigation_intent::fold(said).contains(&name))
}

impl Aether {
    fn family<'a>(&self, all: impl Iterator<Item = &'a Process>, own: u32) -> Family<'a> {
        let terminals = self.assistant.terminals().and_then(|host| host.list().ok()).unwrap_or_default();
        Family::new(all, own, terminals, self.processes.pids())
    }

    /// Of the whole PC: it runs in any turn and asks for no folder.
    pub(super) fn pc_status_tool(&self) -> ToolOutcome {
        self.state("investigando");
        let pc = this();
        let now = pc.measure();
        let text = report(&now, &self.family(now.processes.iter().map(|used| &used.process), pc.own()));
        self.emit(AetherEvent::Tool { tool: TOOL.into(), ok: true, summary: "estado de este PC".into() });
        ToolOutcome::Result(text)
    }

    /// In the interactive chat the order is the permission, so there is no card: what could not be closed is a failure.
    pub(super) fn close_program(&self, plan: super::processes::Stop) -> ToolOutcome {
        let op = Op::StopProcess(Box::new(plan.clone()));
        if !self.requested_action() {
            return self.refuse(op.kind(), &Because::Permission.says("nadie ha pedido ahora cerrar nada. Pregúntaselo al usuario."));
        }
        let result = self.run_audited(&op, false, |_| plan.execute(self));
        if result.is_ok() { invalidate_cache(); }
        let text = match &result { Ok(text) | Err(text) => super::refusal::bare(text) };
        self.emit(AetherEvent::Tool { tool: op.kind().into(), ok: result.is_ok(), summary: clean(text, 160) });
        ToolOutcome::Result(match result { Ok(text) => text, Err(why) => format!("failed: {}", super::refusal::bare(&why)) })
    }
}

#[cfg(test)]
mod rolling_cache_tests {
    use super::*;

    #[test]
    fn rolling_measure_avoids_one_second_sleep_and_serves_cached_repeat_immediately() {
        let start = Instant::now();
        let first = rolling_measure();
        let first_elapsed = start.elapsed();
        assert!(first.cores >= 1);
        assert!(
            first_elapsed < Duration::from_millis(850),
            "cold pc_status must stay well below the old 1,000 ms sleep (took {first_elapsed:?})"
        );

        let repeat_start = Instant::now();
        let second = rolling_measure();
        let repeat_elapsed = repeat_start.elapsed();
        assert_eq!(second.cores, first.cores);
        assert!(
            repeat_elapsed < Duration::from_millis(50),
            "cached repeat pc_status should return near-instantly (took {repeat_elapsed:?})"
        );
    }
}
