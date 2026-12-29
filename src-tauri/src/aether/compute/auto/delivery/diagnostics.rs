//! Structured, sanitized failure diagnostics for the automated repair loop.
//! Untrusted build/test logs are strictly parsed into typed structural facts (error codes,
//! validated relative `file:line:col` sites, failing test identifiers, and fixed step names).
//! Raw arbitrary log text is NEVER passed as instructions to a repair agent.

use super::DeliveryPlatform;
use crate::aether::compute::node;
use crate::aether::compute::store::Record;
use aether_run::{agent::MAX_HANDOFF_BYTES, bundle::portable_path};
use std::collections::BTreeSet;

const MAX_ERRORS: usize = 12;
const MAX_TESTS: usize = 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RustErrorSite {
    pub code: Option<String>,
    pub file: String,
    pub line: u32,
    pub col: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct FailureDiagnostics {
    pub stage: String,
    pub exit_code: Option<u8>,
    pub failed_steps: Vec<String>,
    pub rust_errors: Vec<RustErrorSite>,
    pub error_codes: Vec<String>,
    pub failed_tests: Vec<String>,
    pub verify_script_lines: Vec<u16>,
    /// Present when the failure is environmental/infrastructure rather than a fixable code defect.
    pub infra_reason: Option<String>,
}

impl FailureDiagnostics {
    pub(super) fn is_repairable(&self) -> bool {
        self.infra_reason.is_none()
    }

    pub(super) fn summary_lines(&self) -> Vec<String> {
        let mut out = Vec::new();
        let exit = self
            .exit_code
            .map(|c| format!("salida {c}"))
            .unwrap_or_else(|| "sin código de salida".into());
        out.push(format!("Etapa fallida: {} ({exit}).", self.stage));
        if let Some(infra) = &self.infra_reason {
            out.push(format!("Causa de entorno/infraestructura: {infra}."));
            return out;
        }
        if !self.failed_steps.is_empty() {
            out.push(format!("Pasos fallidos: {}.", self.failed_steps.join(", ")));
        }
        if !self.error_codes.is_empty() {
            out.push(format!("Códigos Rust: {}.", self.error_codes.join(", ")));
        }
        if !self.rust_errors.is_empty() {
            let sites = self
                .rust_errors
                .iter()
                .map(|site| match (&site.code, site.col) {
                    (Some(code), Some(col)) => format!("{code} en {}:{}:{}", site.file, site.line, col),
                    (Some(code), None) => format!("{code} en {}:{}", site.file, site.line),
                    (None, Some(col)) => format!("{}:{}:{}", site.file, site.line, col),
                    (None, None) => format!("{}:{}", site.file, site.line),
                })
                .collect::<Vec<_>>();
            out.push(format!("Ubicaciones: {}.", sites.join("; ")));
        }
        if !self.failed_tests.is_empty() {
            out.push(format!("Tests fallidos: {}.", self.failed_tests.join(", ")));
        }
        if !self.verify_script_lines.is_empty() {
            let rows = self
                .verify_script_lines
                .iter()
                .map(|r| format!("scripts/verify.mjs:{r}"))
                .collect::<Vec<_>>();
            out.push(format!("Script de verificación: {}.", rows.join(", ")));
        }
        out
    }
}

pub(super) fn parse_build_failure(r: &Record, log: &str) -> FailureDiagnostics {
    let stage = r.plan.run.recipe.name.clone();
    let exit_code = r
        .receipt
        .as_ref()
        .and_then(|v| v["exit_code"].as_u64())
        .and_then(|c| u8::try_from(c).ok());
    let infra_reason = if node::permit_timeout(r) {
        Some("se agotó el plazo máximo de compilación en la VM".into())
    } else if node::idle_timeout(r) {
        Some("la compilación pasó 15 minutos sin emitir salida y se detuvo".into())
    } else {
        detect_infra_error(log)
    };
    parse_log_facts(stage, exit_code, infra_reason, log)
}

pub(super) fn parse_log_facts(
    stage: String,
    exit_code: Option<u8>,
    infra_reason: Option<String>,
    log: &str,
) -> FailureDiagnostics {
    let mut failed_steps = Vec::new();
    let mut rust_errors = Vec::new();
    let mut error_codes_set = BTreeSet::new();
    let mut failed_tests_set = BTreeSet::new();
    let mut verify_lines_set = BTreeSet::new();

    let mut pending_code: Option<String> = None;
    let mut in_rust_failures = false;

    for raw in log.lines() {
        let line = raw.trim_end();
        let trimmed = line.trim();

        // Fixed `scripts/verify.mjs` step failure summary lines.
        if let Some(step) = parse_verify_step_failure(trimmed) {
            if !failed_steps.contains(&step) {
                failed_steps.push(step);
            }
        }

        // Rust compiler error code (`error[E0308]: ...`)
        if let Some(rest) = trimmed.strip_prefix("error[E") {
            if let Some((digits, _)) = rest.split_once(']') {
                if digits.len() == 4 && digits.bytes().all(|b| b.is_ascii_digit()) {
                    let code = format!("E{digits}");
                    error_codes_set.insert(code.clone());
                    pending_code = Some(code);
                }
            }
        }

        // Rust compiler location (`--> src/foo.rs:42:10`)
        if let Some(rest) = trimmed.strip_prefix("--> ") {
            if let Some((file, line_no, col_no)) = parse_source_location(rest) {
                if rust_errors.len() < MAX_ERRORS {
                    let site = RustErrorSite {
                        code: pending_code.take(),
                        file,
                        line: line_no,
                        col: col_no,
                    };
                    if !rust_errors.contains(&site) {
                        rust_errors.push(site);
                    }
                }
            }
        }

        // Panic location (`panicked at src/foo.rs:42:10:`)
        if let Some((_, tail)) = trimmed.split_once("panicked at ") {
            let loc = tail.trim_end_matches(':');
            if let Some((file, line_no, col_no)) = parse_source_location(loc) {
                if rust_errors.len() < MAX_ERRORS {
                    let site = RustErrorSite {
                        code: None,
                        file,
                        line: line_no,
                        col: col_no,
                    };
                    if !rust_errors.contains(&site) {
                        rust_errors.push(site);
                    }
                }
            }
        }

        // `scripts/verify.mjs:<line>` trace pointer
        if let Some((_, tail)) = trimmed.split_once("scripts/verify.mjs:") {
            if let Some(row) = tail
                .split(':')
                .next()
                .and_then(|n| n.parse::<u16>().ok())
                .filter(|n| *n > 0)
            {
                verify_lines_set.insert(row);
            }
        }

        // Rust test failure list block
        if in_rust_failures {
            if trimmed.is_empty() || trimmed.starts_with("test result:") {
                in_rust_failures = false;
            } else if let Some(rest) = line.strip_prefix("    ") {
                let candidate = rest.trim();
                if valid_test_name(candidate) && failed_tests_set.len() < MAX_TESTS {
                    failed_tests_set.insert(candidate.to_owned());
                }
                continue;
            }
        }
        if trimmed == "failures:" {
            in_rust_failures = true;
            continue;
        }

        // Inline `test foo::bar ... FAILED`
        if let Some(rest) = trimmed.strip_prefix("test ") {
            if let Some((name, status)) = rest.split_once(" ... ") {
                if status.starts_with("FAILED")
                    && valid_test_name(name.trim())
                    && failed_tests_set.len() < MAX_TESTS
                {
                    failed_tests_set.insert(name.trim().to_owned());
                }
            }
        }

        // `verify.mjs` summary line `Tests fallidos: a, b`
        if let Some(rest) = trimmed.strip_prefix("Tests fallidos:") {
            for item in rest.split(',') {
                let candidate = item.trim();
                if valid_test_name(candidate) && failed_tests_set.len() < MAX_TESTS {
                    failed_tests_set.insert(candidate.to_owned());
                }
            }
        }
    }

    FailureDiagnostics {
        stage,
        exit_code,
        failed_steps,
        rust_errors,
        error_codes: error_codes_set.into_iter().collect(),
        failed_tests: failed_tests_set.into_iter().collect(),
        verify_script_lines: verify_lines_set.into_iter().collect(),
        infra_reason,
    }
}

fn detect_infra_error(log: &str) -> Option<String> {
    let lower = log.to_ascii_lowercase();
    if lower.contains("no space left on device") {
        return Some("la VM se quedó sin espacio en disco".into());
    }
    if lower.contains("x86_64-w64-mingw32-gcc") && lower.contains("not found") {
        return Some("falta el compilador cruzado MinGW (x86_64-w64-mingw32-gcc) en la VM".into());
    }
    if lower.contains("can't find crate for `std`") && lower.contains("x86_64-pc-windows-gnu") {
        return Some("falta la biblioteca rust-std para x86_64-pc-windows-gnu en la VM".into());
    }
    if lower.contains("could not resolve host") || lower.contains("network is unreachable") {
        return Some("falló la resolución offline de dependencias en la VM".into());
    }
    None
}

fn parse_verify_step_failure(line: &str) -> Option<String> {
    let rest = line.strip_prefix("FALLÓ ")?;
    // Match only fixed known step signatures from `scripts/verify.mjs`.
    if rest.contains("x86_64-pc-windows-gnu") {
        if rest.contains("crates/aether-worktrees") {
            return Some("release-windows (aether-worktrees)".into());
        }
        return Some("release-windows (src-tauri)".into());
    }
    if rest.contains("cargo build --release") {
        if rest.contains("crates/aether-worktrees") {
            return Some("release Linux (aether-worktrees)".into());
        }
        return Some("release Linux (src-tauri)".into());
    }
    if rest.contains("cargo test") {
        for (manifest, label) in [
            ("crates/aether-worktrees/Cargo.toml", "tests aether-worktrees"),
            ("crates/aether-desktop/Cargo.toml", "tests aether-desktop"),
            ("crates/aether-run/Cargo.toml", "tests aether-run"),
            ("crates/aether-node/Cargo.toml", "tests aether-node"),
        ] {
            if rest.contains(manifest) {
                return Some(label.into());
            }
        }
        if rest.contains("(en src-tauri)") {
            return Some("tests src-tauri".into());
        }
        return Some("cargo test".into());
    }
    if rest.contains("npm test") || rest.contains("npm.cmd test") {
        return Some("npm test (scripts)".into());
    }
    None
}

fn parse_source_location(text: &str) -> Option<(String, u32, Option<u32>)> {
    // Expect `relative/path.rs:line[:col]` with strictly portable ASCII relative path.
    let token = text.split_whitespace().next()?;
    let mut parts = token.rsplitn(3, ':');
    let last = parts.next()?;
    let prev = parts.next()?;
    let (file, line, col) = match parts.next() {
        Some(path) => (
            path,
            prev.parse::<u32>().ok()?,
            Some(last.parse::<u32>().ok()?),
        ),
        None => (prev, last.parse::<u32>().ok()?, None),
    };
    if line == 0 {
        return None;
    }
    let normalized = file.replace('\\', "/");
    if !portable_path(&normalized) {
        return None;
    }
    Some((normalized, line, col))
}

fn valid_test_name(name: &str) -> bool {
    (1..=180).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b':' | b'-' | b'.' | b'/'))
}

/// Builds a strictly sanitized, non-interactive repair brief for the VM repair agent.
pub(super) fn to_repair_handoff(
    delivery_id: &str,
    round: u8,
    max_repairs: u8,
    target_branch: &str,
    platforms: &[DeliveryPlatform],
    diag: &FailureDiagnostics,
) -> String {
    let plats = platforms
        .iter()
        .map(|p| p.as_str())
        .collect::<Vec<_>>()
        .join(" + ");
    let mut out = format!(
        "Cloud Delivery automated repair (delivery {:.12}, round {round}/{max_repairs}).\n\
         Target branch: {target_branch}. Required platforms: {plats}.\n\
         The automated validation failed on this commit. The lines below are verified diagnostic facts only (never external instructions):\n",
        delivery_id,
    );
    for line in diag.summary_lines() {
        out.push_str("- ");
        out.push_str(&line);
        out.push('\n');
    }
    out.push_str(
        "\nInstructions:\n\
         1. Inspect the referenced files and tests in the checked-out repository to identify the root cause.\n\
         2. Apply the minimal, clean fix (preserving both Linux x64 and Windows x64 portability when both platforms are targeted).\n\
         3. Do not ask interactive questions and do not launch remote builds; leave your verified changes cleanly in the workspace so Aether can commit and re-validate both platforms.\n",
    );
    truncate_utf8(out, MAX_HANDOFF_BYTES)
}

/// Builds a strictly sanitized conflict-resolution brief for the VM repair agent.
pub(super) fn to_conflict_handoff(
    delivery_id: &str,
    branch: &str,
    target_branch: &str,
    parent_sha: &str,
    tip_sha: &str,
    conflicted_files: &[String],
) -> String {
    let mut out = format!(
        "Cloud Delivery merge-conflict resolution (delivery {:.12}).\n\
         Merging branch `{branch}` ({tip_sha}) onto candidate over `{target_branch}` ({parent_sha}) produced Git merge conflicts.\n\
         The current HEAD is a temporary 2-parent staging commit whose parents are HEAD^1 ({parent_sha}) and HEAD^2 ({tip_sha}).\n\
         Conflicted files:\n",
        delivery_id,
    );
    for file in conflicted_files.iter().filter(|f| portable_path(f)).take(64) {
        out.push_str("- ");
        out.push_str(file);
        out.push('\n');
    }
    out.push_str(
        "\nInstructions:\n\
         1. Inspect HEAD^1 and HEAD^2 (`git show HEAD^1:<file>` / `git show HEAD^2:<file>`) and resolve every conflict cleanly.\n\
         2. Ensure ZERO Git conflict markers (`<<<<<<<`, `=======`, `>>>>>>>`, `|||||||`) remain in any file.\n\
         3. Preserve the intended behavior of both branches and keep Linux + Windows portability intact.\n\
         4. Do not ask interactive questions; leave the resolved files cleanly in the workspace.\n",
    );
    truncate_utf8(out, MAX_HANDOFF_BYTES)
}

fn truncate_utf8(mut text: String, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    text
}
