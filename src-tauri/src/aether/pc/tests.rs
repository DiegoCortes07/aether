use super::*;
use aether_worktrees::resources::{Disk, Host};
use std::sync::Mutex;

/// A PC that exists only here: nothing of the real one is read or closed.
pub(in crate::aether) struct Fake { pub rows: Mutex<Vec<Process>>, pub closed: Mutex<Vec<u32>>, pub foreign: Vec<u32>, pub fails: bool }

impl Pc for Fake {
    fn all(&self) -> Vec<Process> { self.rows.lock().unwrap().clone() }
    fn measure(&self) -> Use {
        let processes = self.all().into_iter().map(|process| Used { cpu: Some(f64::from(process.pid % 7)), moved: Some(u64::from(process.pid) << 20), process }).collect();
        Use {
            host: Host { cpu: Some(61), memory_free_mb: Some(4096), memory_mb: Some(16384), ..Host::default() }, cores: 12, processes,
            disks: vec![
                Disk { name: "C:".into(), free_mb: 71_000, size_mb: 486_000, busy: Some(93), read: Some(3 << 20), written: Some(120 << 20) },
                Disk { name: "D:".into(), free_mb: 500, size_mb: 1000, ..Disk::default() },
            ],
        }
    }
    fn own(&self) -> u32 { 100 }
    fn barred(&self, process: &Process) -> Option<String> { self.foreign.contains(&process.pid).then(|| format!("«{}» es de otro usuario", process.name)) }
    fn close(&self, process: &Process) -> Result<(), String> {
        if self.fails { return Err("el sistema no me deja cerrarlo".into()); }
        self.closed.lock().unwrap().push(process.pid);
        self.rows.lock().unwrap().retain(|row| row.pid != process.pid);
        Ok(())
    }
}

fn row(pid: u32, parent: u32, name: &str) -> Process {
    Process { pid, parent, name: name.into(), born: u64::from(pid), started_ms: Some(u64::from(pid) * 1_000), memory: u64::from(pid) << 20, ..Process::default() }
}

/// explorer (10) opens a terminal (20) with Aether (100) inside, which has a build (110 → 111) and the host of the terminals
/// (150) with an agent (160) and what that agent runs (161). Notes (30) and a game (40, two of them) are the user's.
pub(in crate::aether) fn fake() -> Fake {
    let rows = vec![
        row(10, 4, "explorer.exe"), row(20, 10, "WindowsTerminal.exe"), row(30, 10, "Notas.exe"), row(40, 10, "juego.exe"), row(41, 40, "juego.exe"),
        row(100, 20, "aether-tui.exe"), row(110, 100, "cargo.exe"), row(111, 110, "rustc.exe"),
        row(150, 100, "agent-radar-host-1a2b.exe"), row(160, 150, "claude.exe"), row(161, 160, "node.exe"), row(170, 10, "codex.exe"),
    ];
    Fake { rows: Mutex::new(rows), closed: Mutex::default(), foreign: vec![], fails: false }
}

fn terminal(id: &str, started_ms: u64) -> SessionInfo {
    SessionInfo { id: id.into(), program: "claude".into(), title: "Arreglar la portada".into(), cwd: "C:/secreto".into(), linked_session_id: None,
        started_ms, alive: true, exit_code: None, idle_ms: None, agents: vec![] }
}

fn family<'a>(rows: &'a [Process], terminals: Vec<SessionInfo>) -> Family<'a> { Family::new(rows.iter(), 100, terminals, vec![(110, "compilación", "p3".into())]) }

#[test]
fn each_process_is_of_who_opened_it() {
    let rows = fake().all();
    let of = |family: &Family<'_>, pid: u32| family.who(rows.iter().find(|row| row.pid == pid).unwrap());
    let known = family(&rows, vec![terminal("t-9", 161_000)]);
    assert_eq!(of(&known, 100), Who::Aether);
    assert_eq!(of(&known, 150), Who::Aether, "the host of the terminals is part of it");
    assert_eq!(of(&known, 111), Who::Job("compilación", "p3".into()));
    assert_eq!(of(&known, 161), Who::Agent("«Arreglar la portada» (t-9)".into()));
    assert_eq!(of(&known, 170), Who::Agent("codex".into()), "opened outside Aether");
    assert_eq!(of(&known, 30), Who::User);
    let two = family(&rows, vec![terminal("t-9", 161_000), terminal("t-8", 159_000)]);
    assert_eq!(of(&two, 161), Who::Agent(String::new()), "two of the same moment: no name is made up");
    let mut later = rows.clone();
    later.iter_mut().find(|row| row.pid == 110).unwrap().born = 9_999;
    assert_eq!(family(&later, vec![]).who(later.iter().find(|row| row.pid == 111).unwrap()), Who::User, "its parent ended and the number is of a younger one");
}

#[test]
fn the_report_is_short_says_whose_each_thing_is_and_holds_no_folder() {
    let mut many = fake().rows.into_inner().unwrap();
    many.extend((200..900).map(|pid| row(pid, 10, &format!("programa{}.exe", pid / 4))));
    let pc = Fake { rows: Mutex::new(many), ..fake() };
    let now = pc.measure();
    let told = report(&now, &Family::new(now.processes.iter().map(|used| &used.process), 100, vec![terminal("t-9", 160_000)], vec![(110, "compilación", "p3".into())]));
    for part in ["Procesador: 61 % en uso (12 núcleos lógicos).", "Memoria: 12,0 GB de 16,0 GB en uso, 4,0 GB libres.",
        "Disco C: 69,3 GB libres de 474,6 GB, ocupado el 93 % del tiempo (lee 3 MB/s, escribe 120 MB/s).", "Disco D: 500 MB libres de 1000 MB; el sistema no dice cuánto trabaja.",
        "Aether: CPU ", "Los agentes, con lo que ellos ejecutan: ", "Los trabajos de los chats: ", "Más memoria:"] {
        assert!(told.contains(part), "{part}\n{told}");
    }
    assert_eq!(told.lines().filter(|line| line.starts_with("- ")).count(), 2 * SHOWN, "{told}");
    assert!(told.split_whitespace().count() < 600 && told.len() < 4_000, "{told}");
    assert!(!told.contains("secreto") && !told.contains("C:/") && !told.contains('\\'), "{told}");
    assert!(told.contains("programa224.exe ×4 · CPU "), "{told}");
}

#[test]
fn several_of_one_program_are_one_row_with_who_opened_them() {
    let pc = fake();
    let now = pc.measure();
    let told = report(&now, &family(&pc.all(), vec![terminal("t-9", 160_000)]));
    assert!(told.contains("- juego.exe ×2 · CPU 11,0 % · 81 MB · lee y escribe 81 MB/s · PID 40 (abrió a los demás)"), "{told}");
    assert!(told.contains("- rustc.exe · ") && told.contains(" · PID 111 · compilación p3 de un chat"), "{told}");
    assert!(told.contains(" · PID 160 · agente «Arreglar la portada» (t-9)"), "{told}");
}

#[test]
fn aether_its_agents_its_jobs_and_what_the_system_needs_are_never_closed() {
    let rows = fake().all();
    let family = family(&rows, vec![]);
    let why = |pid: u32| family.protects(rows.iter().find(|row| row.pid == pid).unwrap());
    for (pid, kind, way_on) in [(100, "[safety] ", "pN"), (150, "[safety] ", "Aether"), (160, "[safety] ", "stop_agent"), (161, "[safety] ", "stop_agent"),
        (170, "[safety] ", "su ventana"), (110, "[arguments] ", "p3"), (111, "[arguments] ", "p3"), (10, "[safety] ", "sistema"), (20, "[safety] ", "Aether está abierto dentro")] {
        let why = why(pid).unwrap_or_else(|| panic!("{pid} is protected"));
        assert!(why.starts_with(kind) && why.contains(way_on), "{pid}: {why}");
    }
    assert_eq!((why(30), why(40), why(41)), (None, None, None));
}

#[test]
fn only_words_that_order_it_let_a_program_be_closed() {
    for text in ["cierra Notas", "Ciérralo ya", "mata el proceso 30", "¿puedes cerrar el bloc de notas?", "quiero que cierres eso", "detén ese programa",
        "termina el proceso 30", "apaga notas", "mira qué consume tanto y mátalo", "kill 30", "¿me cierras Notas?", "no toques Word; cierra Notas",
        "tienes que matar ese proceso", "vuelve a cerrarlo", "para el proceso notas.exe", "¿Qué gasta tanto?\nCerrar Notas"] {
        assert!(asks_to_close(text, "Notas.exe"), "{text}");
    }
    for text in ["¿qué está gastando memoria?", "va lento mi pc", "no cierres Notas", "no lo cierres todavía", "¿qué puedo cerrar?", "dime qué programas puedo cerrar",
        "dime qué cerrar", "Notas se cierra sola", "termina la tarea", "cierra el issue 30", "cierra al agente", "para el programa nuevo usa Rust",
        "termina la app y haz un commit", "míralo sin cerrar nada", "¿cuáles debería cerrar?", "¿Cerrar Notas ayuda?", ""] {
        assert!(!asks_to_close(text, "Notas.exe"), "{text}");
    }
    assert!(offers_to_close("Gasta mucho. ¿Cierro Notas.exe (PID 30)? Lo que no haya guardado se pierde.", "Notas.exe", 30));
    assert!(!offers_to_close("¿Cierro Word (PID 31)?", "Notas.exe", 30) && !offers_to_close("¿Te lo explico? Notas gasta mucho.", "Notas.exe", 30));
}

/// The real thing, on a program that this test opens.
#[cfg(any(windows, target_os = "linux"))]
#[test]
fn closing_ends_that_process_and_never_one_that_came_later_with_its_number() {
    use std::process::{Command, Stdio};
    let (program, args) = if cfg!(windows) { ("ping", ["-n", "60", "127.0.0.1"].as_slice()) } else { ("sleep", ["60"].as_slice()) };
    let mut child = Command::new(program).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    let found = resources::process(child.id()).expect("it runs");
    assert_eq!(stem(&found.name), program);
    assert_eq!(close::barred(&found), None, "it is of this user");
    let another = close::close(&Process { born: found.born + 1, ..found.clone() });
    assert!(another.is_err() && child.try_wait().unwrap().is_none(), "{another:?}");
    assert_eq!(close::close(&found), Ok(()));
    assert!(!child.wait().unwrap().success());
    assert!(close::close(&found).is_err(), "it has already ended");
}
