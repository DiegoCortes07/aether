use super::*;
use std::process::Command;

const HELP: &str = "aether-worktrees coordinate status
aether-worktrees coordinate profile <Silencioso|Equilibrado|Rendimiento|Nocturno>
aether-worktrees coordinate profile Personalizado <tareas> <cpu-%> <ram-libre-MiB> <disco-libre-MiB>
aether-worktrees coordinate run [--light] [--replace <grupo>] -- <programa> [argumentos...]
  --light: prueba puntual; sin esta opción se reserva un turno de compilación.
  --replace: sustituye solo esperas del mismo agente, directorio y grupo (salida 75).
  La orden se ejecuta directamente, sin intérprete, con los permisos del usuario.";

pub fn command(args: &[String]) -> io::Result<i32> {
    match args.first().map(String::as_str) {
        Some("status") if args.len() == 1 => println!("{}", snapshot()?),
        Some("profile") if args.len() == 2 || args.len() == 6 => {
            let custom = if args.len() == 6 {
                let mut values = [0; 4];
                for (value, text) in values.iter_mut().zip(&args[2..]) {
                    *value = text.parse().map_err(|_| invalid(HELP))?;
                }
                Some(values)
            } else {
                None
            };
            let policy = profile(&args[1], custom).map_err(invalid)?;
            let dir = default_dir();
            fs::create_dir_all(&dir)?;
            let gate = Admission::enter(&dir, DEFAULT_POLL_INTERVAL)?;
            gate.finish(publish(
                &dir.join("profile.json"),
                &json!([policy.name, custom]),
            ))?;
            println!("{}", policy.name);
        }
        Some("run") => return run(&args[1..]),
        None | Some("-h" | "--help" | "help") if args.len() <= 1 => println!("{HELP}"),
        _ => return Err(invalid(HELP)),
    }
    Ok(0)
}

fn run(args: &[String]) -> io::Result<i32> {
    let mut light = false;
    let mut replace = None;
    let mut it = args.iter();
    loop {
        match it.next().map(String::as_str) {
            Some("--") => break,
            Some("--light") if !light => light = true,
            Some("--replace") if replace.is_none() => {
                replace = Some(it.next().ok_or_else(|| invalid(HELP))?.as_str());
            }
            _ => return Err(invalid(HELP)),
        }
    }
    let program = it
        .next()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| invalid(HELP))?;
    let job = Job::new(&env::current_dir()?, light, replace)?;
    let opts = Options::from_env(if light { "focused" } else { "direct" });
    let guard = acquire_for(&opts, Some(job), &mut |event| {
        if let WaitEvent::Waiting { waited, .. } = event {
            eprintln!("aether-worktrees: en cola ({} ms)", waited.as_millis());
        }
    })?;
    let status = Command::new(program)
        .args(it)
        .env(super::super::HELD_ENV, guard.held_env_value())
        .status()?;
    Ok(status.code().unwrap_or(1))
}
