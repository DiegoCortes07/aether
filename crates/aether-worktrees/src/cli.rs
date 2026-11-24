//! The command line: hand-rolled parsing, Spanish text for people, JSON for programs.
//!
//! Exit codes: 0 success, 1 the command ran and the answer is "no" or the repository could not
//! be read, 2 the command line itself is wrong.
use crate::{
    base::{self, Base},
    config::{self, CONFIG_FILE},
    git,
    status::{self, Entry},
    verify::{self, Event, Level, Outcome, PlanSource, Report, StepStatus},
};
use serde_json::{json, Value};
use std::{
    io::{self, Write},
    path::{Path, PathBuf},
};

const USAGE: &str = "\
Uso:
  aether-worktrees status [--repo <dir>] [--base <rama>] [--json]
  aether-worktrees verify [--repo <dir>] [--quick | --full] [--json]
  aether-worktrees --help            (también `help`; cada comando acepta --help)
";

const STATUS_HELP: &str = "\
aether-worktrees status [--repo <dir>] [--base <rama>] [--json]

Lista cada worktree y cada rama local con su estado respecto de la rama base.
Solo lee: no modifica el repositorio, ni siquiera refresca el índice.

Opciones:
  --repo <dir>    Cualquier directorio dentro de un checkout. Por defecto, el directorio actual.
  --base <rama>   Rama base contra la que se compara (debe existir como rama local).
  --json          Un único documento JSON en stdout, con los estados en inglés.
  --help          Esta ayuda.

Estados:
  base        la rama base
  mergeada    0 commits por delante de la base                 (JSON: merged)
  adelantada  commits por delante y la base no se ha movido    (JSON: ahead)
  desfasada   commits por delante y la base ha avanzado        (JSON: diverged)
  Aparte, cada worktree indica si está con cambios sin commitear, si tiene una operación
  en curso (merge, rebase, cherry-pick, revert), si está bloqueado o si su directorio falta.

Orden: la base, luego los worktrees, luego las ramas sin worktree; dentro de cada grupo
por estado y después por nombre.

Rama base, en este orden:
  1. --base
  2. \"base\" en .aether/project.json
  3. la rama por defecto del remoto (origin/HEAD), si existe como rama local
  4. init.defaultBranch de git, si esa rama existe
  5. main
  6. master
  7. la rama del worktree principal
";

const VERIFY_HELP: &str = "\
aether-worktrees verify [--repo <dir>] [--quick | --full] [--json]

Ejecuta los pasos de verificación del checkout, en orden y sin shell, y se detiene en el
primer fallo. Muestra la salida de cada paso mientras corre y termina con una línea de
resumen por paso.

Opciones:
  --repo <dir>    Cualquier directorio dentro de un checkout. Por defecto, el directorio actual.
  --quick         Verificación rápida (comprobar que compila, tipos, lint).
  --full          Verificación completa (la batería de tests). Es la opción por defecto.
  --json          Un único documento JSON en stdout; la salida de los pasos va a stderr.
  --help          Esta ayuda.

Los pasos salen de \"verify.quick\" / \"verify.full\" en .aether/project.json. Si un nivel
no está en la configuración, se detecta por archivos marcadores en la raíz del checkout y
en sus subdirectorios inmediatos (se ignoran los ocultos y node_modules, target, dist,
build, vendor, .venv); cada paso corre en el directorio de su marcador:

  Marcador                      Rápida                        Completa
  Cargo.toml                    cargo check --all-targets     cargo test
  package.json                  <gestor> run typecheck|lint   <gestor> test
  go.mod                        go vet ./...                  go test ./...
  pyproject.toml, pytest.ini    -                             python -m pytest
  *.sln, *.csproj               dotnet build                  dotnet test

  package.json: el gestor sale del lockfile (pnpm-lock.yaml → pnpm, yarn.lock → yarn,
  bun.lockb o bun.lock → bun; si no hay, npm), el de su directorio o, si no tiene, el de
  la raíz del checkout. Solo se usan los scripts que existen:
  \"typecheck\" o, si no, \"lint\" para la rápida; \"test\" para la completa, salvo el
  marcador de posición de npm (\"no test specified\"). Con bun la completa es `bun run test`.

Si no hay nada que ejecutar, el resultado es \"no hay verificación configurada\": no es un
éxito (código 1).

Cada paso tiene un tiempo máximo (\"verify.timeoutSecs\", 1800 s por defecto); al agotarlo
se mata el proceso. El entorno es el heredado más \"verify.env\". En Windows el programa se
busca con PATH y PATHEXT, así npm o pnpm (archivos .cmd) funcionan sin shell.

Caché: en los pasos de cargo, si sccache está en PATH y RUSTC_WRAPPER no está definida, el
paso corre con RUSTC_WRAPPER=sccache y la salida lo indica. \"verify.cache\": false lo evita.
";

const CONFIG_HELP: &str = "\
Archivo de configuración (opcional): .aether/project.json en la raíz del checkout.
Todas las claves son opcionales; un archivo mal formado es un error, nunca se ignora.

  {
    \"base\": \"main\",
    \"integrate\": { \"strategy\": \"merge\" },
    \"verify\": {
      \"quick\": [ { \"run\": \"cargo check --lib --tests\", \"cwd\": \"src-tauri\" } ],
      \"full\":  [ { \"run\": \"cargo test --lib\", \"cwd\": \"src-tauri\" }, { \"run\": [\"npm\", \"test\"] } ],
      \"env\": { \"NOMBRE\": \"valor\" },
      \"timeoutSecs\": 1800,
      \"cache\": true
    }
  }

  base         Rama base del repositorio.
  strategy     \"merge\" (por defecto) o \"rebase\".
  run          El comando: un texto que se separa por espacios (\"entre comillas dobles\" se
               conservan los espacios) o una lista de textos. Sin shell ni expansión.
  cwd          Directorio del paso, relativo al checkout; no puede salir de él.
  env          Variables que se añaden al entorno de cada paso.
  timeoutSecs  Tiempo máximo por paso, en segundos.
  cache        false para no usar aceleradores de caché (sccache).
";

const EXIT_CODES_HELP: &str = "\
Códigos de salida:
  0  correcto (verify: todos los pasos pasaron)
  1  verify: un paso falló, agotó su tiempo o no hay verificación configurada;
     cualquier comando: no se pudo leer el repositorio o su configuración
  2  uso incorrecto de la línea de comandos
";

fn general_help() -> String {
    format!(
        "aether-worktrees: estado de worktrees y ramas, y verificación de proyecto, para cualquier repositorio git\n\n\
         {USAGE}\n{STATUS_HELP}\n{VERIFY_HELP}\n{CONFIG_HELP}\n{EXIT_CODES_HELP}"
    )
}

#[derive(Debug, PartialEq, Eq)]
enum Request {
    Help(String),
    Status { repo: PathBuf, base: Option<String>, json: bool },
    Verify { repo: PathBuf, level: Level, json: bool },
}

/// Runs the command line (`args` without the program name) and returns the exit code.
pub fn run(args: &[String]) -> i32 {
    let request = match parse(args) {
        Ok(request) => request,
        Err(problem) => {
            eprintln!("aether-worktrees: {problem}\n\n{USAGE}\nUsa --help para ver todas las opciones.");
            return 2;
        }
    };
    let outcome = match request {
        Request::Help(text) => {
            print(&text);
            Ok(0)
        }
        Request::Status { repo, base, json } => status_command(&repo, base.as_deref(), json),
        Request::Verify { repo, level, json } => verify_command(&repo, level, json),
    };
    outcome.unwrap_or_else(|problem| {
        eprintln!("aether-worktrees: {problem}");
        1
    })
}

fn parse(args: &[String]) -> Result<Request, String> {
    let (command, rest) = args.split_first().ok_or("falta el comando")?;
    let wants_help = rest.iter().any(|arg| arg == "--help" || arg == "-h");
    match command.as_str() {
        "--help" | "-h" | "help" => match rest.first().map(String::as_str) {
            Some("status") => Ok(Request::Help(STATUS_HELP.to_owned())),
            Some("verify") => Ok(Request::Help(VERIFY_HELP.to_owned())),
            _ => Ok(Request::Help(general_help())),
        },
        "status" if wants_help => Ok(Request::Help(STATUS_HELP.to_owned())),
        "verify" if wants_help => Ok(Request::Help(VERIFY_HELP.to_owned())),
        "status" => {
            let flags = Flags::parse(rest, &["--repo", "--base"], &["--json"])?;
            Ok(Request::Status { repo: flags.repo(), base: flags.value("--base"), json: flags.has("--json") })
        }
        "verify" => {
            let flags = Flags::parse(rest, &["--repo"], &["--json", "--quick", "--full"])?;
            if flags.has("--quick") && flags.has("--full") {
                return Err("--quick y --full no se pueden usar a la vez".to_owned());
            }
            let level = if flags.has("--quick") { Level::Quick } else { Level::Full };
            Ok(Request::Verify { repo: flags.repo(), level, json: flags.has("--json") })
        }
        other => Err(format!("comando desconocido \"{other}\"")),
    }
}

/// The options of one command: each at most once, values as `--name value` or `--name=value`.
struct Flags {
    values: Vec<(String, String)>,
    switches: Vec<String>,
}

impl Flags {
    fn parse(args: &[String], with_value: &[&str], switches: &[&str]) -> Result<Flags, String> {
        let mut flags = Flags { values: Vec::new(), switches: Vec::new() };
        let mut remaining = args.iter();
        while let Some(arg) = remaining.next() {
            let (name, inline) = match arg.split_once('=') {
                Some((name, value)) if name.starts_with("--") => (name, Some(value.to_owned())),
                _ => (arg.as_str(), None),
            };
            if flags.has(name) || flags.value(name).is_some() {
                return Err(format!("la opción {name} está repetida"));
            }
            if with_value.contains(&name) {
                let value = match inline {
                    Some(value) => value,
                    None => remaining.next().filter(|value| !value.starts_with("--")).cloned().ok_or_else(|| format!("la opción {name} necesita un valor"))?,
                };
                if value.is_empty() {
                    return Err(format!("la opción {name} necesita un valor"));
                }
                flags.values.push((name.to_owned(), value));
            } else if switches.contains(&name) && inline.is_none() {
                flags.switches.push(name.to_owned());
            } else if name.starts_with('-') {
                return Err(format!("opción desconocida \"{arg}\" para este comando"));
            } else {
                return Err(format!("argumento inesperado \"{arg}\""));
            }
        }
        Ok(flags)
    }

    fn has(&self, name: &str) -> bool {
        self.switches.iter().any(|switch| switch == name)
    }

    fn value(&self, name: &str) -> Option<String> {
        self.values.iter().find(|(key, _)| key == name).map(|(_, value)| value.clone())
    }

    fn repo(&self) -> PathBuf {
        self.value("--repo").map_or_else(|| PathBuf::from("."), PathBuf::from)
    }
}

/// Writes to stdout, ignoring a closed pipe (`aether-worktrees status | head`).
fn print(text: &str) {
    let _ = io::stdout().write_all(text.as_bytes());
}

fn shown(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn status_command(repo: &Path, base_flag: Option<&str>, as_json: bool) -> Result<i32, String> {
    let checkout = git::toplevel(repo)?;
    let config = config::load(&checkout)?;
    let base = base::resolve(&checkout, base_flag, config.base.as_deref())?;
    let entries = status::collect(&checkout, &base)?;
    if as_json {
        print(&format!("{}\n", status_json(&checkout, &base, &entries)));
    } else {
        print(&status_table(&base, &entries));
    }
    Ok(0)
}

fn status_json(checkout: &Path, base: &Base, entries: &[Entry]) -> Value {
    let entries: Vec<Value> = entries
        .iter()
        .map(|entry| {
            json!({
                "branch": entry.branch,
                "detached": entry.branch.is_none(),
                "head": entry.head,
                "worktree": entry.worktree.as_deref().map(shown),
                "state": entry.state.token(),
                "ahead": entry.ahead,
                "behind": entry.behind,
                "uncommittedChanges": entry.uncommitted,
                "dirty": entry.dirty(),
                "operation": entry.operation.map(|operation| operation.token()),
                "locked": entry.locked.is_some(),
                "lockReason": entry.locked.as_deref().filter(|reason| !reason.is_empty()),
                "prunable": entry.prunable,
                "committedAt": entry.committed_at,
            })
        })
        .collect();
    json!({
        "repo": shown(checkout),
        "base": { "branch": base.branch, "source": base.source.token() },
        "entries": entries,
    })
}

fn status_table(base: &Base, entries: &[Entry]) -> String {
    let mut rows = vec![["RAMA", "ESTADO", "ADELANTADA", "DETRÁS", "CAMBIOS SIN COMMITEAR", "NOTAS", "WORKTREE"].map(str::to_owned)];
    for entry in entries {
        let branch = match (&entry.branch, &entry.head) {
            (Some(branch), _) => branch.clone(),
            (None, Some(head)) => format!("(detached {})", head.get(..7).unwrap_or(head)),
            (None, None) => "(detached)".to_owned(),
        };
        let uncommitted = match entry.uncommitted {
            Some(0) => "no".to_owned(),
            Some(count) => format!("sí ({count})"),
            None => "-".to_owned(),
        };
        let mut notes = Vec::new();
        notes.extend(entry.operation.map(|operation| format!("{} en curso", operation.token())));
        notes.extend(entry.locked.as_ref().map(|_| "bloqueado".to_owned()));
        notes.extend(entry.prunable.then(|| "directorio ausente".to_owned()));
        rows.push([
            branch,
            entry.state.label().to_owned(),
            entry.ahead.to_string(),
            entry.behind.to_string(),
            uncommitted,
            if notes.is_empty() { "-".to_owned() } else { notes.join(", ") },
            entry.worktree.as_deref().map_or_else(|| "-".to_owned(), shown),
        ]);
    }

    // Counts are right-aligned; the last column is never padded.
    let width = |column: usize| rows.iter().map(|row| row[column].chars().count()).max().unwrap_or(0);
    let widths: Vec<usize> = (0..7).map(width).collect();
    let mut table = format!("Base: {} ({})\n", base.branch, base.source.label());
    for row in &rows {
        let cells: Vec<String> = row
            .iter()
            .enumerate()
            .map(|(column, cell)| {
                let padding = " ".repeat(widths[column] - cell.chars().count());
                match column {
                    2 | 3 => format!("{padding}{cell}"),
                    6 => cell.clone(),
                    _ => format!("{cell}{padding}"),
                }
            })
            .collect();
        table.push_str(&cells.join("  "));
        table.push('\n');
    }
    table
}

fn verify_command(repo: &Path, level: Level, as_json: bool) -> Result<i32, String> {
    let checkout = git::toplevel(repo)?;
    let config = config::load(&checkout)?;
    let plan = verify::plan(&checkout, &config, level);
    let level_name = if level == Level::Quick { "rápida" } else { "completa" };

    if !as_json && plan.source != PlanSource::None {
        let origin = if plan.source == PlanSource::Config { format!("pasos de {CONFIG_FILE}") } else { "pasos detectados por el tipo de proyecto".to_owned() };
        print(&format!("Verificación {level_name} de {} ({origin})\n", shown(&checkout)));
    }
    // With --json stdout carries only the final document, so live output moves to stderr.
    let mut observer = |event: Event| match event {
        Event::StepStarted { index, total, step, accelerator } => {
            let mut text = format!("[{}/{total}] {} (en {})\n", index + 1, step.command_line(), step.cwd_label());
            if let Some(accelerator) = accelerator {
                text.push_str(&format!("      caché: {accelerator}\n"));
            }
            if as_json {
                eprint!("{text}");
            } else {
                print(&text);
            }
        }
        Event::Output { line, from_stderr } => {
            if as_json || from_stderr {
                eprintln!("{line}");
            } else {
                print(&format!("{line}\n"));
            }
        }
        Event::StepFinished { .. } => {}
    };
    let report = verify::run(&checkout, &plan, &mut observer);
    let outcome = report.outcome();

    if as_json {
        print(&format!("{}\n", verify_json(&checkout, &report)));
    } else if outcome == Outcome::NotConfigured {
        let key = if level == Level::Quick { "verify.quick" } else { "verify.full" };
        print(&format!(
            "No hay verificación configurada (nivel: {level_name}) en {}.\n\
             No se detectó ningún tipo de proyecto con pasos para este nivel y {CONFIG_FILE} no define \"{key}\".\n\
             Define los pasos en {CONFIG_FILE}; `aether-worktrees --help` muestra el formato.\n",
            shown(&checkout)
        ));
    } else {
        print(&verify_summary(&report, plan.timeout.as_secs()));
    }
    Ok(if outcome == Outcome::Passed { 0 } else { 1 })
}

fn verify_summary(report: &Report, timeout_secs: u64) -> String {
    let mut lines = Vec::new();
    for result in &report.steps {
        let status = match (result.status, result.exit_code) {
            (StepStatus::Passed, _) => "OK".to_owned(),
            (StepStatus::TimedOut, _) => format!("TIEMPO AGOTADO ({timeout_secs} s)"),
            (StepStatus::Failed, Some(code)) => format!("FALLÓ (código {code})"),
            (StepStatus::Failed, None) => "FALLÓ (sin código de salida)".to_owned(),
        };
        let seconds = result.duration.as_secs_f64();
        lines.push((status, format!("{} (en {}, {seconds:.1} s)", result.step.command_line(), result.step.cwd_label())));
    }
    for step in &report.not_run {
        lines.push(("NO EJECUTADO".to_owned(), format!("{} (en {})", step.command_line(), step.cwd_label())));
    }
    let width = lines.iter().map(|(status, _)| status.chars().count()).max().unwrap_or(0);
    let mut summary = "\nResumen:\n".to_owned();
    for (status, detail) in lines {
        let padding = " ".repeat(width - status.chars().count());
        summary.push_str(&format!("  {status}{padding}  {detail}\n"));
    }
    summary
}

fn verify_json(checkout: &Path, report: &Report) -> Value {
    let steps: Vec<Value> = report
        .steps
        .iter()
        .map(|result| {
            json!({
                "command": result.step.argv,
                "cwd": result.step.cwd_label(),
                "status": result.status.token(),
                "exitCode": result.exit_code,
                "durationMs": u64::try_from(result.duration.as_millis()).unwrap_or(u64::MAX),
                "accelerator": result.accelerator,
                "outputTail": result.output_tail,
            })
        })
        .collect();
    let not_run: Vec<Value> = report.not_run.iter().map(|step| json!({ "command": step.argv, "cwd": step.cwd_label() })).collect();
    json!({
        "repo": shown(checkout),
        "level": report.level.token(),
        "source": report.source.token(),
        "result": report.outcome().token(),
        "steps": steps,
        "notRun": not_run,
    })
}
