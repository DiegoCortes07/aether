use super::*;
use std::{borrow::Cow, fmt::Write};

fn phase(r: &Record, now: u64) -> Cow<'static, str> {
    if let Some(done) = r.outcome {
        return Cow::Borrowed(match done {
            Outcome::Failed if node::permit_timeout(r) => "venció el plazo del permiso",
            Outcome::Failed if node::idle_timeout(r) => "detenida por inactividad",
            Outcome::Passed if r.plan.run.destination != github::DESTINATION => "receta finalizada con éxito",
            Outcome::Passed => "verificada", Outcome::Failed => "falló",
            Outcome::Incomplete if super::super::loss::closed_by_user(r) => "cierre local sin resultado",
            Outcome::Incomplete => "incompleta", Outcome::Refused => "rechazada", Outcome::Cancelled => "cancelada",
        });
    }
    if r.stop_requested { return Cow::Borrowed("parada solicitada; final por confirmar"); }
    match r.phase {
        Phase::Proposed if r.plan.expires_ms <= now => Cow::Borrowed("propuesta vencida"),
        Phase::Proposed => Cow::Borrowed("espera tu confirmación"),
        Phase::Offered | Phase::Uncertain => Cow::Borrowed("envío sin confirmar; no lo repitas"),
        Phase::Active => node::queue_label(r).map_or(Cow::Borrowed("enviada"), Cow::Owned),
        Phase::Ended => Cow::Borrowed("sin veredicto"),
    }
}

fn remote(status: Option<Remote>) -> &'static str {
    match status {
        None => "sin datos", Some(Remote::Running) => "en curso", Some(Remote::Queued) => "en cola",
        Some(Remote::Success) => "correcto", Some(Remote::Cancelled) => "cancelado", Some(Remote::Failure) => "falló",
    }
}

fn result(check: &CheckStatus) -> &'static str {
    match check {
        CheckStatus::Passed => "correcto", CheckStatus::Failed => "falló",
        CheckStatus::NotRun => "no ejecutado", CheckStatus::NotAvailable => "sin datos",
        CheckStatus::FormatOnly => "solo formato",
    }
}

pub(super) fn list(db: &Store, project: &str, now: u64) -> Result<String, String> {
    let mut out = help();
    let mut count = 0;
    for record in db.history(Some(project), super::super::store::History::Build)? {
        if record.phase == Phase::Proposed && record.plan.expires_ms <= now { continue; }
        if record.plan.run.destination != github::DESTINATION && node::target(&record).is_err() { continue; }
        count += 1;
        let run = &record.plan.run;
        let state = list_phase(&record, now)?;
        let _ = write!(out, "\n{:.12} · {} en {} · {:.12} · {state}", record.id(), run.recipe.name, run.destination, run.source_sha);
    }
    if count == 0 { out.push_str("\nNo hay trabajos en este proyecto."); }
    Ok(out)
}

fn list_phase(record: &Record, now: u64) -> Result<Cow<'static, str>, String> {
    if record.plan.run.destination == github::DESTINATION && record.phase == Phase::Active && !record.stop_requested {
        if let Some(report) = github::Report::read(record)? {
            return Ok(Cow::Borrowed(if report.state.complete() { "terminó · faltan resultados" } else { remote(Some(report.state)) }));
        }
    }
    Ok(phase(record, now))
}

pub(super) fn search_commit(
    db: &Store, project: &str, commit: &str, page_text: Option<&str>, now: u64,
) -> Result<String, String> {
    use super::super::store::BUILD_PAGE;
    if !super::super::source::sha(commit) {
        return Err("usa un SHA completo de 40 caracteres hexadecimales en minúscula".into());
    }
    let page = match page_text {
        None => 1,
        Some(text) if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) => {
            text.parse::<u64>().map_err(|_| "número de página fuera de rango")?
        }
        Some(_) => return Err("la página debe ser un entero decimal positivo".into()),
    };
    if page == 0 { return Err("la página debe ser un entero decimal positivo".into()); }
    let offset = page.checked_sub(1).and_then(|n| n.checked_mul(BUILD_PAGE as u64))
        .filter(|n| *n <= i64::MAX as u64).ok_or("página fuera de rango")?;
    let mut records = db.builds_for_commit(project, commit, offset as i64)?;
    let has_more = records.len() > BUILD_PAGE;
    records.truncate(BUILD_PAGE);
    let mut out = format!("Trabajos guardados para {commit} · página {page}");
    for record in &records {
        let run = &record.plan.run;
        let _ = write!(out, "\n{} en {} · {}\n/compilar ver {}",
            run.recipe.name, run.destination, list_phase(record, now)?, record.id());
    }
    if has_more {
        if let Some(next) = page.checked_add(1) {
            let _ = write!(out, "\nMás resultados: /compilar buscar {commit} {next}");
        }
    }
    if records.is_empty() {
        out.push_str("\nNo hay trabajos guardados para ese commit en este proyecto y página.");
    }
    Ok(out)
}

pub(super) fn show(db: &Store, r: &Record, now: u64) -> Result<String, String> {
    let run = &r.plan.run;
    if run.destination != github::DESTINATION { return linux_card(db,r,now); }
    let src = github::source(r)?;
    let id = r.id();
    let key = r.challenge();
    let mut out = format!("{} · {} · {id}\nGitHub Actions · {} · proyecto {:.12}\nCommit {} en origin/{}\nControl {} en origin/{}\nHuella: {key}",
        run.recipe.name, phase(r,now), src.slug, run.project, run.source_sha, src.branch, src.control, src.default);
    if src.tip != run.source_sha {
        let _ = write!(out, "\nPunta de origin/{} en la propuesta: {}. Solo se prueba el commit indicado.", src.branch, src.tip);
    }
    if r.phase == Phase::Proposed && r.plan.expires_ms > now {
        out.push_str("\nWindows y Linux x64 · pruebas completas y release · 150 min por sistema + preparación (10 min).\nSolo GitHub cubre los dos sistemas. Usará el commit ya publicado; no se envían cambios locales ni se crean ramas.");
        let _ = write!(out, "\nÚltima duración medida, sin cola ni descarga: {}",
            analysis::last(db,r).unwrap_or_else(|| "sin datos".into()));
        out.push_str("\nArchivos sin firmar por sistema: aether-tui, aether-observer, agent-radar-history, aether-agy-statusline y aether-worktrees. No se ejecutan en este PC.");
        out.push_str("\nSolo repositorio privado confirmado por GitHub y commit publicado. Cargo autorizado: 0 USD. Consume cuota y almacenamiento. No puedo verificar la facturación. Confirma solo sin medio de pago (sin-pago) o con bloqueo efectivo a cero, también para almacenamiento (bloqueo-cero). Una alerta no basta.");
        let _ = write!(out, "\nPara revisar la cuenta, privacidad, control y commit sin iniciar:\n/compilar comprobar {id} {key} <usuario-gh> <sin-pago|bloqueo-cero>");
        let _ = write!(out, "\nAutorizas una ejecución y su consulta con tu sesión de gh. No pegues tokens. Válida {} s:\n/compilar confirmar {id} {key} <usuario-gh> <sin-pago|bloqueo-cero>",
            (r.plan.expires_ms - now).div_ceil(1000));
    }
    if let Some(handle) = &r.handle {
        let _ = write!(out, "\nhttps://github.com/{}/actions/runs/{handle} · intento 1", src.slug);
    } else if matches!(r.phase, Phase::Offered | Phase::Uncertain) {
        let _ = write!(out, "\nTítulo que se busca con la misma cuenta de GitHub:\n{}\nSi no aparece un único intento, el envío sigue sin confirmar. Actualizar no lo vuelve a lanzar.", github::run_title(r));
    }
    if let Some(report) = github::Report::read(r)? {
        let newer_retry = analysis::newer_retry_status(&db.conn, r)?;
        let _ = write!(out, "\nGitHub: {} · preparación: {}", remote(Some(report.state)), remote(report.prepare));
        let mut has_copies = false;
        for part in &report.parts {
            let _ = write!(out, "\n\n{} · trabajo: {}",part.platform.id(),remote(part.job));
            let steps = part.step_summary();
            if !steps.is_empty() {
                let _ = write!(out, "\nÚltima consulta a Actions: {steps}");
            }
            if let Some(file) = &part.artifact {
                let _ = write!(out, "\nArchivo: {} bytes{}\n{}",file.bytes,
                    if file.expired { " · no disponible" } else { "" }, file.digest);
                if !file.expired && part.evidence.is_none() {
                    if let Some(end) = file.expires_ms {
                        if end <= now {
                            out.push_str("\nYa pasó la fecha de vencimiento informada por GitHub.");
                        } else {
                            let _ = write!(out, "\nSegún la última consulta, vence en {} h o menos.",
                                (end - now).div_ceil(3_600_000));
                        }
                    }
                }
            }
            let mut recovered = false;
            match github::copies::latest(db, r, part) {
                Ok(Some(copy)) => {
                    has_copies = true;
                    recovered = true;
                    if let Some(path) = copy.destination {
                        let _ = write!(out,"\nÚltima copia posterior al cierre (sin cambiar el veredicto): {path}");
                    }
                }
                Err(_) => out.push_str("\nNo se pudo comprobar el registro de la copia posterior al cierre."),
                Ok(None) => {}
            }
            let Some(e) = &part.evidence else {
                out.push_str("\nSin recibo comprobado en este veredicto.");
                if !recovered && part.job.is_some_and(Remote::complete) &&
                    part.artifact.as_ref().is_some_and(|f| !f.expired
                        && f.bytes <= super::super::evidence::MAX_ARCHIVE_BYTES
                        && f.expires_ms.is_none_or(|end| end > now)) {
                    let os = match part.platform {
                        Platform::WindowsX64 => "windows",
                        Platform::LinuxX64 => "linux",
                    };
                    let _ = write!(out, "\nRecoger solo esta plataforma: /compilar recoger {id} {key} {os}");
                }
                continue;
            };
            let _ = write!(out,"\nDependencias: {} · pruebas: {} · release: {}",
                result(&e.dependencies), result(&e.suite), result(&e.build));
            if let Some(ms) = analysis::elapsed(e) { let _ = write!(out," · {} s",ms.div_ceil(1000)); }
            if part.platform == Platform::LinuxX64 {
                match super::super::evidence::compatible_glibc(&e.versions) {
                    Some(v) => { let _ = write!(out, "\nglibc máxima observada: {v} · límite 2.35"); }
                    None => out.push_str("\nNo se confirmó la compatibilidad con glibc 2.35 de los cinco binarios."),
                }
            }
            if e.failures.iter().any(|f| f.kind == FailureKind::Infrastructure) {
                out.push_str("\nFallo de infraestructura. No se pide corregir el código.");
            } else if e.suite == CheckStatus::Failed {
                match newer_retry {
                    Some("passed") => out.push_str("\nUn reintento posterior terminó correctamente; esta falla anterior no autoriza un aviso a la misión. Revisa el recibo más reciente."),
                    Some(_) => out.push_str("\nHay un reintento posterior o ambiguo; esta falla anterior no autoriza un aviso a la misión. Revisa el recibo más reciente."),
                    None => {
                        let delta = analysis::compare(db,r,e);
                        out.push_str(&analysis::failure_guidance(e, &run.source_sha, src.base.as_deref(), delta.as_ref()));
                    }
                }
            }
            if !e.missing_outputs.is_empty() { let _ = write!(out,"\nFaltan: {}", e.missing_outputs.join(", ")); }
            for file in &e.outputs {
                let smoke = file.tested_on.map_or_else(|| result(&file.smoke), Platform::id);
                let _ = write!(out,"\n{} · {} bytes · arranque: {} · SHA-256 {}",file.name,file.bytes,smoke,file.sha256);
            }
            if let Some(folder) = &e.destination {
                let _ = write!(out,"\nCopia sin firmar · no ejecutada aquí: {folder}");
            }
        }
        if has_copies || report.parts.iter().any(|part| part.evidence.is_some()) {
            let _ = write!(out,"\nComparar las copias locales con el recibo: /compilar archivos {id}");
            let _ = write!(out,"\nTiempos y muestras de la máquina: /compilar recursos {id}");
        }
        if newer_retry.is_none() && analysis::feedback(db, r).is_ok_and(|text| !text.is_empty()) {
            let _ = write!(out, "\nRevisar si la misión autora puede recibir los fallos nuevos: /compilar avisar {id}");
        }
        for flaky in analysis::passed_flaky(db, r) {
            let tests = flaky.tests.iter().take(12).map(|name| format!("  · {name}")).collect::<Vec<_>>().join("\n");
            let _ = write!(out, "\n\npassed_flaky · Correcto al repetir en copia limpia · {} (informativo; el resultado guardado no cambia).\n{tests}", flaky.platform.id());
            if flaky.tests.len() > 12 { out.push_str("\n(Se muestran 12 pruebas.)"); }
        }
        if r.phase == Phase::Ended && r.outcome == Some(Outcome::Passed) {
            let _ = write!(out, "\nCon este HEAD limpio: /compilar entrega {id}\nExigir las diez copias locales y comprobarlas: /compilar entrega {id} archivos");
        }
        if report.state.complete() && r.phase != Phase::Ended {
            if report.parts.iter().any(|part| part.artifact.is_none()) {
                out.push_str("\nGitHub terminó, pero los archivos pueden tardar en aparecer. Vuelve a consultar antes de cerrar.");
            }
            let _ = write!(out, "\nSolo si ya no hay resultados recuperables. Queda incompleta; recoger después no cambia el veredicto:\n/compilar cerrar {id} {key}");
        }
    }
    if r.phase != Phase::Proposed && r.account.is_some() {
        if r.phase != Phase::Ended { let _ = write!(out, "\n/compilar actualizar {id}"); }
        let _ = write!(out, "\n/compilar recoger {id} {key} <windows|linux|todos>");
    }
    if r.phase != Phase::Ended { let _ = write!(out, "\n/compilar cancelar {id} {key}"); }
    Ok(out)
}

fn linux_card(db: &Store, r: &Record, now: u64) -> Result<String,String> {
    let run = &r.plan.run;
    let target = node::target(r)?;
    let id = r.id();
    let key = r.challenge();
    let mut out = format!("{} · {} · {id}\nLinux x64 · {}\nProyecto {:.12} · commit {}\nHuella: {key}",
        run.recipe.name, phase(r,now), target.describe(), run.project, run.source_sha);
    out.push_str(&super::super::loss::history(&db.conn,r)?);
    if let Some(summary) = node::progress_summary(r) {
        match now.checked_sub(r.changed_ms) {
            Some(ms) => { let _ = write!(out,"\nConsulta de hace {} s · no es información en vivo.\n{summary}", ms / 1000); }
            None => { let _ = write!(out,"\nÚltima consulta · antigüedad desconocida.\n{summary}"); }
        }
    }
    if r.phase == Phase::Proposed && r.plan.expires_ms > now {
        if let Some(waiting) = super::super::placement::busy_note(db, &target, &run.project)? {
            let _ = write!(out, "\n{waiting}");
        } else {
            if node::idle_limited(run) {
                out.push_str("\nParada tras 15 min sin salida ni avance de CPU comprobados. El silencio por sí solo no basta.");
            }
            if super::super::machines::has_cap(&db.conn, &run.destination, aether_run::BUILD_QUEUE_CAPABILITY).unwrap_or(false) {
                let active = target.active_count(&db.conn)?;
                if active >= aether_run::MAX_CONCURRENT_BUILDS {
                    let _ = write!(
                        out,
                        "\nCola en la VM: {active} en curso/cola (máx. {} a la vez); al confirmar entrará en cola FIFO.",
                        aether_run::MAX_CONCURRENT_BUILDS
                    );
                }
            }
            let _ = write!(out, "\nOpcional: comprobar el commit, el entorno y la disponibilidad por SSH. Envía la receta y sus identificadores; no inicia la compilación.\n/compilar comprobar {id} {key} {} equipo", target.user);
            let description = match run.recipe.name.as_str() {
                "release" => "solo binarios, no pruebas",
                aether_run::windows_release::RECIPE => "ejecutables Windows x64, sin pruebas de ejecución",
                _ => "pruebas, no binarios release",
            };
            let _ = write!(out,"\nnode scripts/verify.mjs {} · {description} · 150 min · registro hasta 64 MiB.\nEl commit debe estar en ese equipo; no se envía código, no se crea ni se apaga una VM.\nAutorizas un intento y su consulta por SSH. Sin reintentos. Válida {} s:\n/compilar confirmar {id} {key} {} equipo",
                run.recipe.name,(r.plan.expires_ms - now).div_ceil(1000),target.user);
        }
    }
    if !matches!(r.phase,Phase::Proposed | Phase::Ended) {
        let _ = write!(out,"\n/compilar actualizar {id} · consulta el intento, no vuelve a lanzarlo.");
    }
    if r.phase != Phase::Ended {
        let _ = write!(out,"\n/compilar cancelar {id} {key}");
    }
    if let Some(receipt) = &r.receipt {
        if node::permit_timeout(r) {
            out.push_str("\nVenció el plazo del permiso. No demuestra inactividad ni un fallo de pruebas. No se reintentará.");
        } else if node::idle_timeout(r) {
            out.push_str("\nDetenida por inactividad confirmada. No demuestra un fallo de las pruebas. No se reintentará.");
        }
        let hint = match receipt["reason"].as_str() {
            Some("other_registry") => super::super::controller::OTHER,
            Some("state_changed") => super::super::controller::STATE,
            Some("clock_doubtful") => super::super::controller::CLOCK,
            Some("commit_not_available_locally") => "El equipo no dispone de ese commit. No se publicó ni se envió código.",
            Some("project_not_allowed" | "recipe_not_allowed") => "El equipo no admite ese proyecto o receta. Revisa la política del nodo.",
            Some("permit_expired") => "El permiso venció antes de iniciar el trabajo. Para intentarlo de nuevo, prepara otra propuesta.",
            Some("worker_busy") => "El equipo ya tiene otro intento pendiente. No repitas esta propuesta ni asumas que está libre. Comprueba /compilar destinos y el estado de cualquier trabajo que conozcas; solo después prepara una propuesta local nueva y confírmala si sigue vigente.",
            Some("build_queue_full") => "La cola de compilaciones del equipo está llena. Espera a que termine alguna compilación y vuelve a intentarlo.",
            Some("build_environment_unavailable") => "Revisa las herramientas y la caché sin conexión del proyecto. El trabajo no se inició.",
            Some("target_volume_below_safe_free_space") => "No se pudieron confirmar 40 GiB libres en el equipo. Revisa el disco; no se inició el trabajo.",
            Some("node_disallows_retries_effects_and_unsupported_limits") => "Este nodo no admite los límites solicitados. Revisa su versión. No se lanzó con menos protección.",
            Some(_) if super::super::loss::closed_by_user(r) => "",
            Some("worker_not_viable") => "Revisa el servicio del equipo con /equipos.",
            Some(_) => "El nodo no admitió la solicitud. Revisa su política, sus límites y el reloj.",
            None => "",
        };
        if !hint.is_empty() { let _ = write!(out,"\n{hint}"); }
        if r.outcome == Some(Outcome::Refused) && receipt["reason"] == "worker_busy" {
            let _ = write!(out, "\nNueva propuesta manual, no un reintento: /compilar {} {} en {}",
                run.recipe.name, run.source_sha, run.destination);
        }
        if let Some(code) = receipt["exit_code"].as_i64() { let _ = write!(out,"\nCódigo de salida: {code}."); }
    }
    if super::storage::available(r, &target) {
        let _ = write!(out, "\nConsultar el almacenamiento del intento por SSH, sin borrar: /compilar espacio {id} {key} {} equipo", target.user);
    }
    if r.outcome == Some(Outcome::Passed) {
        out.push_str("\nSolo acredita esta receta en Linux. No prueba Windows ni la ejecución de los binarios.");
        if matches!(run.recipe.name.as_str(), "release" | aether_run::windows_release::RECIPE) {
            let platform = if run.recipe.name == "release" { "linux" } else { "windows" };
            if let Some(summary) = transfers::saved(db,r)? {
                let _ = write!(out,"\n{summary}\nComprobar sin conectar al equipo: /compilar archivos {id}");
            }
            let _ = write!(out,"\nPara traer o comprobar las cinco copias (hasta 128 MiB por archivo):\n/compilar recoger {id} {key} {platform}");
        }
    }
    Ok(out)
}
