//! Mechanical evidence on two fresh linked worktrees. Caller enforces the live
//! repository policy (Memory), grant and Cloud receipt. Not a sandbox: approved
//! argv runs project code. Benchmarks print just JSON {"value":n,"metrics":{"rss":n}}
//! (positive primary, optional nonnegative guards; lower is better for all).
//! The approved deterministic renderer writes one PNG to AETHER_VISUAL_OUTPUT.

use super::{digest, Grant};
use crate::{collector::now_ms, verify::exec};
use serde_json::{json, Value};
use std::{
    fs,
    io::{Cursor, Read},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    thread,
    time::Duration,
};

#[cfg(test)]
mod tests;

#[derive(Debug)]
pub(crate) struct Measurement {
    pub recipe_sha: String,
    pub checks: Value,
    pub before: Value,
    pub after: Value,
    pub no_gain: bool,
    pub visual_pending: bool,
}

fn error(e: impl std::fmt::Display) -> String {
    format!("Verificación: {e}")
}

struct Runner<'a> {
    spec: exec::Spec,
    env: Vec<(String, String)>,
    deadline: u64,
    stop: &'a dyn Fn() -> bool,
}

impl Runner<'_> {
    fn remaining(&self) -> Result<Duration, String> {
        let ms = self.deadline.saturating_sub(now_ms());
        if ms == 0 || (self.stop)() {
            return Err("Verificación detenida o fuera de plazo".into());
        }
        Ok(Duration::from_millis(ms))
    }

    fn program(&self, name: &str) -> Result<PathBuf, String> {
        let path = self
            .env
            .iter()
            .find(|(k, _)| exec::same_name(k, "PATH"))
            .ok_or("PATH no disponible")?;
        let file = Path::new(name);
        if !file.is_absolute() && file.file_name() != Some(file.as_os_str()) {
            return Err("Se requiere un ejecutable absoluto o de PATH".into());
        }
        let mut file = file.to_owned();
        if cfg!(windows) && file.extension().is_none() {
            file.set_extension("exe");
        }
        let program = std::env::split_paths(&path.1)
            .map(|p| p.join(&file))
            .find(|p| p.is_file())
            .ok_or("No se encontró el ejecutable aprobado")?;
        let real = program.canonicalize().map_err(error)?;
        if (cfg!(windows)
            && !real
                .extension()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.eq_ignore_ascii_case("exe")))
            || self.spec.forbidden.iter().any(|p| real.starts_with(p))
            || exec::location_problem(&real, &exec::drive_is_remote).is_some()
        {
            return Err("Ejecutable no permitido para verificación directa".into());
        }
        // Keep the selected program name for multicall proxies (e.g. rustup).
        if cfg!(windows)
            && !program
                .extension()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.eq_ignore_ascii_case("exe"))
        {
            return Err("Se requiere un ejecutable .exe".into());
        }
        Ok(program)
    }

    fn run(&self, cwd: &Path, argv: &[String], png: Option<&Path>) -> Result<exec::Run, String> {
        let (name, args) = argv.split_first().ok_or("Receta vacía")?;
        let spec = exec::Spec {
            program: self.program(name)?,
            args: args.to_vec(),
            cwd: cwd.into(),
            ..self.spec.clone()
        };
        let mut env = self.env.clone();
        if let Some(path) = png {
            env.push((
                "AETHER_VISUAL_OUTPUT".into(),
                path.to_str().ok_or("Ruta PNG inválida")?.into(),
            ));
        }
        let timeout = self.remaining()?.min(spec.timeout);
        let cancel = AtomicBool::new(false);
        // Keep the non-Send coordinator callback on its original thread.
        let run = thread::scope(|scope| {
            let worker =
                scope.spawn(|| exec::run_in(&spec, env, timeout, &exec::job_containment, &cancel));
            while !worker.is_finished() {
                if self.remaining().is_err() {
                    cancel.store(true, Ordering::SeqCst);
                    break;
                }
                thread::sleep(Duration::from_millis(20));
            }
            worker
                .join()
                .map_err(|_| "Falló el ejecutor de verificación".to_string())
        })?;
        self.remaining()?;
        if run.outcome != exec::Outcome::Exited(0) {
            return Err(format!(
                "Falló {name}: {:?}: {}",
                run.outcome,
                run.output.chars().take(2048).collect::<String>()
            ));
        }
        Ok(run)
    }

    fn inspect(&self, dir: &Path, sha: &str) -> Result<PathBuf, String> {
        let git = |args: &[&str]| {
            let argv: Vec<_> = ["git", "--no-optional-locks", "-c", "core.fsmonitor=false"]
                .iter()
                .chain(args)
                .map(|s| s.to_string())
                .collect();
            self.run(dir, &argv, None)
        };
        let info = git(&[
            "rev-parse",
            "--show-prefix",
            "--path-format=absolute",
            "--git-common-dir",
        ])?;
        let lines: Vec<_> = info.output.lines().collect();
        let [prefix, common] = lines.as_slice() else {
            return Err("Identidad Git ambigua".into());
        };
        // Run.output deliberately masks long tokens, including commit ids.
        // Compare inside Git instead: the symmetric difference must be empty.
        if info.truncated
            || !prefix.is_empty()
            || !matches!(sha.len(), 40 | 64)
            || !sha.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err("Identidad Git inválida".into());
        }
        let distance = git(&["rev-list", "--count", &format!("HEAD...{sha}"), "--"])?;
        if distance.truncated || distance.output.trim() != "0" {
            return Err("Worktree o SHA distinto del aprobado".into());
        }
        if git(&[
            "status",
            "--porcelain=v1",
            "--untracked-files=all",
            "--ignore-submodules=none",
        ])?
        .total_bytes
            != 0
        {
            return Err("Worktree modificado durante la verificación".into());
        }
        Path::new(common).canonicalize().map_err(error)
    }

    fn capture(&self, dir: &Path, sha: &str, argv: &[String], name: &str) -> Result<Value, String> {
        let path = self.spec.scratch.join(name);
        if path.try_exists().map_err(error)? {
            return Err("Captura preexistente".into());
        }
        self.run(dir, argv, Some(&path))?;
        self.image(sha, name)
    }

    fn image(&self, sha: &str, name: &str) -> Result<Value, String> {
        let path = self.spec.scratch.join(name);
        if !path.symlink_metadata().map_err(error)?.is_file()
            || path.canonicalize().map_err(error)? != path
        {
            return Err("Captura fuera del directorio autorizado".into());
        }
        const MAX: usize = 16 * 1024 * 1024;
        let mut bytes = vec![];
        fs::File::open(&path)
            .map_err(error)?
            .take(MAX as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(error)?;
        if bytes.len() > MAX {
            return Err("PNG demasiado grande".into());
        }
        let mut reader = png::Decoder::new(Cursor::new(&bytes))
            .read_info()
            .map_err(error)?;
        let len = reader
            .output_buffer_size()
            .filter(|&n| n <= MAX * 4)
            .ok_or("Dimensiones PNG excesivas")?;
        let frame = reader.next_frame(&mut vec![0; len]).map_err(error)?;
        reader.finish().map_err(error)?;
        Ok(
            json!({"sha":sha,"path":path,"sha256":digest(&bytes),"width":frame.width,"height":frame.height}),
        )
    }
}

fn no_gain(before: &Value, after: &Value, noise: f64) -> Result<bool, String> {
    let primary = |v: &Value| {
        v["value"]
            .as_f64()
            .filter(|x| *x > 0.)
            .ok_or("Benchmark sin valor positivo")
    };
    let mut rejected = primary(after)? >= primary(before)? * (1. - noise / 100.);
    let guards = |v: &Value| match v.get("metrics") {
        None => Ok(serde_json::Map::new()),
        Some(Value::Object(map)) => Ok(map.clone()),
        _ => Err("Métricas inválidas"),
    };
    let (a, b) = (guards(before)?, guards(after)?);
    if a.len() != b.len() {
        return Err("Métricas no comparables".into());
    }
    let number = |v: &Value| v.as_f64().filter(|x| *x >= 0.).ok_or("Métrica inválida");
    for (k, v) in a {
        rejected |= number(b.get(&k).ok_or("Falta una métrica")?)? > number(&v)?;
    }
    Ok(rejected)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn measure(
    g: &Grant,
    base: &Path,
    head: &Path,
    sha: &str,
    category: &str,
    artifacts: &Path,
    deadline: u64,
    stop: &dyn Fn() -> bool,
) -> Result<Measurement, String> {
    if g.checks
        .iter()
        .chain(&g.benchmark)
        .chain(&g.visual)
        .any(|v| !super::policy::allowed(v))
    {
        return Err("Receta no autorizada para ejecución nocturna".into());
    }
    if (!g.cloud && g.checks.is_empty()) || g.timeout_ms == 0 || !(0.0..100.).contains(&g.noise_pct)
    {
        return Err("Receta de verificación incompleta".into());
    }
    if stop() || deadline <= now_ms() {
        return Err("Verificación detenida o fuera de plazo".into());
    }
    let base = base.canonicalize().map_err(error)?;
    let head = head.canonicalize().map_err(error)?;
    fs::create_dir_all(artifacts).map_err(error)?;
    let artifacts = artifacts.canonicalize().map_err(error)?;
    if base == head || artifacts.starts_with(&base) || artifacts.starts_with(&head) {
        return Err("Se requieren worktrees y artefactos independientes".into());
    }
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let scratch = artifacts.join(format!(
        "verify-{}-{}-{}",
        std::process::id(),
        now_ms(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&scratch).map_err(error)?;
    let spec = exec::Spec {
        program: PathBuf::new(),
        args: vec![],
        cwd: head.clone(),
        scratch,
        target_dir: None,
        host_env: exec::ENV_ALLOW
            .iter()
            .chain(["HOME", "LANG", "LC_ALL"].iter())
            .filter_map(|&k| std::env::var(k).ok().map(|v| (k.into(), v)))
            .collect(),
        timeout: Duration::from_millis(g.timeout_ms),
        forbidden: vec![base.clone(), head.clone()],
    };
    let mut env = exec::build_env(&spec);
    env.extend(
        super::policy::GIT_ENV
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string())),
    );
    let runner = Runner {
        env,
        spec,
        deadline,
        stop,
    };
    let common = runner.inspect(&base, &g.base_sha)?;
    let verify = |path: &Path, id: &str| {
        if runner.inspect(path, id)? != common {
            return Err("Los worktrees no pertenecen al mismo repositorio".to_string());
        }
        Ok(())
    };
    verify(&head, sha)?;
    let mut checks = vec![];
    for argv in &g.checks {
        let run = runner.run(&head, argv, None)?;
        verify(&head, sha)?;
        checks.push(json!({
            "argv":argv, "exit":0, "duration_ms":run.duration_ms,
            "summary":run.summary.chars().take(2048).collect::<String>(),
            "truncated":run.truncated || run.summary_truncated || run.summary.chars().count()>2048
        }));
    }
    let recipe = json!({
        "checks":g.checks, "cloud":g.cloud, "category":category,
        "benchmark":g.benchmark, "visual":g.visual,
        "noise_pct":g.noise_pct, "timeout_ms":g.timeout_ms
    });
    let mut result = Measurement {
        recipe_sha: digest(recipe.to_string().as_bytes()),
        checks: json!({"sha":sha,"base":g.base_sha,"os":std::env::consts::OS,"arch":std::env::consts::ARCH,"results":checks}),
        before: Value::Null,
        after: Value::Null,
        no_gain: false,
        visual_pending: false,
    };
    match category {
        "performance" => {
            let argv = g
                .benchmark
                .as_ref()
                .ok_or("Falta el benchmark autorizado")?;
            let bench = |dir: &Path| {
                let run = runner.run(dir, argv, None)?;
                if run.truncated {
                    return Err("Benchmark truncado".to_string());
                }
                serde_json::from_str(&run.output).map_err(error)
            };
            verify(&base, &g.base_sha)?;
            result.before = bench(&base)?;
            verify(&head, sha)?;
            result.after = bench(&head)?;
            result.no_gain = no_gain(&result.before, &result.after, g.noise_pct)?;
        }
        "visual" => {
            if let Some(argv) = &g.visual {
                verify(&base, &g.base_sha)?;
                result.before = runner.capture(&base, &g.base_sha, argv, "before.png")?;
                verify(&head, sha)?;
                result.after = runner.capture(&head, sha, argv, "after.png")?;
                if runner.image(&g.base_sha, "before.png")? != result.before {
                    return Err("La captura inicial fue modificada".into());
                }
            } else {
                result.visual_pending = true;
            }
        }
        _ => {}
    }
    verify(&base, &g.base_sha)?;
    verify(&head, sha)?;
    Ok(result)
}
