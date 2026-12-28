//! Execution contract decoupled from the local process (Compute 3.1 seam).
//! Local execution is active; remote node delegation fails closed until
//! Compute 3.1 enables authenticated remote execution nodes.
use super::Executor;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ExecutionTarget {
    #[default]
    Local,
    RemoteNode {
        node_id: String,
        endpoint_ref: String,
    },
}

impl ExecutionTarget {
    pub fn is_local(&self) -> bool {
        matches!(self, Self::Local)
    }

    pub fn label(&self) -> String {
        match self {
            Self::Local => "local".to_owned(),
            Self::RemoteNode { node_id, .. } => format!("remoto:{node_id}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureClass {
    TransientInfra,
    ProviderUnavailable,
    QuotaExhausted,
    TaskTimeout,
    AuthOrPermission,
    CodeOrCheckFailure,
    InterruptedClean,
    Uncertain,
}

impl FailureClass {
    pub fn is_global_executor_fault(self) -> bool {
        matches!(self, Self::ProviderUnavailable | Self::QuotaExhausted)
    }

    pub fn classify_error(reason: &str, timed_out: bool, is_verify: bool) -> (FailureClass, bool) {
        if timed_out {
            return (FailureClass::TaskTimeout, false);
        }
        let lower = reason.to_lowercase();
        if [
            "permiso",
            "permission",
            "login",
            "bloque",
            "trust",
            "autorización",
            "autorizacion",
        ]
        .iter()
        .any(|k| lower.contains(k))
        {
            return (FailureClass::AuthOrPermission, lower.contains("login"));
        }
        if is_verify {
            return (FailureClass::CodeOrCheckFailure, false);
        }
        if [
            "cuota",
            "quota",
            "rate limit",
            "rate_limit",
            "usage limit",
            "429",
            "resource_exhausted",
        ]
        .iter()
        .any(|k| lower.contains(k))
        {
            return (FailureClass::QuotaExhausted, true);
        }
        if [
            "proveedor",
            "provider",
            "no disponible",
            "no se encontró",
            "no se encontro",
            "no se pudo iniciar",
            "api error",
        ]
        .iter()
        .any(|k| lower.contains(k))
        {
            return (FailureClass::ProviderUnavailable, true);
        }
        if [
            "timeout",
            "temporar",
            "connection reset",
            "broken pipe",
            "eof",
            "interrumpido",
            "503",
            "502",
        ]
        .iter()
        .any(|k| lower.contains(k))
        {
            return (FailureClass::TransientInfra, false);
        }
        (FailureClass::CodeOrCheckFailure, false)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetryBudget {
    pub max_transient: u32,
    pub max_timeout: u32,
    pub max_fixes: u32,
}

impl Default for RetryBudget {
    fn default() -> Self {
        Self {
            max_transient: 1,
            max_timeout: 1,
            max_fixes: 2,
        }
    }
}

#[allow(dead_code)]
pub(crate) struct StepRequest<'a> {
    pub approval_sha: &'a str,
    pub owner: &'a str,
    pub epoch: u64,
    pub target: &'a ExecutionTarget,
    pub executor: &'a Executor,
    pub cwd: &'a Path,
    pub brief: &'a str,
    pub resume: Option<&'a str>,
    pub images: Option<&'a [String; 2]>,
    pub read_only: bool,
    pub deadline_ms: u64,
}

#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StepReceipt {
    pub reply: String,
    pub target: ExecutionTarget,
    pub failure_class: Option<FailureClass>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StepFailure {
    pub class: FailureClass,
    pub detail: String,
    pub global_executor_fault: bool,
}

#[allow(dead_code)]
pub(crate) trait StepDriver: Send + Sync {
    fn execute(
        &self,
        req: &StepRequest<'_>,
        stop: &dyn Fn() -> bool,
        on_identity: &mut dyn FnMut(&str, &str) -> Result<(), String>,
    ) -> Result<StepReceipt, StepFailure>;
}

#[allow(dead_code)]
pub(crate) struct LocalStepDriver {
    pub turn: super::engine::Turn,
}

impl StepDriver for LocalStepDriver {
    fn execute(
        &self,
        req: &StepRequest<'_>,
        stop: &dyn Fn() -> bool,
        on_identity: &mut dyn FnMut(&str, &str) -> Result<(), String>,
    ) -> Result<StepReceipt, StepFailure> {
        if !req.target.is_local() {
            return Err(StepFailure {
                class: FailureClass::ProviderUnavailable,
                detail: "Compute 3.1: delegación a nodo remoto aún no habilitada; solo ejecución local disponible".into(),
                global_executor_fault: false,
            });
        }
        match (self.turn)(
            req.executor,
            req.cwd,
            req.brief,
            req.resume,
            req.images,
            req.read_only,
            req.deadline_ms,
            stop,
            on_identity,
        ) {
            Ok(reply) => Ok(StepReceipt {
                reply,
                target: ExecutionTarget::Local,
                failure_class: None,
            }),
            Err(detail) => {
                let (class, global_executor_fault) =
                    FailureClass::classify_error(&detail, false, false);
                Err(StepFailure {
                    class,
                    detail,
                    global_executor_fault,
                })
            }
        }
    }
}
