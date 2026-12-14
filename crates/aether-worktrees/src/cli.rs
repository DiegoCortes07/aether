//! The command line: hand-rolled parsing, Spanish text for people, JSON for programs.
//!
//! Exit codes: 0 success, 1 the command ran and the answer is "no" or the repository could not
//! be read, 2 the command line itself is wrong.
use crate::{
    base::{self, Base},
    config::{self, Step, Strategy, CONFIG_FILE},
    git,
    integrate::{self, Action, Cleanup, EntryResult, Outcome, PlanEntry, Progress, VerifyChoice},
    status::{self, Entry},
    verify::{self, Event, Level, PlanSource, Report, StepStatus},
};
use serde_json::{json, Value};
use std::{
    io::{self, Write},
    path::{Path, PathBuf},
};


const USAGE: &str = "\
Uso:
  aether-worktrees status [--repo <dir>] [--base <rama>] [--json]
  aether-worktrees verify [--repo <dir>] [--quick | --full] [--list] [--json]
  aether-worktrees coordinate status | profile <nombre> [jobs cpu ram_mb disk_mb]
  aether-worktrees coordinate run [--light] [--replace <grupo>] -- <programa> [argumentos...]
  aether-worktrees build [--repo <dir>] [--list] [--json]
  aether-worktrees integrate [--repo <dir>] [--base <rama>] [--strategy merge|rebase]
                             [--verify quick|full|none] [--only <rama>]... [--all-branches]
                             [--keep] [--discard-ignored] [--dry-run | --apply] [--json]
  aether-worktrees --help            (también `help`; cada comando acepta --help)
";

const INTEGRATE_HELP: &str = "\
aether-worktrees integrate [--repo <dir>] [--base <rama>] [--strategy merge|rebase]
                           [--verify quick|full|none] [--only <rama>]... [--all-branches]
                           [--keep] [--discard-ignored] [--dry-run | --apply] [--json]

Integra en la rama base las ramas que tienen commits pendientes y limpia las que ya están
mergeadas, en orden seguro. Sin --apply es una simulación (--dry-run la pide de forma
explícita): muestra el plan y no cambia nada. --apply es la única confirmación; no hay
preguntas.

Opciones:
  --repo <dir>       Cualquier directorio dentro de un checkout. Por defecto, el actual.
  --base <rama>      Rama base (mismo orden de detección que en status).
  --strategy <s>     merge (por defecto) o rebase. Sin la opción, \"integrate.strategy\" del
                     checkout de la rama base.
  --verify <nivel>   full (por defecto), quick o none. none solo si se pide.
  --only <rama>      Solo esa rama; se puede repetir. Debe existir como rama local.
  --all-branches     Incluye las ramas locales que no tienen worktree.
  --keep             Integra, pero no elimina worktrees ni ramas.
  --discard-ignored  Permite eliminar un worktree que tiene archivos ignorados por git fuera
                     de los directorios regenerables. El plan lista lo que se descarta. Un
                     repositorio anidado fuera de ellos sigue impidiendo la eliminación.
  --dry-run          Simulación: es lo que se hace por defecto. No se combina con --apply.
  --apply            Ejecuta el plan.
  --json             Un único documento JSON en stdout.
  --help             Esta ayuda.

Qué se hace con cada rama:
  limpiar    Ya está mergeada (0 commits por delante): se elimina su worktree y su rama.
  integrar   Tiene commits que la base no tiene, su worktree está limpio y no hay nada en curso.
  omitir     No se toca: la rama base; la rama del worktree principal; un worktree con HEAD
             separado, con cambios sin commitear (también los ocultos por skip-worktree o
             assume-unchanged), con una operación en curso, bloqueado o sin directorio; una
             rama mergeada cuyo worktree tiene archivos ignorados que se perderían; el
             worktree desde el que se ejecuta la herramienta (para limpiarlo).
  Por defecto solo cuentan las ramas con worktree; las demás quedan fuera sin --all-branches.

Orden: primero las limpiezas, luego las ramas solo adelantadas, luego las desfasadas; en
cada grupo por fecha del último commit (la más antigua primero) y después por nombre.

Con --apply, por cada rama a integrar:
  1. Se vuelven a leer sus datos (la base se mueve con cada integración).
  2. Se actualiza con la base en su propio worktree: `git merge <base>` o `git rebase <base>`.
     Una rama sin worktree usa uno temporal, que se elimina al terminar.
  3. Si hay conflictos NO se resuelven: se listan los archivos, se aborta, la rama queda
     como estaba y la ejecución se detiene.
  4. Verificación en el worktree de la rama. Si falla, la ejecución se detiene: la base no
     cambia y la rama conserva la actualización del paso 2.
  5. Integración en el worktree de la base: merge con commit de merge (estrategia merge) o
     avance rápido (estrategia rebase). Antes se comprueba que la rama no añade un archivo
     que ya existe, sin seguimiento o ignorado, en el worktree de la base; si lo hace, la
     ejecución se detiene y la base no cambia.
  6. Limpieza, salvo con --keep: `git worktree remove` y `git branch -d`. Si no se puede o
     no se debe hacer es un aviso; la integración se mantiene.

Archivos ignorados: `git worktree remove` borra sin avisar lo que git ignora (.gitignore,
.git/info/exclude). Antes de eliminar un worktree se lista. Lo que está dentro de un
directorio regenerable (target, node_modules, dist, build, .venv, venv, __pycache__, .next,
.turbo, .cache, .pytest_cache, .mypy_cache, .gradle, más \"integrate.regenerable\" del
checkout de la rama base) no impide nada, tampoco un repositorio git que esté ahí dentro
(fixtures de tests, dependencias git): es salida de compilación. Cualquier otro archivo
ignorado hace que el worktree NO se elimine: el plan lo dice y nombra las rutas, y solo
--discard-ignored permite eliminarlo. Un repositorio git anidado fuera de un directorio
regenerable (o un directorio regenerable que es él mismo un repositorio) lo impide siempre.

Qué configuración manda: la del checkout de la rama base. De su .aether/project.json salen
la estrategia, los directorios regenerables y los pasos de verificación (o su detección),
nunca del archivo de la rama que se integra. Los pasos se ejecutan en el worktree de la rama.

--apply se niega a empezar si la rama base no está en ningún worktree, o si ese worktree
tiene una operación en curso o cambios sin commitear en archivos versionados (también los
ocultos por skip-worktree o assume-unchanged). Si no hay verificación configurada ni
detectada y no se pidió --verify none, no integra nada (las limpiezas sí se hacen).

Garantías: nunca hace push ni contacta con un remoto; nunca usa --force, `branch -D`,
`reset --hard`, `clean` ni `stash`; nunca elimina una rama que git no considera mergeada;
nunca integra ni elimina un worktree con cambios sin commitear, y los busca sin depender de
la configuración de git del usuario; nunca elimina un worktree con archivos ignorados fuera
de los directorios regenerables salvo con --discard-ignored, y nunca uno con un repositorio
anidado fuera de ellos. Lo que hay dentro de un directorio regenerable, repositorios
incluidos, sí se borra con el worktree. Los hooks de git se ejecutan con normalidad.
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
  Los cambios se cuentan sin depender de la configuración de git: cada archivo sin
  seguimiento, uno a uno, y también los archivos versionados que git no mira por estar
  marcados skip-worktree o assume-unchanged (nota \"cambios ocultos\").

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
aether-worktrees verify [--repo <dir>] [--quick | --full] [--list] [--json]

Ejecuta los pasos de verificación del checkout, en orden y sin shell, y se detiene en el
primer fallo. Muestra la salida de cada paso mientras corre y termina con una línea de
resumen por paso.

Opciones:
  --repo <dir>    Cualquier directorio dentro de un checkout. Por defecto, el directorio actual.
  --quick         Verificación rápida (comprobar que compila, tipos, lint).
  --full          Verificación completa (la batería de tests). Es la opción por defecto.
  --list          Muestra los pasos y de dónde salen (configuración o detección) sin ejecutar
                  nada. Código 0, o 1 si no hay verificación configurada.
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

Semáforo: las ejecuciones de verificación comparten un semáforo entre procesos (1 ranura por
defecto, configurable con AETHER_BUILD_SLOTS y AETHER_BUILD_SEMAPHORE_DIR) para no saturar
la máquina. Si todas las ranuras están ocupadas, avisa en stderr mientras espera.
";

const BUILD_HELP: &str = "\
aether-worktrees build [--repo <dir>] [--list] [--json]

Ejecuta los pasos de compilación del checkout, en orden y sin shell, y se detiene en el
primer fallo. Muestra la salida de cada paso mientras corre y termina con una línea de
resumen por paso.

Opciones:
  --repo <dir>    Cualquier directorio dentro de un checkout. Por defecto, el directorio actual.
  --list          Muestra los pasos y de dónde salen (configuración o detección) sin ejecutar
                  nada. Código 0, o 1 si no hay pasos de compilación configurados.
  --json          Un único documento JSON en stdout; la salida de los pasos va a stderr.
  --help          Esta ayuda.

Los pasos salen de \"build.steps\" en .aether/project.json. Si \"build.steps\" no está en la
configuración, se detecta por archivos marcadores en la raíz del checkout y en sus
subdirectorios inmediatos (mismos criterios que en verify):

  Marcador                      Compilación
  Cargo.toml                    cargo build
  package.json                  <gestor> run build (solo si existe scripts.build)
  go.mod                        go build ./...
  pyproject.toml, pytest.ini    -
  *.sln, *.csproj               dotnet build

Si no hay nada que ejecutar (o \"build.steps\" es []), el resultado es \"no hay pasos de
compilación configurados\": no es un éxito (código 1).

Comparte con verify el tiempo máximo (\"build.timeoutSecs\", 1800 s por defecto), el entorno
adicional (\"build.env\"), la caché de compilación (\"build.cache\", sccache por defecto) y
el semáforo de compilación entre procesos.
";

const CONFIG_HELP: &str = "\
Archivo de configuración (opcional): .aether/project.json en la raíz del checkout.
Todas las claves son opcionales; un archivo mal formado es un error, nunca se ignora.

  {
    \"base\": \"main\",
    \"integrate\": { \"strategy\": \"merge\", \"regenerable\": [\"out\", \".tmp\"] },
    \"verify\": {
      \"quick\": [ { \"run\": \"cargo check --lib --tests\", \"cwd\": \"src-tauri\" } ],
      \"full\":  [ { \"run\": \"cargo test --lib\", \"cwd\": \"src-tauri\" }, { \"run\": [\"npm\", \"test\"] } ],
      \"env\": { \"NOMBRE\": \"valor\" },
      \"timeoutSecs\": 1800,
      \"cache\": true
    },
    \"build\": {
      \"steps\": [ { \"run\": \"cargo build\", \"cwd\": \"src-tauri\" } ],
      \"env\": { \"NOMBRE\": \"valor\" },
      \"timeoutSecs\": 1800,
      \"cache\": true
    }
  }

  base         Rama base del repositorio.
  strategy     \"merge\" (por defecto) o \"rebase\".
  regenerable  Directorios (nombres o rutas relativas) cuyo contenido ignorado se puede
               regenerar, además de los habituales: no impiden eliminar un worktree.
               Solo cuenta la lista del checkout de la rama base.
  run          El comando: un texto que se separa por espacios (\"entre comillas dobles\" se
               conservan los espacios) o una lista de textos. Sin shell ni expansión.
  cwd          Directorio del paso, relativo al checkout; no puede salir de él.
  env          Variables que se añaden al entorno de cada paso.
  timeoutSecs  Tiempo máximo por paso, en segundos.
  cache        false para no usar aceleradores de caché (sccache).
";

const EXIT_CODES_HELP: &str = "\
Códigos de salida:
  0  correcto (verify/build: todos los pasos pasaron o --list encontró pasos; integrate:
     simulación mostrada, o --apply completó todo lo que no estaba omitido)
  1  verify/build: un paso falló, agotó su tiempo o no hay pasos configurados;
     integrate --apply: se detuvo (conflicto, verificación fallida, fallo de git) o se negó;
     cualquier comando: no se pudo leer el repositorio o su configuración
  2  uso incorrecto de la línea de comandos
";

fn general_help() -> String {
    format!(
        "aether-worktrees: estado, verificación, compilación e integración de worktrees y ramas, para cualquier repositorio git\n\n\
         {USAGE}\n{STATUS_HELP}\n{VERIFY_HELP}\n{BUILD_HELP}\n{INTEGRATE_HELP}\n{CONFIG_HELP}\n{EXIT_CODES_HELP}"
    )
}

#[derive(Debug, PartialEq, Eq)]
enum Request {
    Help(String),
    Status { repo: PathBuf, base: Option<String>, json: bool },
    Verify { repo: PathBuf, level: Level, list: bool, json: bool },
    Integrate { repo: PathBuf, request: integrate::Request, apply: bool, json: bool },
}

/// Runs the command line (`args` without the program name) and returns the exit code.
pub fn run(args: &[String]) -> i32 {
    if args == ["help", "coordinate"] {
        return crate::semaphore::coordinator::command(&[]).unwrap_or(2);
    }
    if args.first().is_some_and(|arg| arg == "coordinate") {
        return crate::semaphore::coordinator::command(&args[1..]).unwrap_or_else(|error| {
            eprintln!("aether-worktrees: {error}");
            if error.kind() == std::io::ErrorKind::Interrupted { 75 } else { 2 }
        });
    }
    let request = match parse(args) {
        Ok(request) => request,
        Err(problem) => return usage_error(&problem),
    };
    let outcome = match request {
        Request::Help(text) => {
            print(&text);
            Ok(0)
        }
        Request::Status { repo, base, json } => status_command(&repo, base.as_deref(), json),
        Request::Verify { repo, level, list: true, json } => verify_list_command(&repo, level, json),
        Request::Verify { repo, level, list: false, json } => verify_command(&repo, level, json),
        Request::Integrate { repo, request, apply, json } => integrate_command(&repo, &request, apply, json),
    };
    outcome.unwrap_or_else(|problem| {
        eprintln!("aether-worktrees: {problem}");
        1
    })
}

fn usage_error(problem: &str) -> i32 {
    eprintln!("aether-worktrees: {problem}\n\n{USAGE}\nUsa --help para ver todas las opciones.");
    2
}

fn parse(args: &[String]) -> Result<Request, String> {
    let (command, rest) = args.split_first().ok_or("falta el comando")?;
    let help_for = |command: &str| match command {
        "status" => Some(STATUS_HELP),
        "verify" => Some(VERIFY_HELP),
        "build" => Some(BUILD_HELP),
        "integrate" => Some(INTEGRATE_HELP),
        _ => None,
    };
    if matches!(command.as_str(), "--help" | "-h" | "help") {
        let text = rest.first().and_then(|command| help_for(command)).map_or_else(general_help, str::to_owned);
        return Ok(Request::Help(text));
    }
    let help = help_for(command).ok_or_else(|| format!("comando desconocido \"{command}\""))?;
    if rest.iter().any(|arg| arg == "--help" || arg == "-h") {
        return Ok(Request::Help(help.to_owned()));
    }
    match command.as_str() {
        "status" => {
            let flags = Flags::parse(rest, &["--repo", "--base"], &["--json"], &[])?;
            Ok(Request::Status { repo: flags.repo(), base: flags.value("--base"), json: flags.has("--json") })
        }
        "verify" => {
            let flags = Flags::parse(rest, &["--repo"], &["--json", "--quick", "--full", "--list"], &[])?;
            if flags.has("--quick") && flags.has("--full") {
                return Err("--quick y --full no se pueden usar a la vez".to_owned());
            }
            let level = if flags.has("--quick") { Level::Quick } else { Level::Full };
            Ok(Request::Verify { repo: flags.repo(), level, list: flags.has("--list"), json: flags.has("--json") })
        }
        "build" => {
            let flags = Flags::parse(rest, &["--repo"], &["--json", "--list"], &[])?;
            Ok(Request::Verify { repo: flags.repo(), level: Level::Build, list: flags.has("--list"), json: flags.has("--json") })
        }
        _ => {
            let flags = Flags::parse(rest, &["--repo", "--base", "--strategy", "--verify", "--only"], &["--all-branches", "--keep", "--discard-ignored", "--dry-run", "--apply", "--json"], &["--only"])?;
            let strategy = match flags.value("--strategy").as_deref() {
                None => None,
                Some("merge") => Some(Strategy::Merge),
                Some("rebase") => Some(Strategy::Rebase),
                Some(other) => return Err(format!("--strategy debe ser merge o rebase, no \"{other}\"")),
            };
            let verify = match flags.value("--verify").as_deref() {
                None | Some("full") => VerifyChoice::Full,
                Some("quick") => VerifyChoice::Quick,
                Some("none") => VerifyChoice::None,
                Some(other) => return Err(format!("--verify debe ser quick, full o none, no \"{other}\"")),
            };
            let request = integrate::Request {
                base: flags.value("--base"),
                strategy,
                verify,
                only: flags.all("--only"),
                all_branches: flags.has("--all-branches"),
                keep: flags.has("--keep"),
                discard_ignored: flags.has("--discard-ignored"),
            };
            if flags.has("--dry-run") && flags.has("--apply") {
                return Err("--dry-run y --apply no se pueden usar a la vez".to_owned());
            }
            Ok(Request::Integrate { repo: flags.repo(), request, apply: flags.has("--apply"), json: flags.has("--json") })
        }
    }
}

/// The options of one command, values as `--name value` or `--name=value`. Each option may
/// appear once, except the ones a command declares repeatable.
struct Flags {
    values: Vec<(String, String)>,
    switches: Vec<String>,
}

impl Flags {
    fn parse(args: &[String], with_value: &[&str], switches: &[&str], repeatable: &[&str]) -> Result<Flags, String> {
        let mut flags = Flags { values: Vec::new(), switches: Vec::new() };
        let mut remaining = args.iter();
        while let Some(arg) = remaining.next() {
            let (name, inline) = match arg.split_once('=') {
                Some((name, value)) if name.starts_with("--") => (name, Some(value.to_owned())),
                _ => (arg.as_str(), None),
            };
            if !repeatable.contains(&name) && (flags.has(name) || flags.value(name).is_some()) {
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

    /// Every value given for a repeatable option, in order, without duplicates.
    fn all(&self, name: &str) -> Vec<String> {
        let mut values: Vec<String> = Vec::new();
        for (_, value) in self.values.iter().filter(|(key, _)| key == name) {
            if !values.contains(value) {
                values.push(value.clone());
            }
        }
        values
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
                "hiddenChanges": entry.hidden,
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
        notes.extend((!entry.hidden.is_empty()).then(|| "cambios ocultos (skip-worktree/assume-unchanged)".to_owned()));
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

    if !as_json && plan.source != PlanSource::None {
        print(&format!("{}\n", run_header(&checkout, level, plan.source)));
    }
    // With --json stdout carries only the final document, so live output moves to stderr.
    let report = verify::run(&checkout, &plan, &mut |event| print_verify_event(&event, as_json));
    let outcome = report.outcome();

    if as_json {
        print(&format!("{}\n", verify_json(&checkout, &report)));
    } else if outcome == verify::Outcome::NotConfigured {
        print(&not_configured_message(&checkout, level));
    } else {
        print(&verify_summary(&report, plan.timeout.as_secs()));
    }
    Ok(if outcome == verify::Outcome::Passed { 0 } else { 1 })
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
    let mut failed_tests = Vec::new();
    for result in &report.steps {
        for name in &result.failed_tests {
            if !failed_tests.contains(name) {
                failed_tests.push(name.clone());
            }
        }
    }
    if !failed_tests.is_empty() {
        summary.push_str(&format!("  Tests fallidos: {}\n", failed_tests.join(", ")));
    }
    summary
}

/// A verification report as JSON; `verify --json` adds the checkout it ran in.
fn verify_report_json(report: &Report) -> Value {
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
                "failedTests": result.failed_tests,
            })
        })
        .collect();
    json!({
        "level": report.level.token(),
        "source": report.source.token(),
        "result": report.outcome().token(),
        "steps": steps,
        "notRun": steps_json(&report.not_run),
    })
}

fn verify_json(checkout: &Path, report: &Report) -> Value {
    let mut document = verify_report_json(report);
    document["repo"] = json!(shown(checkout));
    document
}

fn level_name(level: Level) -> &'static str {
    match level {
        Level::Quick => "rápida",
        Level::Full => "completa",
        Level::Build => "compilación",
    }
}

fn run_header(checkout: &Path, level: Level, source: PlanSource) -> String {
    match level {
        Level::Build => format!("Compilación de {} ({})", shown(checkout), steps_origin(source)),
        Level::Quick | Level::Full => format!("Verificación {} de {} ({})", level_name(level), shown(checkout), steps_origin(source)),
    }
}

fn steps_origin(source: PlanSource) -> String {
    match source {
        PlanSource::Config => format!("pasos de {CONFIG_FILE}"),
        PlanSource::Detected => "pasos detectados por el tipo de proyecto".to_owned(),
        PlanSource::None => "sin pasos".to_owned(),
    }
}

fn not_configured_message(checkout: &Path, level: Level) -> String {
    if level == Level::Build {
        return format!(
            "No hay pasos de compilación configurados en {}.\n\
             No se detectó ningún tipo de proyecto con pasos de compilación y {CONFIG_FILE} no define \"build.steps\".\n\
             Define los pasos en {CONFIG_FILE}; `aether-worktrees --help` muestra el formato.\n",
            shown(checkout)
        );
    }
    let key = if level == Level::Quick { "verify.quick" } else { "verify.full" };
    format!(
        "No hay verificación configurada (nivel: {}) en {}.\n\
         No se detectó ningún tipo de proyecto con pasos para este nivel y {CONFIG_FILE} no define \"{key}\".\n\
         Define los pasos en {CONFIG_FILE}; `aether-worktrees --help` muestra el formato.\n",
        level_name(level),
        shown(checkout)
    )
}

fn steps_json(steps: &[Step]) -> Vec<Value> {
    steps.iter().map(|step| json!({ "command": step.argv, "cwd": step.cwd_label() })).collect()
}

/// `verify --list`: what would run, and where it comes from, without running anything.
fn verify_list_command(repo: &Path, level: Level, as_json: bool) -> Result<i32, String> {
    let checkout = git::toplevel(repo)?;
    let config = config::load(&checkout)?;
    let plan = verify::plan(&checkout, &config, level);
    if as_json {
        let document = json!({
            "repo": shown(&checkout),
            "level": plan.level.token(),
            "source": plan.source.token(),
            "listed": true,
            "steps": steps_json(&plan.steps),
        });
        print(&format!("{document}\n"));
    } else if plan.source == PlanSource::None {
        print(&not_configured_message(&checkout, level));
    } else {
        let mut text = format!("{}:\n", run_header(&checkout, level, plan.source));
        for (index, step) in plan.steps.iter().enumerate() {
            text.push_str(&format!("  {}. {} (en {})\n", index + 1, step.command_line(), step.cwd_label()));
        }
        text.push_str("No se ha ejecutado nada.\n");
        print(&text);
    }
    Ok(if plan.source == PlanSource::None { 1 } else { 0 })
}

/// Prints a verification event the way `verify` does. With `to_stderr` everything goes to
/// stderr, which keeps stdout for a JSON document.
fn print_verify_event(event: &Event, to_stderr: bool) {
    match event {
        Event::Waiting { holder_pid, holder_label, .. } => {
            let detail = match (holder_pid, holder_label.filter(|label| !label.is_empty())) {
                (Some(pid), Some(label)) => format!("ranura ocupada por PID {pid}, {label}"),
                (Some(pid), None) => format!("ranura ocupada por PID {pid}"),
                (None, _) => "ranura ocupada".to_owned(),
            };
            eprintln!("Esperando turno de compilación ({detail})...");
        }
        Event::Acquired { slot, waited } => {
            eprintln!("Turno de compilación obtenido (ranura {slot}, espera {:.1}s).", waited.as_secs_f64());
        }
        Event::StepStarted { index, total, step, accelerator } => {
            let mut text = format!("[{}/{total}] {} (en {})\n", index + 1, step.command_line(), step.cwd_label());
            if let Some(accelerator) = accelerator {
                text.push_str(&format!("      caché: {accelerator}\n"));
            }
            if to_stderr {
                eprint!("{text}");
            } else {
                print(&text);
            }
        }
        Event::Output { line, from_stderr } => {
            if to_stderr || *from_stderr {
                eprintln!("{line}");
            } else {
                print(&format!("{line}\n"));
            }
        }
        Event::StepFinished { .. } => {}
    }
}

fn integrate_command(repo: &Path, request: &integrate::Request, apply: bool, as_json: bool) -> Result<i32, String> {
    // A name that is not a branch is a mistake in the command line, not a state of the repository.
    let checkout = git::toplevel(repo)?;
    for branch in &request.only {
        if !git::branch_exists(&checkout, branch)? {
            return Ok(usage_error(&format!("--only {branch}: no existe esa rama local")));
        }
    }
    let plan = integrate::plan(&checkout, request)?;
    if !apply {
        if as_json {
            print(&format!("{}\n", integrate_json(&plan, None)));
        } else {
            print(&plan_text(&plan));
        }
        return Ok(0);
    }

    if !as_json && plan.blockers.is_empty() {
        let verification = match plan.verify {
            VerifyChoice::None => "sin verificación".to_owned(),
            VerifyChoice::Quick => "verificación rápida".to_owned(),
            VerifyChoice::Full => "verificación completa".to_owned(),
        };
        print(&format!("Integración en {} (estrategia {}, {verification})\n", plan.base.branch, strategy_name(plan.strategy)));
    }
    let mut observer = |progress: Progress| match progress {
        Progress::EntryStarted(entry) => {
            let place = entry.worktree.as_deref().map_or_else(|| "worktree temporal".to_owned(), shown);
            let text = format!("--- {} ({place}) ---\n", entry_label(entry));
            if as_json {
                eprint!("{text}");
            } else {
                print(&text);
            }
        }
        Progress::Verification(event) => print_verify_event(&event, as_json),
        Progress::EntryFinished(result) => {
            if !as_json {
                print(&format!("{}\n", result_line(result, &plan.base.branch)));
            }
        }
    };
    let report = integrate::apply(&plan, &mut observer);

    if as_json {
        print(&format!("{}\n", integrate_json(&plan, Some(&report))));
    } else if !report.refused.is_empty() {
        // Nothing was started: the per-entry lines above only said "no intentada".
        eprintln!("aether-worktrees: no se puede aplicar: {}", report.refused.join("; "));
    }
    if !as_json {
        print(&summary_line(&report));
    }
    Ok(if report.completed() { 0 } else { 1 })
}

fn strategy_name(strategy: Strategy) -> &'static str {
    if strategy == Strategy::Rebase {
        "rebase"
    } else {
        "merge"
    }
}

fn entry_label(entry: &PlanEntry) -> String {
    match (&entry.branch, &entry.head) {
        (Some(branch), _) => branch.clone(),
        (None, Some(head)) => format!("(detached {})", head.get(..7).unwrap_or(head)),
        (None, None) => "(detached)".to_owned(),
    }
}

/// The dry-run: everything `--apply` would do, and nothing done.
fn plan_text(plan: &integrate::Plan) -> String {
    let mut text = format!("Plan de integración de {} (simulación)\n", shown(&plan.checkout));
    let place = plan.base_worktree.as_deref().map_or_else(|| "sin checkout en ningún worktree".to_owned(), |path| format!("en {}", shown(path)));
    text.push_str(&format!("Base: {} ({}), {place}\n", plan.base.branch, plan.base.source.label()));
    text.push_str(&format!("Estrategia: {}\n", strategy_name(plan.strategy)));
    match (&plan.verification, plan.verify) {
        (_, VerifyChoice::None) => text.push_str("Verificación: ninguna (--verify none)\n"),
        (Some(steps), _) if steps.source != PlanSource::None => {
            text.push_str(&format!("Verificación: {} ({} del checkout de la rama base)\n", level_name(steps.level), steps_origin(steps.source)));
            for (index, step) in steps.steps.iter().enumerate() {
                text.push_str(&format!("  {}. {} (en {})\n", index + 1, step.command_line(), step.cwd_label()));
            }
        }
        (Some(_), _) => text.push_str(&format!(
            "Verificación: no hay verificación configurada en el checkout de la rama base: --apply no integrará nada (define los pasos en su {CONFIG_FILE} o usa --verify none)\n"
        )),
        (None, _) => text.push_str("Verificación: no se puede determinar sin un checkout de la rama base\n"),
    }

    if plan.entries.is_empty() {
        text.push_str("Plan: no hay nada que integrar ni que limpiar.\n");
    } else {
        text.push_str("Plan, en orden de ejecución:\n");
        let labels: Vec<String> = plan.entries.iter().map(entry_label).collect();
        let width = labels.iter().map(|label| label.chars().count()).max().unwrap_or(0);
        let mut position = 0;
        for (entry, label) in plan.entries.iter().zip(&labels) {
            let (number, verb) = match entry.action {
                Action::Cleanup => (true, "limpiar "),
                Action::Integrate => (true, "integrar"),
                Action::Skip => (false, "omitir  "),
            };
            position += usize::from(number);
            let marker = if number { format!("{position:>2}.") } else { "  -".to_owned() };
            let padding = " ".repeat(width - label.chars().count());
            text.push_str(&format!("{marker} {label}{padding}  {verb}  {}\n", entry.reason));
        }
    }
    match plan.out_of_scope {
        0 => {}
        1 => text.push_str("1 rama sin worktree queda fuera del plan (añade --all-branches para incluirla).\n"),
        count => text.push_str(&format!("{count} ramas sin worktree quedan fuera del plan (añade --all-branches para incluirlas).\n")),
    }
    for blocker in &plan.blockers {
        text.push_str(&format!("--apply se negará a empezar: {blocker}\n"));
    }
    text.push_str("No se ha cambiado nada. Usa --apply para ejecutar este plan.\n");
    text
}

/// One line per entry as it finishes.
fn result_line(result: &EntryResult, base: &str) -> String {
    let label = entry_label(&result.entry);
    let detail = &result.detail;
    match result.outcome {
        Outcome::Integrated => {
            let cleanup = match &result.cleanup {
                Cleanup::Done | Cleanup::DoneWithNote(_) if result.entry.worktree.is_none() => "; rama eliminada".to_owned(),
                Cleanup::Done => "; worktree y rama eliminados".to_owned(),
                Cleanup::DoneWithNote(left) => format!("; worktree y rama eliminados; {left}"),
                Cleanup::Kept(why) => format!("; se conservan worktree y rama ({why})"),
                Cleanup::Blocked(why) => format!("; aviso: no se limpió: {why}"),
                Cleanup::Failed(problem) => format!("; aviso: no se pudo limpiar: {problem}"),
                Cleanup::None => String::new(),
            };
            format!("{label}: integrada en {base}{cleanup}")
        }
        Outcome::Cleaned => format!("{label}: limpiada ({detail})"),
        Outcome::Skipped => format!("{label}: omitida: {detail}"),
        Outcome::Conflict => format!("{label}: conflicto: {} ({detail})", result.conflicted_files.join(", ")),
        Outcome::VerificationFailed => format!("{label}: verificación fallida: {detail}"),
        Outcome::Failed => format!("{label}: falló: {detail}"),
        Outcome::NotAttempted if detail.is_empty() => format!("{label}: no intentada"),
        Outcome::NotAttempted => format!("{label}: no intentada: {detail}"),
        Outcome::NotCleaned => format!("{label}: no limpiada (aviso): {detail}"),
    }
}

/// Counts per outcome, in the order of the summary line.
fn summary_counts(report: &integrate::Report) -> [(&'static str, &'static str, usize); 8] {
    let count = |outcome: Outcome| report.results.iter().filter(|result| result.outcome == outcome).count();
    let warnings = report.results.iter().filter(|result| result.outcome == Outcome::NotCleaned || result.cleanup.is_warning()).count();
    [
        ("integrated", "integradas", count(Outcome::Integrated)),
        ("cleaned", "limpiadas", count(Outcome::Cleaned)),
        ("skipped", "omitidas", count(Outcome::Skipped)),
        ("conflicts", "conflictos", count(Outcome::Conflict)),
        ("verificationFailed", "verificaciones fallidas", count(Outcome::VerificationFailed)),
        ("failed", "fallos", count(Outcome::Failed)),
        ("notAttempted", "no intentadas", count(Outcome::NotAttempted)),
        ("warnings", "avisos", warnings),
    ]
}

fn summary_line(report: &integrate::Report) -> String {
    let counts: Vec<String> = summary_counts(report).iter().map(|(_, name, count)| format!("{name} {count}")).collect();
    format!("Resumen: {}.\n", counts.join(", "))
}

/// The document of `integrate --json`: the plan, and the results when it was applied.
fn integrate_json(plan: &integrate::Plan, report: Option<&integrate::Report>) -> Value {
    let entries: Vec<Value> = plan
        .entries
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let result = report.and_then(|report| report.results.get(index));
            let outcome = match (result, entry.action) {
                (Some(result), _) => result.outcome.token(),
                (None, Action::Skip) => Outcome::Skipped.token(),
                (None, _) => "planned",
            };
            json!({
                "branch": entry.branch,
                "worktree": entry.worktree.as_deref().map(shown),
                "head": entry.head,
                "ahead": entry.ahead,
                "behind": entry.behind,
                "action": entry.action.token(),
                "reason": entry.reason,
                "result": outcome,
                "detail": result.map(|result| result.detail.as_str()).filter(|detail| !detail.is_empty()),
                "conflictedFiles": result.map_or_else(Vec::new, |result| result.conflicted_files.clone()),
                "verification": result.and_then(|result| result.verification.as_ref()).map(verify_report_json),
                "cleanup": result.map_or("none", |result| result.cleanup.token()),
                "cleanupDetail": result.and_then(|result| result.cleanup.detail()),
                "ignoredFiles": entry.ignored,
                "nestedRepositories": entry.nested,
            })
        })
        .collect();
    let verification = plan.verification.as_ref();
    let mut document = json!({
        "repo": shown(&plan.checkout),
        "applied": report.is_some(),
        "completed": report.is_none_or(integrate::Report::completed),
        "base": {
            "branch": plan.base.branch,
            "source": plan.base.source.token(),
            "worktree": plan.base_worktree.as_deref().map(shown),
        },
        "strategy": strategy_name(plan.strategy),
        "verify": {
            "level": plan.verify.token(),
            "source": verification.map_or(PlanSource::None, |steps| steps.source).token(),
            "steps": verification.map_or_else(Vec::new, |steps| steps_json(&steps.steps)),
        },
        "blockers": report.map_or(&plan.blockers, |report| if report.refused.is_empty() { &plan.blockers } else { &report.refused }),
        "outOfScope": plan.out_of_scope,
        "entries": entries,
    });
    if let Some(report) = report {
        let summary: serde_json::Map<String, Value> = summary_counts(report).iter().map(|(key, _, count)| ((*key).to_owned(), json!(count))).collect();
        document["summary"] = Value::Object(summary);
    }
    document
}
