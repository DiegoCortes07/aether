//! Host-side client for verifying provider authentication on paired Linux VMs and guiding
//! zero-leak interactive sign-ins (`agent_auth_status`, `agent_auth_start`, `agent_auth_poll`,
//! `agent_auth_input`, `agent_auth_cancel`).
//!
//! Security invariants:
//! - Validated OAuth/device URLs are verified against `aether_run::auth::valid_auth_url` on the
//!   PC as well as on the node, and are emitted only ephemerally to screen — never persisted with
//!   query/fragment parameters into chat history or SQLite.
//! - User-supplied verification codes / callback URLs travel in `AuthSecret`, are zeroized after
//!   SSH delivery, and never enter chat logs, SQLite, or model context.

use super::Io;
use crate::{
    aether::{
        compute::{
            continuity, controller, equipos,
            machines::{self, Machine, Role},
            store::Store,
            vitals,
        },
        ConfirmPart,
    },
    assistant::{clean, redact},
};
use aether_run::{
    agent::{profile_name, PROFILE_GENTLE_SHELL, PROFILE_OPENCODE},
    auth::{
        valid_auth_url, valid_provider_id, valid_session_id, AuthPollResponse, AuthPromptKind,
        AuthProviderStatus, AuthSessionState, AuthState, AuthStatusResponse,
        AUTH_LOGIN_CAPABILITY, AUTH_STATUS_CAPABILITY, DEFAULT_AUTH_TTL_SECS,
        MAX_AUTH_INPUT_BYTES, MAX_AUTH_TTL_SECS, MIN_AUTH_TTL_SECS,
    },
};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fmt,
    sync::{
        atomic::{compiler_fence, Ordering},
        Mutex, PoisonError,
    },
};

#[cfg(test)]
mod tests;

/// Audit / background-process kind for guided VM provider login sessions.
pub(in crate::aether) const AUDIT: &str = "aether_cloud_auth";

fn wipe_string(s: &mut String) {
    // SAFETY: Overwriting initialized bytes of a UTF-8 `String` with zeroes preserves valid UTF-8
    // and we immediately clear the vector afterward so no stale length remains.
    unsafe {
        let bytes = s.as_mut_vec();
        for b in bytes.iter_mut() {
            std::ptr::write_volatile(b, 0);
        }
        compiler_fence(Ordering::SeqCst);
        bytes.clear();
    }
}

/// Sensitive user-submitted verification code, callback URL, or login choice.
/// Deliberately implements neither `Clone` nor `Display`, redacts `Debug`, and zeroizes on drop.
pub(in crate::aether) struct AuthSecret {
    raw: String,
}

impl AuthSecret {
    pub(in crate::aether) fn new(raw: String) -> Self {
        Self { raw }
    }

    pub(in crate::aether) fn from_str_trimmed(raw: &str) -> Self {
        Self {
            raw: raw.trim().to_owned(),
        }
    }

    #[allow(dead_code)]
    pub(in crate::aether) fn is_empty(&self) -> bool {
        self.raw.is_empty()
    }

    pub(in crate::aether) fn as_str(&self) -> &str {
        &self.raw
    }

    pub(in crate::aether) fn wipe(&mut self) {
        wipe_string(&mut self.raw);
    }
}

impl Drop for AuthSecret {
    fn drop(&mut self) {
        self.wipe();
    }
}

impl fmt::Debug for AuthSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AuthSecret([redacted])")
    }
}

/// Confirmation-card plan for launching a guided remote login session on one paired VM account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::aether) struct AuthStartPlan {
    pub machine: String,
    pub host: String,
    pub user: String,
    pub profile: &'static str,
    pub provider: Option<String>,
    pub session_id: String,
    pub ttl_s: u64,
    pub spending_warning: bool,
}

impl AuthStartPlan {
    pub(in crate::aether) fn summary(&self) -> String {
        let who = profile_name(self.profile).unwrap_or(self.profile);
        match self.provider.as_deref() {
            Some(provider) => {
                format!("iniciar sesión guiada de {who} ({provider}) en tu máquina «{}»", self.machine)
            }
            None => format!("iniciar sesión guiada de {who} en tu máquina «{}»", self.machine),
        }
    }

    pub(in crate::aether) fn details(&self) -> String {
        let who = profile_name(self.profile).unwrap_or(self.profile);
        let mins = (self.ttl_s / 60).max(1);
        let mut lines = vec![
            format!("Máquina: {} ({}@{})", self.machine, self.user, self.host),
            format!("Proveedor: {who}"),
        ];
        if let Some(provider) = self.provider.as_deref() {
            lines.push(format!("Subproveedor: {provider}"));
        }
        lines.push(format!("Tiempo límite de la sesión de login: {mins} min"));
        if self.spending_warning {
            lines.push(
                "Aviso de política sin gasto directo: inicia sesión con OAuth o suscripción; evita API keys de pago por uso."
                    .into(),
            );
        }
        lines.join("\n")
    }

    pub(in crate::aether) fn parts(&self) -> Vec<ConfirmPart> {
        let who = profile_name(self.profile).unwrap_or(self.profile);
        let mins = (self.ttl_s / 60).max(1);
        let mut parts = vec![
            ConfirmPart::action(self.summary()),
            ConfirmPart::data("Máquina y cuenta", format!("{} ({}@{})", self.machine, self.user, self.host)),
            ConfirmPart::data("Agente", who),
        ];
        if let Some(provider) = self.provider.as_deref() {
            parts.push(ConfirmPart::data("Subproveedor", provider));
        }
        parts.push(ConfirmPart::data("Tiempo límite", format!("{mins} min")));
        if self.spending_warning {
            parts.push(ConfirmPart::data(
                "Política de gasto",
                "Usa OAuth o suscripción (no pegues claves de API con cobro por uso).",
            ));
        }
        parts
    }

    pub(in crate::aether) fn consequences(&self) -> Vec<&'static str> {
        let mut out = vec![
            "Ejecuta solo el comando oficial de inicio de sesión del proveedor en tu máquina virtual.",
            "Sigue en segundo plano: te mostraré el enlace o código para acceder y verificaré que el proveedor quede listo.",
            "Los códigos o URLs de callback que pegues se envían directo a la VM por SSH sin guardarse en el historial ni enviarse al modelo.",
        ];
        if self.spending_warning {
            out.push("Política sin gasto directo: usa OAuth o suscripción y evita API keys de pago por uso.");
        }
        out
    }

    pub(in crate::aether) fn target_lock(&self) -> String {
        format!("nube-auth:{}", self.machine)
    }
}

/// Live provider authentication status report for one paired VM agent account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::aether) struct MachineAuthReport {
    pub machine: String,
    pub user: String,
    pub supported: bool,
    pub reachable: bool,
    pub error: Option<String>,
    pub providers: Vec<AuthProviderStatus>,
}

/// Snapshot of an active guided login session owned by a chat conversation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::aether) struct ActiveAuthSnapshot {
    pub machine: String,
    pub profile: &'static str,
    pub session_id: String,
    pub state: AuthSessionState,
    pub prompt_kind: Option<AuthPromptKind>,
    #[allow(dead_code)]
    pub prompt: Option<String>,
}

/// In-memory per-conversation registry of live remote guided auth sessions.
#[derive(Default)]
pub(in crate::aether) struct ActiveAuthSessions {
    sessions: Mutex<HashMap<Option<String>, ActiveAuthSnapshot>>,
}

impl ActiveAuthSessions {
    pub(in crate::aether) fn register(
        &self,
        conversation: Option<String>,
        snapshot: ActiveAuthSnapshot,
    ) {
        let mut guard = self.sessions.lock().unwrap_or_else(PoisonError::into_inner);
        guard.insert(conversation, snapshot);
    }

    pub(in crate::aether) fn update(
        &self,
        conversation: &Option<String>,
        session_id: &str,
        state: AuthSessionState,
        prompt_kind: Option<AuthPromptKind>,
        prompt: Option<String>,
    ) {
        let mut guard = self.sessions.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(entry) = guard.get_mut(conversation) {
            if entry.session_id == session_id {
                entry.state = state;
                entry.prompt_kind = prompt_kind;
                entry.prompt = prompt;
            }
        }
    }

    pub(in crate::aether) fn get(&self, conversation: &Option<String>) -> Option<ActiveAuthSnapshot> {
        let guard = self.sessions.lock().unwrap_or_else(PoisonError::into_inner);
        guard.get(conversation).cloned()
    }

    pub(in crate::aether) fn awaiting_input(
        &self,
        conversation: &Option<String>,
    ) -> Option<ActiveAuthSnapshot> {
        let guard = self.sessions.lock().unwrap_or_else(PoisonError::into_inner);
        guard
            .get(conversation)
            .filter(|snap| snap.state == AuthSessionState::AwaitingCode)
            .cloned()
    }

    pub(in crate::aether) fn clear(
        &self,
        conversation: &Option<String>,
        session_id: Option<&str>,
    ) -> Option<ActiveAuthSnapshot> {
        let mut guard = self.sessions.lock().unwrap_or_else(PoisonError::into_inner);
        let matches = match (guard.get(conversation), session_id) {
            (Some(entry), Some(id)) => entry.session_id == id,
            (Some(_), None) => true,
            (None, _) => false,
        };
        if matches {
            guard.remove(conversation)
        } else {
            None
        }
    }

    pub(in crate::aether) fn forget(&self, conversation: &Option<String>) -> Option<ActiveAuthSnapshot> {
        let mut guard = self.sessions.lock().unwrap_or_else(PoisonError::into_inner);
        guard.remove(conversation)
    }
}

/// How an incoming chat message should be handled while a guided VM login session is awaiting input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::aether) enum InterceptKind {
    Cancel,
    Code,
    PassThrough,
}

fn is_cancel_phrase(trimmed: &str) -> bool {
    let lower = trimmed.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "cancelar"
            | "cancel"
            | "salir"
            | "abortar"
            | "abort"
            | "detener"
            | "parar"
            | "cancelar login"
            | "cancelar autenticacion"
            | "cancelar autenticación"
            | "cancelar sesion"
            | "cancelar sesión"
    )
}

fn looks_like_device_code(s: &str) -> bool {
    let Some((left, right)) = s.split_once('-') else {
        return false;
    };
    (4..=5).contains(&left.len())
        && (4..=5).contains(&right.len())
        && left.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        && right.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

/// Classifies raw chat input while a guided VM login session is in `AwaitingCode`, distinguishing
/// verification codes / callback URLs / cancel phrases from ordinary user questions so codes never
/// leak to chat history or the LLM while normal questions pass through safely.
pub(in crate::aether) fn classify_chat_intercept(
    raw: &str,
    prompt_kind: Option<AuthPromptKind>,
) -> InterceptKind {
    let trimmed = raw.trim();
    if trimmed.contains('\n') || trimmed.contains('\r') || trimmed.len() > MAX_AUTH_INPUT_BYTES {
        return InterceptKind::PassThrough;
    }
    if trimmed.is_empty() {
        return if prompt_kind == Some(AuthPromptKind::Enter) {
            InterceptKind::Code
        } else {
            InterceptKind::PassThrough
        };
    }
    if trimmed.starts_with('/') {
        return InterceptKind::PassThrough;
    }
    if is_cancel_phrase(trimmed) {
        return InterceptKind::Cancel;
    }
    if prompt_kind == Some(AuthPromptKind::Enter) {
        let lower = trimmed.to_ascii_lowercase();
        if matches!(lower.as_str(), "enter" | "continuar" | "listo" | "ok" | "si" | "sí") {
            return InterceptKind::Code;
        }
    }
    if (trimmed.starts_with("http://") || trimmed.starts_with("https://"))
        && !trimmed.chars().any(char::is_whitespace)
    {
        return InterceptKind::Code;
    }
    if trimmed.contains('?') || trimmed.contains('¿') || trimmed.chars().any(char::is_whitespace) {
        return InterceptKind::PassThrough;
    }
    if prompt_kind == Some(AuthPromptKind::Choice) {
        if (1..=32).contains(&trimmed.len())
            && trimmed.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        {
            return InterceptKind::Code;
        }
        return InterceptKind::PassThrough;
    }
    if trimmed.starts_with("4/") && trimmed.len() >= 10 && trimmed.bytes().all(|b| (0x21..=0x7e).contains(&b)) {
        return InterceptKind::Code;
    }
    if let Some((left, right)) = trimmed.split_once('#') {
        if !left.is_empty()
            && !right.is_empty()
            && trimmed.len() >= 12
            && trimmed.bytes().all(|b| (0x21..=0x7e).contains(&b))
        {
            return InterceptKind::Code;
        }
    }
    if looks_like_device_code(trimmed) {
        return InterceptKind::Code;
    }
    if prompt_kind == Some(AuthPromptKind::Code)
        && (4..=10).contains(&trimmed.len())
        && trimmed.bytes().all(|b| b.is_ascii_digit())
    {
        return InterceptKind::Code;
    }
    if trimmed.len() >= 8 && trimmed.bytes().all(|b| (0x21..=0x7e).contains(&b)) {
        let has_digit = trimmed.bytes().any(|b| b.is_ascii_digit());
        let has_upper = trimmed.bytes().any(|b| b.is_ascii_uppercase());
        let has_lower = trimmed.bytes().any(|b| b.is_ascii_lowercase());
        let has_sep = trimmed
            .bytes()
            .any(|b| matches!(b, b'_' | b'-' | b'.' | b'/' | b'#' | b'=' | b'+'));
        if has_digit || (has_upper && has_lower) || (has_sep && trimmed.len() >= 12) {
            return InterceptKind::Code;
        }
    }
    InterceptKind::PassThrough
}

fn normalize_profile(raw: &str) -> Result<&'static str, String> {
    let cleaned = raw.trim().to_lowercase().replace([' ', '_'], "-");
    continuity::agent_id(&cleaned).ok_or_else(|| {
        "en la nube se admiten codex, claude, antigravity (agy), gentle-shell y opencode; indica uno de ellos".into()
    })
}

fn legacy_upgrade_message(machine: &str) -> String {
    format!(
        "El programa aether-node en «{machine}» es anterior a la verificación y login guiado de proveedores. Ejecuta cloud_machine(action=\"prepare\", machine=\"{machine}\") para actualizar aether-node en la VM y volver a comprobar."
    )
}

fn unreachable_message(machine: &str, why: String) -> String {
    if why.contains("SSH key refused") {
        return format!(
            "«{machine}» no reconoce la clave SSH de este Aether: ejecuta otra vez el instalador o usa cloud_machine(action=\"prepare\", machine=\"{machine}\")."
        );
    }
    if super::unreachable(&why) {
        return format!(
            "«{machine}» no responde (la VM puede estar apagada o cambió de IP). Enciéndela o usa cloud_machine(action=\"prepare\", machine=\"{machine}\")."
        );
    }
    why
}

fn select_agent_machines(db: &Store, machine_filter: Option<&str>) -> Result<Vec<Machine>, String> {
    let all: Vec<Machine> = machines::list(&db.conn)?
        .into_iter()
        .filter(|m| m.state != "removed")
        .collect();
    if all.is_empty() {
        return Err(format!(
            "Todavía no hay ninguna máquina virtual vinculada. {} para conectar o preparar una.",
            super::PREPARE
        ));
    }
    let filter = machine_filter.map(str::trim).filter(|s| !s.is_empty());
    let gce_names = vitals::named(db, &all);
    let mut agent_machines = Vec::new();
    let mut matched = Vec::new();
    for m in &all {
        if machines::role(&db.conn, &m.id)? != Some(Role::Agent) {
            continue;
        }
        agent_machines.push(m.id.clone());
        let matches = match filter {
            None => true,
            Some(wanted) => {
                let id_match = m
                    .id
                    .strip_prefix(wanted)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'));
                let gce_match = gce_names.iter().any(|(vm_name, accounts)| {
                    vm_name.eq_ignore_ascii_case(wanted) && accounts.iter().any(|a| a.id == m.id)
                });
                id_match || gce_match
            }
        };
        if matches {
            matched.push(m.clone());
        }
    }
    if agent_machines.is_empty() {
        return Err(format!(
            "No hay ninguna cuenta de agentes registrada en tus máquinas virtuales. {} para añadir una.",
            super::PREPARE
        ));
    }
    if matched.is_empty() {
        let wanted = filter.map(|s| clean(s, 40)).unwrap_or_default();
        return Err(format!(
            "No encontré ninguna cuenta de agentes que coincida con «{wanted}». Disponibles: {}.",
            agent_machines.join(", ")
        ));
    }
    Ok(matched)
}

fn hello_caps_readonly(db: &Store, machine: &Machine, io: &Io<'_>) -> Result<Vec<String>, String> {
    let hello = (io.request)(&db.dir, machine, &json!({"op": "hello", "v": 1, "rid": 1}))?;
    let _state = equipos::check_hello(&hello, 1, &machine.id)?;
    let caps = hello["result"]["caps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    Ok(caps)
}

fn extract_node_result<'a>(reply: &'a Value, expected_rid: u64) -> Result<&'a Value, String> {
    if reply.get("rid").and_then(Value::as_u64) != Some(expected_rid) {
        return Err("rid inesperado; resultado remoto desconocido.".into());
    }
    if let Some((reason, explanation)) = controller::denial(reply) {
        return Err(format!("denied/{reason}: {explanation}"));
    }
    if reply.get("ok").and_then(Value::as_bool) != Some(true) {
        let reason = reply["error"]["reason"]
            .as_str()
            .unwrap_or("solicitud rechazada por el nodo");
        return Err(format!("el nodo rechazó la solicitud ({}).", clean(reason, 120)));
    }
    reply
        .get("result")
        .ok_or_else(|| "el nodo devolvió una respuesta sin result.".into())
}

fn sanitize_poll_response(poll: &mut AuthPollResponse) {
    if poll.state.is_terminal() {
        poll.url = None;
        poll.user_code = None;
    } else if let Some(url) = poll.url.as_deref() {
        if !valid_auth_url(&poll.profile, url) {
            poll.url = None;
        }
    }
    if let Some(code) = poll.user_code.as_mut() {
        let sanitized = clean(code, 32);
        if sanitized.is_empty() {
            poll.user_code = None;
        } else {
            *code = sanitized;
        }
    }
    if let Some(prompt) = poll.prompt.as_mut() {
        let sanitized = redact(prompt);
        if sanitized.trim().is_empty() {
            poll.prompt = None;
        } else {
            *prompt = sanitized;
        }
    }
    if let Some(detail) = poll.detail.as_mut() {
        let sanitized = clean(detail, 300);
        if sanitized.is_empty() {
            poll.detail = None;
        } else {
            *detail = sanitized;
        }
    }
    if !poll.output.is_empty() {
        poll.output = redact(&poll.output);
    }
    if let Some(v) = poll.verification.as_mut() {
        v.reason_code = clean(&v.reason_code, 64);
        v.detail = v
            .detail
            .as_deref()
            .map(|d| clean(d, 300))
            .filter(|d| !d.is_empty());
    }
}

/// Checks real authentication status for all 5 providers (or one filtered `profile_filter`) across
/// matching paired VM agent accounts. Works in both read-only and writable store modes.
pub(in crate::aether::compute) fn check_providers(
    db: &mut Store,
    machine_filter: Option<&str>,
    profile_filter: Option<&str>,
    io: &Io<'_>,
) -> Result<Vec<MachineAuthReport>, String> {
    let writable = db.writable().is_ok();
    if writable {
        machines::initialize(&db.conn)?;
    }
    let wanted_profile = profile_filter
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(normalize_profile)
        .transpose()?;
    let candidates = select_agent_machines(db, machine_filter)?;
    let mut reports = Vec::with_capacity(candidates.len());
    let mut silent_hosts: Vec<(String, u16)> = Vec::new();

    for machine in candidates {
        if machine.state == "blocked" {
            reports.push(MachineAuthReport {
                machine: machine.id.clone(),
                user: machine.user.clone(),
                supported: false,
                reachable: false,
                error: Some(format!(
                    "«{}» quedó bloqueada porque cambió la huella SSH del servidor. Revisa la identidad o {}.",
                    machine.id,
                    super::AGAIN
                )),
                providers: Vec::new(),
            });
            continue;
        }
        let place = (machine.host.clone(), machine.port);
        if silent_hosts.contains(&place) {
            reports.push(MachineAuthReport {
                machine: machine.id.clone(),
                user: machine.user.clone(),
                supported: false,
                reachable: false,
                error: Some(unreachable_message(
                    &machine.id,
                    "remote outcome unknown: VM unreachable".into(),
                )),
                providers: Vec::new(),
            });
            continue;
        }

        let (active_machine, caps) = if writable {
            match equipos::check(db, &machine, (io.now)(), io.request) {
                Ok(checked) => (checked.machine, checked.caps),
                Err(why) => {
                    if super::unreachable(&why) {
                        silent_hosts.push(place);
                    }
                    reports.push(MachineAuthReport {
                        machine: machine.id.clone(),
                        user: machine.user.clone(),
                        supported: false,
                        reachable: false,
                        error: Some(unreachable_message(&machine.id, why)),
                        providers: Vec::new(),
                    });
                    continue;
                }
            }
        } else {
            match hello_caps_readonly(db, &machine, io) {
                Ok(caps) => (machine.clone(), caps),
                Err(why) => {
                    if super::unreachable(&why) {
                        silent_hosts.push(place);
                    }
                    reports.push(MachineAuthReport {
                        machine: machine.id.clone(),
                        user: machine.user.clone(),
                        supported: false,
                        reachable: false,
                        error: Some(unreachable_message(&machine.id, why)),
                        providers: Vec::new(),
                    });
                    continue;
                }
            }
        };

        if !caps.iter().any(|c| c == AUTH_STATUS_CAPABILITY) {
            reports.push(MachineAuthReport {
                machine: active_machine.id,
                user: active_machine.user,
                supported: false,
                reachable: true,
                error: Some(legacy_upgrade_message(&machine.id)),
                providers: Vec::new(),
            });
            continue;
        }

        const RID: u64 = 3;
        let mut req = json!({"op": AUTH_STATUS_CAPABILITY, "v": 1, "rid": RID});
        if let Some(profile) = wanted_profile {
            req["profile"] = json!(profile);
        }
        let reply = match (io.request)(&db.dir, &active_machine, &req) {
            Ok(reply) => reply,
            Err(why) => {
                if super::unreachable(&why) {
                    silent_hosts.push(place);
                }
                reports.push(MachineAuthReport {
                    machine: active_machine.id,
                    user: active_machine.user,
                    supported: true,
                    reachable: false,
                    error: Some(unreachable_message(&machine.id, why)),
                    providers: Vec::new(),
                });
                continue;
            }
        };

        let result = match extract_node_result(&reply, RID) {
            Ok(result) => result,
            Err(why) => {
                reports.push(MachineAuthReport {
                    machine: active_machine.id,
                    user: active_machine.user,
                    supported: true,
                    reachable: true,
                    error: Some(why),
                    providers: Vec::new(),
                });
                continue;
            }
        };

        let mut parsed: AuthStatusResponse = match serde_json::from_value(result.clone()) {
            Ok(parsed) => parsed,
            Err(_) => {
                reports.push(MachineAuthReport {
                    machine: active_machine.id,
                    user: active_machine.user,
                    supported: true,
                    reachable: true,
                    error: Some("el nodo devolvió un informe de autenticación con formato no válido.".into()),
                    providers: Vec::new(),
                });
                continue;
            }
        };
        if parsed.machine != active_machine.id {
            reports.push(MachineAuthReport {
                machine: active_machine.id,
                user: active_machine.user,
                supported: true,
                reachable: true,
                error: Some("el nodo respondió con un alias de máquina distinto al esperado.".into()),
                providers: Vec::new(),
            });
            continue;
        }
        for provider in &mut parsed.providers {
            provider.reason_code = clean(&provider.reason_code, 64);
            provider.detail = provider
                .detail
                .as_deref()
                .map(|d| clean(d, 300))
                .filter(|d| !d.is_empty());
        }
        if writable {
            let _ = machines::record_auth_status(&db.conn, &active_machine.id, &parsed.providers);
        }
        reports.push(MachineAuthReport {
            machine: active_machine.id,
            user: active_machine.user,
            supported: true,
            reachable: true,
            error: None,
            providers: parsed.providers,
        });
    }
    Ok(reports)
}

fn state_label_long(state: AuthState, reason_code: &str) -> &'static str {
    match state {
        AuthState::Ready if reason_code == "provider_key_present_unverified_live" => {
            "clave presente (sin verificación en vivo)"
        }
        AuthState::Ready => "listo",
        AuthState::NeedsLogin => "sin sesión",
        AuthState::Expired => "sesión caducada",
        AuthState::Unconfigured => "no configurado en la política",
        AuthState::MissingBinary => "CLI no instalada",
        AuthState::VersionMismatch => "versión incompatible",
        AuthState::HeadlessEnvBlocked => "bloqueado por entorno sin escritorio (keyring/D-Bus)",
        AuthState::ProbeTimeout => "tiempo de espera agotado al comprobar",
        AuthState::Error => "error al comprobar",
        AuthState::Unknown => "estado desconocido",
    }
}

fn state_label_short(state: AuthState, reason_code: &str) -> &'static str {
    match state {
        AuthState::Ready if reason_code == "provider_key_present_unverified_live" => "clave local",
        AuthState::Ready => "listo",
        AuthState::NeedsLogin => "sin sesión",
        AuthState::Expired => "caducada",
        AuthState::Unconfigured => "sin configurar",
        AuthState::MissingBinary => "sin CLI",
        AuthState::VersionMismatch => "versión incompatible",
        AuthState::HeadlessEnvBlocked => "bloqueado (headless)",
        AuthState::ProbeTimeout => "timeout",
        AuthState::Error => "error",
        AuthState::Unknown => "desconocido",
    }
}

/// Renders a clear Spanish summary of live provider auth reports across one or more VM accounts.
pub(in crate::aether) fn format_status_report(reports: &[MachineAuthReport]) -> String {
    if reports.is_empty() {
        return "No hay máquinas de agentes para comprobar.".into();
    }
    let mut lines = Vec::new();
    let mut guided_pending: Vec<(&str, &str)> = Vec::new();

    for report in reports {
        lines.push(format!("VM «{}» (cuenta {}):", report.machine, report.user));
        if !report.reachable {
            let err = report
                .error
                .as_deref()
                .unwrap_or("la máquina no respondió por SSH.");
            lines.push(format!("  Sin conexión: {err}"));
            continue;
        }
        if !report.supported {
            let err = report
                .error
                .as_deref()
                .unwrap_or("esta versión de aether-node todavía no admite comprobar autenticación.");
            lines.push(format!("  {err}"));
            continue;
        }
        if let Some(err) = report.error.as_deref() {
            lines.push(format!("  Error al consultar proveedores: {err}"));
            continue;
        }
        if report.providers.is_empty() {
            lines.push("  El nodo no devolvió proveedores para el filtro indicado.".into());
            continue;
        }
        for p in &report.providers {
            let who = profile_name(&p.profile).unwrap_or(&p.profile);
            let label = state_label_long(p.state, &p.reason_code);
            let mut row = format!("  - {who}: {label}");
            if let Some(ver) = p.version.as_deref().map(|s| clean(s, 64)).filter(|s| !s.is_empty()) {
                row.push_str(&format!(" · {ver}"));
            }
            if let Some(model) = p.model.as_deref().map(|s| clean(s, 64)).filter(|s| !s.is_empty()) {
                row.push_str(&format!(" · modelo {model}"));
            }
            if let Some(detail) = p.detail.as_deref().map(|s| clean(s, 220)).filter(|s| !s.is_empty()) {
                row.push_str(&format!(" — {detail}"));
            }
            if p.state != AuthState::Ready && p.supports_guided_login {
                row.push_str(&format!(
                    " (login guiado disponible: cloud_machine action=\"auth_login\", agent=\"{}\", machine=\"{}\")",
                    p.profile, report.machine
                ));
                guided_pending.push((report.machine.as_str(), p.profile.as_str()));
            } else if p.state == AuthState::MissingBinary {
                row.push_str(
                    " (instala esta CLI en la VM y vuelve a ejecutar `aether-vm.sh` o `cloud_machine(action=\"prepare\")`; `auth_login` no instala binarios)",
                );
            } else if p.state == AuthState::Unconfigured {
                row.push_str(
                    " (instala o registra esta CLI en la VM y ejecuta `aether-vm.sh` o `cloud_machine(action=\"prepare\")` para añadirla a la política)",
                );
            }
            lines.push(row);
        }
    }

    if !guided_pending.is_empty() {
        lines.push(
            "Para autenticar un proveedor pendiente con mínimo esfuerzo, inicia el login guiado con cloud_machine(action=\"auth_login\", agent=\"<proveedor>\", machine=\"<máquina>\")."
                .into(),
        );
    }
    lines.join("\n")
}

/// Compact one-line summary of cached provider auth states for `cloud_machine(action="status")` overview.
pub(in crate::aether::compute) fn cached_summary_line(
    db: &Store,
    machine_id: &str,
) -> Option<String> {
    let cached = machines::auth_status(&db.conn, machine_id).ok()?;
    if cached.is_empty() {
        return None;
    }
    let items: Vec<String> = cached
        .iter()
        .map(|entry| {
            let who = profile_name(&entry.profile).unwrap_or(&entry.profile);
            format!("{who} {}", state_label_short(entry.state, &entry.reason_code))
        })
        .collect();
    Some(format!("Sesiones comprobadas: {}", items.join(", ")))
}

/// Non-blocking cached auth warning for the launch picker when the last check saw `profile`
/// needing login or expired on active VM accounts (zero SSH calls).
pub(in crate::aether::compute) fn cached_profile_warning(
    db: &Store,
    profile: &str,
) -> Option<String> {
    let canonical = normalize_profile(profile).ok()?;
    let active_agents: Vec<Machine> = machines::list(&db.conn)
        .ok()?
        .into_iter()
        .filter(|m| m.state == "active" && machines::role(&db.conn, &m.id).ok().flatten() == Some(Role::Agent))
        .collect();
    let mut warning: Option<(String, AuthState, String)> = None;
    for m in active_agents {
        let Ok(rows) = machines::auth_status(&db.conn, &m.id) else {
            continue;
        };
        if let Some(row) = rows.into_iter().find(|r| r.profile == canonical) {
            if row.state == AuthState::Ready {
                return None;
            }
            if matches!(
                row.state,
                AuthState::NeedsLogin
                    | AuthState::Expired
                    | AuthState::HeadlessEnvBlocked
                    | AuthState::MissingBinary
            ) && warning.is_none()
            {
                warning = Some((m.id, row.state, row.reason_code));
            }
        }
    }
    let (machine, state, reason_code) = warning?;
    let who = profile_name(canonical).unwrap_or(canonical);
    Some(format!(
        "Aviso: la última comprobación en «{machine}» indicó que {who} está {} . Puedes autenticarlo antes con cloud_machine(action=\"auth_login\", agent=\"{canonical}\", machine=\"{machine}\").",
        state_label_short(state, &reason_code)
    )
    .replace(" .", "."))
}

/// Validates target VM capability and builds an explicit confirmation plan for guided remote login.
/// Starts nothing on the VM until the user confirms the returned `AuthStartPlan`.
pub(in crate::aether::compute) fn prepare_login(
    db: &mut Store,
    machine_filter: Option<&str>,
    profile: &str,
    provider: Option<&str>,
    io: &Io<'_>,
) -> Result<AuthStartPlan, String> {
    db.writable()?;
    machines::initialize(&db.conn)?;
    let canonical = normalize_profile(profile)?;
    let mut normalized_provider = provider
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase());
    if let Some(p) = normalized_provider.as_deref() {
        if !valid_provider_id(p) {
            return Err(
                "el proveedor indicado no es válido; usa entre 1 y 64 caracteres ASCII en minúscula (letras, números, '.', '_' o '-')."
                    .into(),
            );
        }
    }

    let candidates = select_agent_machines(db, machine_filter)?;
    let active: Vec<Machine> = candidates
        .iter()
        .filter(|m| m.state == "active")
        .cloned()
        .collect();
    if active.is_empty() {
        if let Some(paused) = candidates.iter().find(|m| m.state == "paused") {
            return Err(format!(
                "«{0}» está en pausa; reanúdala con /equipos reanudar {0} antes de iniciar sesión en ella.",
                paused.id
            ));
        }
        if let Some(blocked) = candidates.iter().find(|m| m.state == "blocked") {
            return Err(format!(
                "«{}» quedó bloqueada por un cambio de huella SSH. Revisa la identidad o {}.",
                blocked.id,
                super::AGAIN
            ));
        }
        return Err("no hay ninguna cuenta de agentes activa disponible para iniciar sesión.".into());
    }

    let chosen = if active.len() == 1 {
        active.into_iter().next().unwrap()
    } else {
        let mut with_profile: Vec<Machine> = Vec::new();
        for m in &active {
            if machines::agents(&db.conn, &m.id)?.contains_key(canonical) {
                with_profile.push(m.clone());
            }
        }
        if with_profile.len() == 1 {
            with_profile.into_iter().next().unwrap()
        } else {
            let names: Vec<&str> = active.iter().map(|m| m.id.as_str()).collect();
            return Err(format!(
                "hay varias cuentas de agentes disponibles ({}); indica cuál usar en el campo machine.",
                names.join(", ")
            ));
        }
    };

    let checked = equipos::check(db, &chosen, (io.now)(), io.request)
        .map_err(|why| unreachable_message(&chosen.id, why))?;
    if !checked.caps.iter().any(|c| c == AUTH_LOGIN_CAPABILITY) {
        return Err(legacy_upgrade_message(&checked.machine.id));
    }

    if canonical == PROFILE_OPENCODE && normalized_provider.is_none() {
        if let Some(inferred) = checked
            .agents
            .get(PROFILE_OPENCODE)
            .and_then(|a| a.model.split_once('/').map(|(p, _)| p.to_ascii_lowercase()))
            .filter(|p| valid_provider_id(p))
        {
            normalized_provider = Some(inferred);
        }
    }

    let session_id = uuid::Uuid::new_v4().simple().to_string();
    let spending_warning = matches!(canonical, PROFILE_OPENCODE | PROFILE_GENTLE_SHELL);
    Ok(AuthStartPlan {
        machine: checked.machine.id,
        host: checked.machine.host,
        user: checked.machine.user,
        profile: canonical,
        provider: normalized_provider,
        session_id,
        ttl_s: DEFAULT_AUTH_TTL_SECS,
        spending_warning,
    })
}

/// Starts a confirmed guided login session on the VM (`agent_auth_start`).
pub(in crate::aether::compute) fn start_session(
    db: &Store,
    plan: &AuthStartPlan,
    io: &Io<'_>,
) -> Result<AuthPollResponse, String> {
    if !valid_session_id(&plan.session_id) {
        return Err("identificador de sesión de autenticación inválido.".into());
    }
    let machine = machines::get(&db.conn, &plan.machine)?
        .ok_or_else(|| format!("la cuenta «{}» ya no está registrada.", plan.machine))?;
    if machine.state != "active" || machine.host != plan.host || machine.user != plan.user {
        return Err(
            "la máquina o la cuenta cambió desde la tarjeta de confirmación; no se inició sesión. Pídelo otra vez."
                .into(),
        );
    }
    let ttl_s = plan.ttl_s.clamp(MIN_AUTH_TTL_SECS, MAX_AUTH_TTL_SECS);
    let mut body = json!({
        "op": "agent_auth_start",
        "v": 1,
        "rid": 1,
        "profile": plan.profile,
        "session_id": plan.session_id,
        "ttl_s": ttl_s,
    });
    if let Some(provider) = plan.provider.as_deref() {
        body["provider"] = json!(provider);
    }
    let reply = (io.request)(&db.dir, &machine, &body)
        .map_err(|why| unreachable_message(&machine.id, why))?;
    let result = extract_node_result(&reply, 1)?;
    let mut parsed: AuthPollResponse = serde_json::from_value(result.clone())
        .map_err(|_| "el nodo devolvió un estado de login con formato no válido.".to_owned())?;
    if parsed.session_id != plan.session_id || parsed.profile != plan.profile {
        return Err("el nodo respondió con otra sesión o perfil de autenticación.".into());
    }
    sanitize_poll_response(&mut parsed);
    if let Some(verification) = parsed.verification.as_ref() {
        if db.writable().is_ok() {
            let _ = machines::record_auth_status(&db.conn, &machine.id, std::slice::from_ref(verification));
        }
    }
    Ok(parsed)
}

/// Polls an active guided login session (`agent_auth_poll`), re-validating any outbound URL
/// against `valid_auth_url` and persisting post-exit verification into SQLite when writable.
pub(in crate::aether::compute) fn poll_session(
    db: &Store,
    machine_id: &str,
    session_id: &str,
    after: u64,
    io: &Io<'_>,
) -> Result<AuthPollResponse, String> {
    if !valid_session_id(session_id) {
        return Err("identificador de sesión de autenticación inválido.".into());
    }
    let machine = machines::get(&db.conn, machine_id)?
        .ok_or_else(|| format!("la cuenta «{machine_id}» ya no está registrada."))?;
    let body = json!({
        "op": "agent_auth_poll",
        "v": 1,
        "rid": 1,
        "session_id": session_id,
        "after": after,
    });
    let reply = (io.request)(&db.dir, &machine, &body)
        .map_err(|why| unreachable_message(&machine.id, why))?;
    let result = extract_node_result(&reply, 1)?;
    let mut parsed: AuthPollResponse = serde_json::from_value(result.clone())
        .map_err(|_| "el nodo devolvió una respuesta de poll de login no válida.".to_owned())?;
    if parsed.session_id != session_id {
        return Err("el nodo respondió sobre otra sesión de autenticación.".into());
    }
    sanitize_poll_response(&mut parsed);
    if let Some(verification) = parsed.verification.as_ref() {
        if db.writable().is_ok() {
            let _ = machines::record_auth_status(&db.conn, &machine.id, std::slice::from_ref(verification));
        }
    }
    Ok(parsed)
}

/// Delivers one single-line verification code, callback URL, or prompt response directly to the
/// VM auth PTY (`agent_auth_input`), zeroizing the secret and request string immediately afterward.
pub(in crate::aether::compute) fn send_input(
    db: &Store,
    machine_id: &str,
    session_id: &str,
    mut secret: AuthSecret,
    io: &Io<'_>,
) -> Result<AuthSessionState, String> {
    if !valid_session_id(session_id) {
        secret.wipe();
        return Err("identificador de sesión de autenticación inválido.".into());
    }
    let raw = secret.as_str();
    if raw.len() > MAX_AUTH_INPUT_BYTES || raw.contains(['\0', '\r', '\n']) {
        secret.wipe();
        return Err(format!(
            "la entrada debe ser de una sola línea y ocupar como máximo {MAX_AUTH_INPUT_BYTES} bytes."
        ));
    }
    let machine = match machines::get(&db.conn, machine_id) {
        Ok(Some(machine)) => machine,
        Ok(None) => {
            secret.wipe();
            return Err(format!("la cuenta «{machine_id}» ya no está registrada."));
        }
        Err(err) => {
            secret.wipe();
            return Err(err);
        }
    };
    let mut body = json!({
        "op": "agent_auth_input",
        "v": 1,
        "rid": 1,
        "session_id": session_id,
        "input": secret.as_str(),
    });
    let reply = (io.request)(&db.dir, &machine, &body);
    secret.wipe();
    if let Some(Value::String(s)) = body.as_object_mut().and_then(|map| map.get_mut("input")) {
        wipe_string(s);
    }
    let reply = reply.map_err(|why| unreachable_message(&machine.id, why))?;
    let result = extract_node_result(&reply, 1)?;
    if result.get("session_id").and_then(Value::as_str) != Some(session_id) {
        return Err("el nodo confirmó otra sesión de autenticación.".into());
    }
    if result.get("accepted").and_then(Value::as_bool) != Some(true) {
        return Err("el nodo no aceptó la entrada de autenticación.".into());
    }
    let state = result
        .get("state")
        .and_then(|v| serde_json::from_value::<AuthSessionState>(v.clone()).ok())
        .unwrap_or(AuthSessionState::Completing);
    Ok(state)
}

/// Cancels an active guided login session on the VM (`agent_auth_cancel`). Idempotent.
pub(in crate::aether::compute) fn cancel_session(
    db: &Store,
    machine_id: &str,
    session_id: &str,
    io: &Io<'_>,
) -> Result<(), String> {
    if !valid_session_id(session_id) {
        return Err("identificador de sesión de autenticación inválido.".into());
    }
    let machine = machines::get(&db.conn, machine_id)?
        .ok_or_else(|| format!("la cuenta «{machine_id}» ya no está registrada."))?;
    let body = json!({
        "op": "agent_auth_cancel",
        "v": 1,
        "rid": 1,
        "session_id": session_id,
    });
    let reply = (io.request)(&db.dir, &machine, &body)
        .map_err(|why| unreachable_message(&machine.id, why))?;
    let _result = extract_node_result(&reply, 1)?;
    Ok(())
}

fn safe_url_origin(url: &str) -> String {
    let end = url.find(['?', '#']).unwrap_or(url.len());
    clean(&url[..end], 160)
}

/// Formats actionable Spanish guidance for a poll update, returning
/// `(screen_text_with_url, safe_history_summary_without_url_query)`.
///
/// The validated clickable OAuth/device URL is preserved untouched ONLY in the ephemeral first
/// element so query parameters (`state`, `code_challenge`, etc.) and `user_code` never enter
/// persistent history.
pub(in crate::aether) fn format_poll_guidance(
    machine: &str,
    poll: &AuthPollResponse,
) -> Option<(String, String)> {
    let who = profile_name(&poll.profile).unwrap_or(&poll.profile);
    let valid_url = poll
        .url
        .as_deref()
        .filter(|u| valid_auth_url(&poll.profile, u));
    let safe_origin = valid_url.map(safe_url_origin);

    match poll.state {
        AuthSessionState::Starting | AuthSessionState::Completing => None,
        AuthSessionState::AwaitingBrowser => {
            if valid_url.is_none() && poll.user_code.is_none() {
                return None;
            }
            let mut screen = format!("Inicio de sesión de {who} en «{machine}»:");
            if let Some(url) = valid_url {
                screen.push_str(&format!("\n1. Abre este enlace en tu navegador:\n{url}"));
            }
            if let Some(code) = poll.user_code.as_deref() {
                screen.push_str(&format!("\n2. Introduce este código cuando te lo pida: {code}"));
            }
            screen.push_str(
                "\nCuando completes el acceso en el navegador, verificaré la sesión automáticamente. Para cancelar escribe «cancelar».",
            );
            let origin_note = safe_origin
                .map(|o| format!(" ({o})"))
                .unwrap_or_default();
            let history = format!(
                "Inicio de sesión de {who} en «{machine}»: esperando confirmación en el navegador{origin_note}."
            );
            Some((screen, history))
        }
        AuthSessionState::AwaitingCode => {
            let mut screen = format!("Inicio de sesión de {who} en «{machine}»:");
            if let Some(url) = valid_url {
                screen.push_str(&format!("\n1. Abre este enlace en tu navegador:\n{url}"));
            }
            if let Some(code) = poll.user_code.as_deref() {
                screen.push_str(&format!("\nCódigo mostrado: {code}"));
            }
            let step = match poll.prompt_kind {
                Some(AuthPromptKind::CallbackUrl) => {
                    "\n2. Pega aquí la URL de redirección (o usa /codigo). No se guardará en el historial ni se enviará al modelo."
                }
                Some(AuthPromptKind::Choice) => {
                    "\n2. Responde con el número u opción solicitada (o usa /codigo)."
                }
                Some(AuthPromptKind::Enter) => {
                    "\n2. Escribe «continuar» (o usa /codigo) para confirmar."
                }
                Some(AuthPromptKind::Code) | None => {
                    "\n2. Pega aquí el código de verificación que te dé el proveedor (o usa /codigo). No se guardará en el historial ni se enviará al modelo."
                }
            };
            screen.push_str(step);
            if let Some(prompt) = poll
                .prompt
                .as_deref()
                .map(|p| clean(p, 200))
                .filter(|p| !p.is_empty())
            {
                screen.push_str(&format!("\nMensaje de la CLI: «{prompt}»"));
            }
            screen.push_str("\nPara cancelar escribe «cancelar».");
            let origin_note = safe_origin
                .map(|o| format!(" ({o})"))
                .unwrap_or_default();
            let history = format!(
                "Inicio de sesión de {who} en «{machine}»: esperando código o confirmación del usuario{origin_note}."
            );
            Some((screen, history))
        }
        AuthSessionState::Succeeded => {
            let mut extra = String::new();
            if let Some(v) = poll.verification.as_ref() {
                if let Some(ver) = v.version.as_deref().map(|s| clean(s, 64)).filter(|s| !s.is_empty()) {
                    extra.push_str(&format!(" ({ver})"));
                }
                if let Some(detail) = v.detail.as_deref().map(|s| clean(s, 180)).filter(|s| !s.is_empty()) {
                    extra.push_str(&format!(" — {detail}"));
                }
            }
            let text = format!(
                "Sesión verificada: {who} quedó listo en «{machine}»{extra}. Ya puedes ejecutar misiones con él."
            );
            Some((text.clone(), text))
        }
        AuthSessionState::Failed => {
            let detail = poll
                .detail
                .as_deref()
                .or_else(|| poll.verification.as_ref().and_then(|v| v.detail.as_deref()))
                .map(|s| clean(s, 240))
                .filter(|s| !s.is_empty())
                .map(|s| format!(": {s}"))
                .unwrap_or_default();
            let code = poll
                .exit_code
                .map(|c| format!(" (código de salida: {c})"))
                .unwrap_or_default();
            let text = format!(
                "No se pudo completar el inicio de sesión de {who} en «{machine}»{detail}{code}. Vuelve a intentarlo o comprueba el estado con cloud_machine(action=\"auth_status\", machine=\"{machine}\")."
            );
            Some((text.clone(), text))
        }
        AuthSessionState::Cancelled => {
            let text = format!("Inicio de sesión de {who} en «{machine}» cancelado.");
            Some((text.clone(), text))
        }
        AuthSessionState::TimedOut => {
            let text = format!(
                "El inicio de sesión de {who} en «{machine}» agotó el tiempo de espera. Puedes iniciarlo de nuevo cuando quieras."
            );
            Some((text.clone(), text))
        }
    }
}
