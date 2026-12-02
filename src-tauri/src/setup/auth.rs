//! Step 3: login or key of the chosen engine. A key goes to the OS key store (what `/key` uses) or stays in the user's own
//! environment; it is never written to a file of Aether, never printed, and never part of an audit row.
use super::provider::{status, Status};
use super::{ui, Ask, Env, Prompter};
use crate::assistant::api;
use crate::assistant::availability;
use crate::deepseek_balance::validate_key;
use crate::persistence::{AuditEntry, Memory};

const ATTEMPTS: usize = 3;

pub(crate) fn env_name(engine: &str) -> Option<&'static str> {
    match engine {
        "deepseek" => Some("DEEPSEEK_API_KEY"),
        _ => api::Engine::from_id(engine).map(api::Engine::key_env),
    }
}

pub(crate) fn run(memory: &Memory, p: &mut dyn Prompter, env: &Env, engine: &str) -> Ask<()> {
    match engine {
        "claude" => claude_login(p, env),
        "openai" => codex_login(p, env)?,
        _ if env_name(engine).is_some() => api_key(memory, p, env, engine)?,
        _ => ui::info(p, if engine == "agy" { "AGY no necesita clave ni login desde AETHER." } else { "«auto» usa lo que esté listo: no necesita clave ni login propios." }),
    }
    Ok(())
}

fn claude_login(p: &mut dyn Prompter, env: &Env) {
    if !availability::claude_cli(&env.host) {
        ui::warn(p, "No se encontró la CLI de Claude Code. Instálala y luego: Ejecuta `claude` y usa /login.");
    } else if availability::claude_session(&env.host) {
        ui::ok(p, "Se detectó una sesión de Claude iniciada.");
    } else {
        ui::warn(p, "Claude Code no tiene sesión iniciada. Para iniciarla (instrucciones oficiales): Ejecuta `claude` y usa /login.");
        ui::info(p, "AETHER no lanza ni lee ese login.");
    }
}

fn codex_login(p: &mut dyn Prompter, env: &Env) -> Ask<()> {
    let Some(codex) = availability::locate("codex", &env.host) else {
        ui::warn(p, "No se encontró la CLI de Codex (`codex`). Instálala y vuelve a ejecutar el asistente.");
        return Ok(());
    };
    if availability::codex_session(&env.host) {
        ui::ok(p, "Se detectó una sesión de Codex iniciada.");
        return Ok(());
    }
    ui::warn(p, "Codex no tiene sesión iniciada.");
    if !p.yes_no("¿Ejecutar `codex login` ahora? (abre el inicio de sesión oficial)", false)? { return Ok(()); }
    match (env.run_login)(&codex, &["login"]) {
        Ok(true) if availability::codex_session(&env.host) => ui::ok(p, "Sesión de Codex iniciada."),
        Ok(true) => ui::warn(p, "`codex login` terminó, pero todavía no se ve la sesión."),
        Ok(false) => ui::warn(p, "`codex login` terminó con error; puedes repetirlo a mano en otra terminal."),
        Err(e) => ui::warn(p, &format!("no se pudo ejecutar `codex login`: {e}")),
    }
    Ok(())
}

fn api_key(memory: &Memory, p: &mut dyn Prompter, env: &Env, engine: &str) -> Ask<()> {
    let name = env_name(engine).expect("an API engine");
    let ready = status(engine, env) == Status::Ready;
    if ready {
        ui::ok(p, &format!("Ya hay una clave de {engine} (almacén de Windows o variable de entorno)."));
    } else {
        ui::info(p, &format!("Todavía no hay una clave de {engine}."));
    }
    let options = vec![
        "Guardar en el Administrador de credenciales de Windows (campo oculto)".to_owned(),
        format!("Usar la variable de entorno {name}"),
        "Omitir por ahora".to_owned(),
    ];
    match p.choice("¿Dónde quieres guardar la clave?", &options, if ready { 2 } else { 0 })? {
        0 => store_key(memory, p, env, engine)?,
        1 => {
            if (env.var)(name).is_some_and(|v| !v.trim().is_empty()) {
                ui::ok(p, &format!("{name} está presente en el entorno de este proceso (su valor no se muestra)."));
            } else {
                ui::warn(p, &format!("{name} no está definida en el entorno de este proceso."));
                ui::info(p, "Defínela una vez en PowerShell y abre una terminal nueva (no se escribe ningún archivo):");
                ui::block(p, &format!("[Environment]::SetEnvironmentVariable(\"{name}\", \"<tu-clave>\", \"User\")"));
            }
        }
        _ => ui::info(p, "Sin cambios en la clave."),
    }
    Ok(())
}

/// The `action_kind` `/key` audits with.
fn audit_kind(engine: &str) -> &'static str {
    api::Engine::from_id(engine).map_or("deepseek_key", api::Engine::audit_kind)
}

fn store_key(memory: &Memory, p: &mut dyn Prompter, env: &Env, engine: &str) -> Ask<()> {
    for _ in 0..ATTEMPTS {
        let typed = p.hidden("Pega la clave (no se muestra; vacío cancela)")?;
        if typed.trim().is_empty() { break; }
        let key = match validate_key(&typed) {
            Ok(k) => k,
            Err(why) => {
                ui::warn(p, &why);
                continue;
            }
        };
        let id = uuid::Uuid::new_v4().to_string();
        let audit = |status: &str| AuditEntry {
            id: id.clone(), timestamp: env.now_ms, action_kind: audit_kind(engine).into(), target_session: None,
            payload: "set".into(), approved_by_user: true, execution_status: status.into(),
        };
        if memory.audit_insert(&audit("pending")).is_err() {
            ui::warn(p, "No se pudo abrir el registro de auditoría: no se guardó la clave.");
            return Ok(());
        }
        let saved = (env.keys)(engine).set(&key).is_ok();
        let closed = memory.audit_update_status(&id, if saved { "ok" } else { "error" });
        match (saved, closed.is_ok()) {
            (true, true) => ui::ok(p, "Clave guardada en el Administrador de credenciales de Windows."),
            (true, false) => ui::warn(p, "Clave guardada, pero no se pudo cerrar su registro de auditoría."),
            (false, _) => ui::warn(p, "La clave era válida, pero no se pudo guardar en el almacén de claves de Windows."),
        }
        return Ok(());
    }
    ui::info(p, "No se guardó ninguna clave.");
    Ok(())
}
