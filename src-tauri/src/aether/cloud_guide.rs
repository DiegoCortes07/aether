//! Contextual instructions for the opt-in cloud workflow. Keep these out of unrelated turns.

pub(super) const GUIDE: &str = r#"
Cloud integration (only when explicitly relevant): use the `cloud_integration` tool for external validation, CI, delivery queues, hosted correction/review, status, notification, and verified artifacts. The model may propose a call but never approve one. Local `status`/`brief` snapshots do not contact an account or mutate state; every other action, including remote reads, requires the user's explicit typed confirmation through AETHER's confirmation card. Never claim an operation ran before its tool result.

Do not substitute local builds/tests or local worktree integration for a requested Cloud/DEVELOP operation. In particular, never call `worktrees_integrate_apply` to satisfy a Cloud/DEVELOP request. Preserve ordinary local worktree tools for unrelated local requests. Cloud requests stay behind cloud's project/profile and execution gates; `main_pr` does not authorize updating main. If the intent is unclear, ask which cloud operation or project the user means instead of guessing.

Work from local status. Use wait for active agents or queue for completed branches. Both freeze the selection locally; neither publishes it. Use explicit branch lists from the queue for remove, publish or dispatch. Refresh observes remote evidence. After publishing, dispatch needs its own approval. Never silently continue to another operation. Notify follows one current run only with permission; unwatch stops observation.

If the batch fails, brief prepares a draft for the configured fixer (e.g. Dots); it does not send, start an agent or authorize publication. Show it to the owner. Refresh after the external correction, then retry the new SHA. At review, propose review for a PR, then brief for an independent reviewer (e.g. Duet). Require the review recorded on GitHub. Escalate exhausted retries. Promote only a verified candidate to the configured target. “Integra DEVELOP en main” means propose main_pr for human review, never merge. Download takes a platform ID; it does not run a binary.

New projects and projects without .aether/cloud.json: AETHER offers to have an agent draft the file. For an explicit drafting request use `draft` with only the absolute project folder. Use `enable` only for activation; a missing file opens the offer instead. Never substitute a generic launch or edit, invent a profile, or activate a draft automatically. Review the result and ask separately to activate.

Call shape: `action` is one of `status`, `brief`, `draft`, `enable`, `disable`, `queue`, `wait`, `remove`, `publish`, `refresh`, `dispatch`, `retry`, `review`, `promote`, `cancel`, `notify`, `unwatch`, `download`, `main_pr`, `recover`; `folder` is the absolute primary repository path (omitted only for all-project `status`); `branches` is an optional list of topic branch names; `platform` is an optional configured platform ID. `brief` and every non-status action require `folder`. Cloud does not run local substitutes; report configured checks and any pending evidence honestly.

{"tool":"cloud_integration","args":{"action":"status"}} — all enabled projects; no folder
{"tool":"cloud_integration","args":{"action":"brief","folder":"C:\\src\\Aether"}} — one project
{"tool":"cloud_integration","args":{"action":"queue","folder":"C:\\src\\Aether","branches":["feature/topic"]}} — selected topic branches
"#;

pub(super) fn prompt_for(user: &str) -> &'static str {
    let lower = user.to_lowercase();
    let words: Vec<&str> = lower.split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|word| !word.is_empty()).collect();
    let has = |options: &[&str]| words.iter().any(|word| options.contains(word));
    let pair = |left: &[&str], right: &[&str]| words.windows(2).any(|pair| left.contains(&pair[0]) && right.contains(&pair[1]));
    let explicit_vm = has(&["vm", "vms", "gcp", "gce", "gcloud"])
        || pair(&["maquina", "máquina", "maquinas", "máquinas", "makina", "equipo", "servidor", "pc"], &["virtual", "virtuales", "remota", "remotas", "remoto"])
        || pair(&["virtual", "remote", "cloud"], &["machine", "machines"])
        || pair(&["aether"], &["compute", "computer"]);
    let github_cloud = lower.contains("cloud.json")
        || has(&["cloud_integration", "dots", "duet", "github", "pr", "prs", "main_pr", "queue", "cola"])
        || pair(&["github"], &["actions"])
        || pair(&["cloud"], &["integration", "profile", "perfil"])
        || pair(&["enable", "disable", "activa", "activar", "desactiva", "desactivar"], &["cloud"])
        || pair(&["pull"], &["request", "requests"])
        || (!explicit_vm && has(&["develop"]))
        || ((has(&["external", "externa"]) || lower.contains("validación externa") || lower.contains("validacion externa"))
            && has(&["validation", "validación", "validacion"]));
    // Keep GitHub Cloud Integration guidance out of user-VM delivery requests so it never
    // contradicts single-confirmation VM delivery into the user's chosen branch (e.g. main).
    if !github_cloud && super::compute::auto::guide::named(user) {
        return "";
    }
    let named = has(&["cloud", "cloud_integration", "dots", "duet"])
        || (has(&["develop"]) && has(&["main", "ready", "listo", "status", "estado", "avísame", "avisame", "notify", "integrate", "integra",
            "entrega", "deliver", "promote", "promueve", "candidate", "candidato"]))
        || (has(&["batch", "lote"]) && has(&["reintenta", "retry", "cancel", "cancela", "review", "revisión", "refresh", "actualiza", "publica", "promueve"]))
        || pair(&["github"], &["actions"])
        || ((has(&["external", "externa"]) || lower.contains("validación externa") || lower.contains("validacion externa"))
            && has(&["validation", "validación", "validacion"]))
        || (has(&["agent", "agents", "agentes"]) && has(&["queue", "cola", "branches", "ramas", "integration", "integración", "integracion"]))
        || (has(&["branches", "ramas"]) && has(&["publish", "sube", "terminadas", "compilen", "build"]))
        || (has(&["projects", "proyectos"]) && has(&["waiting", "esperando"]) && has(&["build", "compilation", "compilación", "compilacion"]))
        || (has(&["download", "descarga"]) && has(&["verified", "verificada", "última", "ultima"]));
    if named { GUIDE } else { "" }
}
