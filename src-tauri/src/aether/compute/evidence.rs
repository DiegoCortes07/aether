//! Offline validation of one downloaded Aether Compute Actions artifact.
//!
//! This module verifies provenance and file integrity only. It never executes an
//! artifact, interprets logs as instructions, calls GitHub, or approves delivery.

mod samples;
pub(crate) use samples::{RunnerSamples, Usage};

use ring::digest::{Context, SHA256};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fs::{self, OpenOptions},
    fmt,
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
};

pub(super) const MAX_ARCHIVE_BYTES: u64 = 100 * 1024 * 1024;
pub(super) const MAX_EXPANDED_BYTES: u64 = 100 * 1024 * 1024;
const MAX_RECEIPT_BYTES: u64 = 2 * 1024 * 1024;
const MAX_FILES: usize = 6; // receipt plus the five platform binaries
const MAX_DIAGNOSTIC_CHARS: usize = 160;
const RECEIPT_NAME: &str = "receipt.json";
pub(super) const BINARIES: [&str; 5] = [
    "aether-tui",
    "aether-observer",
    "agent-radar-history",
    "aether-agy-statusline",
    "aether-worktrees",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ExpectedIdentity {
    pub run: String,
    pub attempt: String,
    pub spec_sha: String,
    pub commit: String,
    pub control_sha: String,
    pub platform: Platform,
    pub provider_run_id: String,
    pub provider_run_attempt: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Platform {
    WindowsX64,
    LinuxX64,
}

impl Platform {
    pub(super) fn id(self) -> &'static str {
        match self {
            Self::WindowsX64 => "windows-x64",
            Self::LinuxX64 => "linux-x64",
        }
    }

    pub(super) fn output_names(self) -> impl Iterator<Item = String> {
        let suffix = if self == Self::WindowsX64 { ".exe" } else { "" };
        BINARIES.into_iter().map(move |name| format!("{name}{suffix}"))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CheckStatus {
    Passed,
    Failed,
    NotRun,
    NotAvailable,
    FormatOnly,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct FileEvidence {
    pub name: String,
    pub bytes: u64,
    pub sha256: String,
    /// `format_only` is not an executable smoke-test pass.
    pub smoke: CheckStatus,
    pub tested_on: Option<Platform>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct FailureEvidence {
    pub step: String,
    pub kind: FailureKind,
    pub exit_code: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum FailureKind { Test, Infrastructure, Other }

/// Sanitized summary. Raw logs and unrecognized receipt fields do not cross the trust boundary.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ValidatedEvidence {
    pub platform: Platform,
    pub run: String,
    pub attempt: String,
    pub commit: String,
    pub suite: CheckStatus,
    pub build: CheckStatus,
    pub dependencies: CheckStatus,
    pub outputs: Vec<FileEvidence>,
    pub missing_outputs: Vec<String>,
    pub all_outputs_present: bool,
    pub failed_tests: Option<Vec<String>>,
    pub failed_tests_complete: bool,
    pub failures: Vec<FailureEvidence>,
    pub versions: Value,
    pub step_times_ms: Value,
    #[serde(default, skip_serializing_if = "RunnerSamples::is_empty")]
    pub resource_samples: RunnerSamples,
    /// Set only when output files were copied to a new caller-owned directory.
    pub destination: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum EvidenceError {
    InvalidArchive,
    TooLarge,
    DigestMismatch,
    InvalidZip,
    InvalidReceipt,
    IdentityMismatch,
    ManifestMismatch,
    Destination,
    Io,
}

impl fmt::Display for EvidenceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidArchive => "artifact is not a regular file",
            Self::TooLarge => "artifact size exceeds the limit",
            Self::DigestMismatch => "artifact digest does not match GitHub's digest",
            Self::InvalidZip => "artifact ZIP is malformed or contains unsafe entries",
            Self::InvalidReceipt => "artifact receipt is missing or invalid",
            Self::IdentityMismatch => "artifact identity does not match the approved run",
            Self::ManifestMismatch => "artifact output manifest does not match its files",
            Self::Destination => "could not safely create the output directory",
            Self::Io => "artifact I/O failed",
        })
    }
}

impl std::error::Error for EvidenceError {}

impl From<io::Error> for EvidenceError {
    fn from(_: io::Error) -> Self { Self::Io }
}

#[derive(Deserialize)]
struct ReceiptIdentity {
    schema: String,
    run: String,
    attempt: String,
    spec_sha: String,
    commit: String,
    checked_commit: String,
    control_sha: String,
    platform: String,
    provider_run_id: String,
    provider_run_attempt: String,
    dependencies: String,
    suite: CheckRecord,
    build: CheckRecord,
    #[serde(default)]
    smoke_tests: Vec<SmokeRecord>,
    #[serde(default)]
    outputs: Vec<OutputRecord>,
    #[serde(default)]
    failures: Vec<FailureRecord>,
    versions: Option<Value>,
    step_times_ms: Option<Value>,
    #[serde(default)]
    resource_samples: RunnerSamples,
}

#[derive(Deserialize)]
struct CheckRecord {
    status: String,
    command: String,
    #[serde(default)]
    failed_tests: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct SmokeRecord {
    name: String,
    command: String,
    status: String,
    sha256: Option<String>,
}

#[derive(Deserialize)]
struct OutputRecord {
    name: String,
    bytes: u64,
    sha256: String,
}

#[derive(Deserialize)]
struct FailureRecord {
    step: String,
    log_tail: Option<String>,
    error: Option<String>,
    exit_code: Option<i64>,
}

struct EntryInfo {
    index: usize,
    name: String,
    size: u64,
}

/// Validates an Actions artifact ZIP without contacting GitHub or executing its contents.
/// `api_digest` must be GitHub's `sha256:<hex>` digest. If `destination` is Some,
/// it must be a fresh path below a parent-selected trusted directory; accepted
/// binaries are copied there only after every archive and receipt check passes.
pub(crate) fn validate_artifact(
    archive_path: &Path,
    api_digest: &str,
    expected: &ExpectedIdentity,
    destination: Option<&Path>,
) -> Result<ValidatedEvidence, EvidenceError> {
    validate_expected(expected)?;
    let metadata = fs::symlink_metadata(archive_path).map_err(|_| EvidenceError::InvalidArchive)?;
    if metadata.file_type().is_symlink() || !metadata.is_file() { return Err(EvidenceError::InvalidArchive); }
    if metadata.len() == 0 || metadata.len() > MAX_ARCHIVE_BYTES { return Err(EvidenceError::TooLarge); }

    // Re-open through the private-file policy: a regular-looking path can still
    // be a hard link to data outside the trusted artifact area.
    let mut archive_file = super::private::open_read_private(archive_path)
        .map_err(|_| EvidenceError::InvalidArchive)?;
    let archive_digest = digest_reader(&mut archive_file)?;
    if api_digest != format!("sha256:{archive_digest}") { return Err(EvidenceError::DigestMismatch); }
    archive_file.seek(SeekFrom::Start(0))?;
    let mut zip = zip::ZipArchive::new(archive_file).map_err(|_| EvidenceError::InvalidZip)?;
    let entries = inspect_entries(&mut zip)?;
    let receipt_entry = entries.iter().find(|entry| entry.name == RECEIPT_NAME).ok_or(EvidenceError::InvalidReceipt)?;
    if receipt_entry.size == 0 || receipt_entry.size > MAX_RECEIPT_BYTES { return Err(EvidenceError::TooLarge); }

    let receipt_bytes = read_entry(&mut zip, receipt_entry.index, MAX_RECEIPT_BYTES)?;
    let receipt: ReceiptIdentity = serde_json::from_slice(&receipt_bytes).map_err(|_| EvidenceError::InvalidReceipt)?;
    validate_identity(&receipt, expected)?;
    let output_names: HashSet<String> = expected.platform.output_names().collect();
    let output_records = validate_outputs(&receipt.outputs, &output_names)?;
    let mut archive_outputs = HashMap::new();
    for entry in entries.iter().filter(|entry| entry.name != RECEIPT_NAME) {
        if !output_names.contains(&entry.name) || !output_records.contains_key(&entry.name) {
            return Err(EvidenceError::ManifestMismatch);
        }
        let (bytes, digest) = hash_entry(&mut zip, entry.index, entry.size)?;
        let declared = output_records.get(&entry.name).ok_or(EvidenceError::ManifestMismatch)?;
        if bytes != declared.bytes || digest != declared.sha256 { return Err(EvidenceError::ManifestMismatch); }
        archive_outputs.insert(entry.name.clone(), (bytes, digest));
    }
    if archive_outputs.len() != output_records.len() { return Err(EvidenceError::ManifestMismatch); }

    let smoke = validate_smoke(&receipt.smoke_tests, &output_names, &archive_outputs)?;
    let mut missing_outputs: Vec<String> = output_names.iter()
        .filter(|name| !archive_outputs.contains_key(*name)).cloned().collect();
    missing_outputs.sort();
    let suite = check_status(&receipt.suite.status, &receipt.suite.command, "node scripts/verify.mjs full")?;
    let build = check_status(&receipt.build.status, &receipt.build.command, "node scripts/verify.mjs release")?;
    let dependencies = status(&receipt.dependencies)?;
    let failed_tests: Option<Vec<String>> = receipt.suite.failed_tests.as_ref().map(|names| names.iter()
        .take(200).map(|name| safe_diagnostic(name, MAX_DIAGNOSTIC_CHARS)).collect());
    let failed_tests_complete = failed_tests == receipt.suite.failed_tests
        && failed_tests.as_deref().is_some_and(|names|
            valid_test_scope(receipt.versions.as_ref(), &suite, names))
        && receipt.failures.len() <= 32;
    // A full-suite step can also fail before running a single test. Only
    // intact names and an actual failed suite can support a test diagnosis.
    let named_failure = failed_tests_complete && suite == CheckStatus::Failed
        && dependencies == CheckStatus::Passed && failed_tests.as_ref().is_some_and(|names|
            !names.is_empty() && names.iter().all(|name| !name.trim().is_empty()));
    let failures = receipt.failures.iter().take(32).map(|failure| FailureEvidence {
        step: safe_diagnostic(&failure.step, 80),
        kind: classify_failure(failure, named_failure),
        exit_code: failure.exit_code,
    }).collect();
    let mut outputs: Vec<FileEvidence> = archive_outputs.iter().map(|(name, (bytes, sha256))| FileEvidence {
        name: name.clone(), bytes: *bytes, sha256: sha256.clone(),
        smoke: smoke.get(name).cloned().unwrap_or(CheckStatus::NotAvailable),
        tested_on: (smoke.get(name) == Some(&CheckStatus::Passed)).then_some(expected.platform),
    }).collect();
    outputs.sort_by(|left, right| left.name.cmp(&right.name));

    // Reopen from the same file handle after the read-only ZIP pass. zip 9 does
    // not expose its inner reader mutably; verify bytes again before extraction.
    let mut archive_file = zip.into_inner();
    archive_file.seek(SeekFrom::Start(0))?;
    if format!("sha256:{}", digest_reader(&mut archive_file)?) != api_digest {
        return Err(EvidenceError::DigestMismatch);
    }
    archive_file.seek(SeekFrom::Start(0))?;
    let mut zip = zip::ZipArchive::new(archive_file).map_err(|_| EvidenceError::InvalidZip)?;

    if let Some(destination) = destination {
        extract_outputs(&mut zip, &entries, destination, &archive_outputs)?;
    }
    Ok(ValidatedEvidence {
        platform: expected.platform,
        run: receipt.run,
        attempt: receipt.attempt,
        commit: receipt.commit,
        suite,
        build,
        dependencies,
        outputs,
        all_outputs_present: missing_outputs.is_empty(),
        missing_outputs,
        failed_tests,
        failed_tests_complete,
        failures,
        versions: safe_versions(receipt.versions.as_ref()),
        step_times_ms: safe_metrics(receipt.step_times_ms.as_ref()),
        resource_samples: receipt.resource_samples,
        destination: destination.map(|path| path.to_string_lossy().into_owned()),
    })
}

fn validate_expected(expected: &ExpectedIdentity) -> Result<(), EvidenceError> {
    if !hex(&expected.commit, 40) || !hex(&expected.control_sha, 40)
        || !hex(&expected.spec_sha, 64) || !hex(&expected.run, 32)
        || !positive_decimal(&expected.attempt)
        || !positive_decimal(&expected.provider_run_id) || !positive_decimal(&expected.provider_run_attempt)
    { return Err(EvidenceError::IdentityMismatch); }
    Ok(())
}

fn validate_identity(receipt: &ReceiptIdentity, expected: &ExpectedIdentity) -> Result<(), EvidenceError> {
    if receipt.schema != "aether.compute-evidence/v1" || !hex(&receipt.commit, 40)
        || !hex(&receipt.checked_commit, 40) || !hex(&receipt.control_sha, 40)
        || !hex(&receipt.run, 32) || !hex(&receipt.spec_sha, 64)
        || receipt.run != expected.run || receipt.attempt != expected.attempt
        || receipt.spec_sha != expected.spec_sha || receipt.commit != expected.commit
        || receipt.checked_commit != expected.commit || receipt.control_sha != expected.control_sha
        || receipt.platform != expected.platform.id()
        || receipt.provider_run_id != expected.provider_run_id
        || receipt.provider_run_attempt != expected.provider_run_attempt
    { return Err(EvidenceError::IdentityMismatch); }
    Ok(())
}

fn inspect_entries<R: Read + Seek>(zip: &mut zip::ZipArchive<R>) -> Result<Vec<EntryInfo>, EvidenceError> {
    // ZipArchive indexes by name and can collapse repeated central-directory
    // names, so check its raw count before looking at indexed entries.
    if zip.metadata().has_duplicate_names() || zip.len() == 0 || zip.len() > MAX_FILES {
        return Err(EvidenceError::InvalidZip);
    }
    let mut entries = Vec::with_capacity(zip.len());
    let mut names = HashSet::new();
    let mut expanded = 0u64;
    for index in 0..zip.len() {
        let entry = zip.by_index_raw(index).map_err(|_| EvidenceError::InvalidZip)?;
        let raw = std::str::from_utf8(entry.name_raw()).map_err(|_| EvidenceError::InvalidZip)?;
        let invalid_unix_type = entry.unix_mode().is_some_and(|mode| {
            let kind = mode & 0o170000;
            kind != 0 && kind != 0o100000
        });
        if !safe_flat_name(raw) || entry.is_dir() || invalid_unix_type
            || !names.insert(raw.to_ascii_lowercase()) || entry.size() == 0 || entry.size() > MAX_EXPANDED_BYTES
        { return Err(EvidenceError::InvalidZip); }
        expanded = expanded.checked_add(entry.size()).ok_or(EvidenceError::TooLarge)?;
        if expanded > MAX_EXPANDED_BYTES { return Err(EvidenceError::TooLarge); }
        entries.push(EntryInfo { index, name: raw.to_owned(), size: entry.size() });
    }
    Ok(entries)
}

fn safe_flat_name(name: &str) -> bool {
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\', ':'])
        || name.ends_with(['.', ' ']) || name.chars().any(|c| c.is_control()) || name.len() > 255
        || name.chars().any(|c| "<>\"|?*".contains(c))
    { return false; }
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "COM1" | "COM2" | "COM3" | "COM4" | "COM5" | "COM6" | "COM7" | "COM8" | "COM9" | "LPT1" | "LPT2" | "LPT3" | "LPT4" | "LPT5" | "LPT6" | "LPT7" | "LPT8" | "LPT9")
}

fn validate_outputs<'a>(records: &'a [OutputRecord], allowed: &HashSet<String>) -> Result<HashMap<String, OutputRecordRef<'a>>, EvidenceError> {
    if records.len() > 5 { return Err(EvidenceError::ManifestMismatch); }
    let mut result = HashMap::new();
    for record in records {
        // The receipt is authoritative for expected archive members, but only
        // exact platform filenames from this allowlist may be represented.
        if !allowed.contains(&record.name) || record.bytes == 0 || record.bytes > MAX_EXPANDED_BYTES || !hex(&record.sha256, 64)
            || result.insert(record.name.clone(), OutputRecordRef { bytes: record.bytes, sha256: &record.sha256 }).is_some()
        { return Err(EvidenceError::ManifestMismatch); }
    }
    Ok(result)
}

struct OutputRecordRef<'a> { bytes: u64, sha256: &'a str }

fn validate_smoke(
    records: &[SmokeRecord], allowed: &HashSet<String>, files: &HashMap<String, (u64, String)>,
) -> Result<HashMap<String, CheckStatus>, EvidenceError> {
    if records.len() > 5 { return Err(EvidenceError::ManifestMismatch); }
    let mut result = HashMap::new();
    for record in records {
        let file = files.get(&record.name).ok_or(EvidenceError::ManifestMismatch)?;
        let digest_matches = match (record.status.as_str(), record.sha256.as_deref()) {
            ("not_available", None) => true,
            (_, Some(digest)) => digest == file.1,
            _ => false,
        };
        if !allowed.contains(&record.name) || !digest_matches
            || result.contains_key(&record.name)
        { return Err(EvidenceError::ManifestMismatch); }
        let status = match (record.command.as_str(), record.status.as_str()) {
            ("--compute-smoke", "passed") => CheckStatus::Passed,
            ("--compute-smoke", "failed") => CheckStatus::Failed,
            ("--compute-smoke", "not_available") => CheckStatus::NotAvailable,
            ("inspect-executable-header", "passed") => CheckStatus::FormatOnly,
            ("inspect-executable-header", "failed") => CheckStatus::Failed,
            ("inspect-executable-header", "not_available") => CheckStatus::NotAvailable,
            _ => return Err(EvidenceError::InvalidReceipt),
        };
        result.insert(record.name.clone(), status);
    }
    Ok(result)
}

fn check_status(value: &str, command: &str, expected_command: &str) -> Result<CheckStatus, EvidenceError> {
    if command != expected_command { return Err(EvidenceError::InvalidReceipt); }
    status(value)
}

fn status(value: &str) -> Result<CheckStatus, EvidenceError> {
    match value {
        "passed" => Ok(CheckStatus::Passed),
        "failed" => Ok(CheckStatus::Failed),
        "not_run" => Ok(CheckStatus::NotRun),
        "not_available" => Ok(CheckStatus::NotAvailable),
        _ => Err(EvidenceError::InvalidReceipt),
    }
}

fn digest_reader(reader: &mut impl Read) -> Result<String, EvidenceError> {
    let mut context = Context::new(&SHA256);
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let count = reader.read(&mut buffer)?;
        if count == 0 { break; }
        context.update(&buffer[..count]);
    }
    Ok(hex_digest(context.finish().as_ref()))
}

fn hash_entry<R: Read + Seek>(zip: &mut zip::ZipArchive<R>, index: usize, expected_size: u64) -> Result<(u64, String), EvidenceError> {
    let mut entry = zip.by_index(index).map_err(|_| EvidenceError::InvalidZip)?;
    if entry.size() != expected_size { return Err(EvidenceError::InvalidZip); }
    let mut context = Context::new(&SHA256);
    let mut buffer = [0u8; 64 * 1024];
    let mut bytes = 0u64;
    loop {
        let count = entry.read(&mut buffer).map_err(|_| EvidenceError::InvalidZip)?;
        if count == 0 { break; }
        bytes = bytes.checked_add(count as u64).ok_or(EvidenceError::TooLarge)?;
        if bytes > expected_size || bytes > MAX_EXPANDED_BYTES { return Err(EvidenceError::TooLarge); }
        context.update(&buffer[..count]);
    }
    if bytes != expected_size { return Err(EvidenceError::InvalidZip); }
    Ok((bytes, hex_digest(context.finish().as_ref())))
}

fn read_entry<R: Read + Seek>(zip: &mut zip::ZipArchive<R>, index: usize, limit: u64) -> Result<Vec<u8>, EvidenceError> {
    let entry = zip.by_index(index).map_err(|_| EvidenceError::InvalidZip)?;
    if entry.size() > limit { return Err(EvidenceError::TooLarge); }
    let mut bytes = Vec::with_capacity(entry.size() as usize);
    entry.take(limit + 1).read_to_end(&mut bytes).map_err(|_| EvidenceError::InvalidZip)?;
    if bytes.len() as u64 > limit { return Err(EvidenceError::TooLarge); }
    Ok(bytes)
}

fn extract_outputs<R: Read + Seek>(
    zip: &mut zip::ZipArchive<R>, entries: &[EntryInfo], destination: &Path,
    verified: &HashMap<String, (u64, String)>,
) -> Result<(), EvidenceError> {
    if destination.exists() || destination.file_name().is_none() { return Err(EvidenceError::Destination); }
    if create_private_directory(destination).is_err() { return Err(EvidenceError::Destination); }
    let mut created = Vec::new();
    let result = (|| {
        for entry_info in entries.iter().filter(|entry| entry.name != RECEIPT_NAME) {
            let declared = verified.get(&entry_info.name).ok_or(EvidenceError::ManifestMismatch)?;
            let target = destination.join(&entry_info.name);
            let mut output = OpenOptions::new().write(true).create_new(true).open(&target).map_err(|_| EvidenceError::Destination)?;
            created.push(target);
            let mut entry = zip.by_index(entry_info.index).map_err(|_| EvidenceError::InvalidZip)?;
            let mut context = Context::new(&SHA256);
            let mut buffer = [0u8; 64 * 1024];
            let mut bytes = 0u64;
            loop {
                let count = entry.read(&mut buffer).map_err(|_| EvidenceError::InvalidZip)?;
                if count == 0 { break; }
                bytes = bytes.checked_add(count as u64).ok_or(EvidenceError::TooLarge)?;
                if bytes > declared.0 { return Err(EvidenceError::ManifestMismatch); }
                context.update(&buffer[..count]);
                output.write_all(&buffer[..count]).map_err(|_| EvidenceError::Destination)?;
            }
            if bytes != declared.0 || hex_digest(context.finish().as_ref()) != declared.1 {
                return Err(EvidenceError::ManifestMismatch);
            }
            output.sync_all().map_err(|_| EvidenceError::Destination)?;
        }
        Ok(())
    })();
    if result.is_err() {
        for path in created { let _ = fs::remove_file(path); }
        let _ = fs::remove_dir(destination);
    }
    result
}

#[cfg(unix)]
fn create_private_directory(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    let mut builder = fs::DirBuilder::new();
    builder.mode(0o700).create(path)
}

#[cfg(not(unix))]
fn create_private_directory(path: &Path) -> io::Result<()> { fs::create_dir(path) }

fn hex(value: &str, length: usize) -> bool {
    value.len() == length && value.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn positive_decimal(value: &str) -> bool {
    !value.is_empty() && !value.starts_with('0') && value.bytes().all(|byte| byte.is_ascii_digit())
        && value.parse::<u64>().ok().is_some_and(|number| number > 0)
}

fn hex_digest(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut result = String::with_capacity(bytes.len() * 2);
    for byte in bytes { result.push(HEX[(byte >> 4) as usize] as char); result.push(HEX[(byte & 15) as usize] as char); }
    result
}

fn safe_diagnostic(value: &str, limit: usize) -> String {
    let printable: String = value.chars().filter(|c| !c.is_control()
        && !matches!(*c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')).collect();
    crate::assistant::redact(&printable).chars().take(limit.min(MAX_DIAGNOSTIC_CHARS)).collect()
}

fn classify_failure(failure: &FailureRecord, named_failure: bool) -> FailureKind {
    if matches!(failure.error.as_deref(), Some("classification_unavailable" | "runner_error"
        | "missing or inconsistent full verification report")) {
        return FailureKind::Other;
    }
    let resource_error = [failure.error.as_deref(), failure.log_tail.as_deref()].into_iter().flatten()
        .any(|message| {
            let message = message.to_ascii_lowercase();
            let exact_reason = matches!(message.trim(), "timed out" | "no space left on device" | "out of memory");
            let strong_resource = ["no space left on device", "enospc", "disk full", "not enough space on the disk",
                "out of memory", "cannot allocate memory", "enomem", "os error 112"].iter().any(|s| message.contains(*s));
            let explicit_timeout_line = message.lines().any(|line| {
                let line = line.trim();
                line == "timed out" || line == "timeout expired" || line == "time limit exceeded"
                    || line == "deadline exceeded" || line.starts_with("error: process timed out")
                    || line.starts_with("error: command timed out") || line.starts_with("error: job timed out")
            });
            exact_reason || strong_resource || explicit_timeout_line
        });
    if resource_error {
        FailureKind::Infrastructure
    } else if named_failure && matches!(failure.step.as_str(), "full_suite" | "suite")
        && failure.exit_code.is_some_and(|code| code > 0)
        && matches!(failure.error.as_deref(), Some("command_failed") | None) {
        FailureKind::Test
    } else {
        FailureKind::Other
    }
}

/// The runner observes the highest version across all Linux outputs. Never
/// sanitize an untrusted string into something that could qualify a delivery.
pub(super) fn compatible_glibc(versions: &Value) -> Option<&str> {
    fn component(raw: &str) -> Option<u16> {
        let n = raw.parse::<u16>().ok()?;
        (n.to_string() == raw).then_some(n)
    }

    let raw = versions.get("glibc_max")?.as_str()?;
    let mut parts = raw.split('.');
    let major = component(parts.next()?)?;
    let minor = component(parts.next()?)?;
    let patch = component(parts.next().unwrap_or("0"))?;
    (parts.next().is_none() && major == 2 && (minor, patch) <= (35, 0)).then_some(raw)
}

const TEST_SCOPE: &str = "crate-v1";

// Unscoped archives remain readable, but never silently downgrade a newer
// naming scheme to legacy names. The comparison also matches test_scope.
fn valid_test_scope(versions: Option<&Value>, status: &CheckStatus, names: &[String]) -> bool {
    let Some(scope) = versions.and_then(|v| v.get("test_scope")) else { return true; };
    if scope.as_str() != Some(TEST_SCOPE)
        || !matches!((status, names.is_empty()), (CheckStatus::Passed, true) | (CheckStatus::Failed, false)) {
        return false;
    }
    let mut seen = HashSet::new();
    names.iter().all(|name| {
        seen.insert(name) && name.split_once("::").is_some_and(|(suite, case)| {
            matches!(suite, "src_tauri" | "aether_worktrees" | "aether_desktop" | "aether_run" | "npm" | "aether_node")
                && !case.trim().is_empty()
        })
    })
}

fn safe_versions(value: Option<&Value>) -> Value {
    let mut safe = safe_metrics(value);
    if value.and_then(|v| v.get("test_scope")).and_then(Value::as_str) == Some(TEST_SCOPE) {
        safe["test_scope"] = Value::String(TEST_SCOPE.into());
    }
    if let Some(maximum) = value.and_then(compatible_glibc) {
        safe["glibc_max"] = Value::String(maximum.into());
    }
    safe
}

fn safe_metrics(value: Option<&Value>) -> Value {
    // Metrics are display-only and deliberately allow only small scalar maps.
    let Some(Value::Object(fields)) = value else { return Value::Null };
    let mut safe = serde_json::Map::new();
    for (key, value) in fields.iter().take(32) {
        if !matches!(key.as_str(), "node" | "npm" | "cargo" | "rustc" | "runner" | "image" | "image_version"
            | "dependencies" | "full_suite" | "release_build" | "smoke") { continue; }
        let key = safe_diagnostic(key, 48);
        let value = match value {
            Value::String(text) => Value::String(safe_diagnostic(text, 96)),
            Value::Number(number) if number.as_u64().is_some() => value.clone(),
            _ => continue,
        };
        if !key.is_empty() { safe.insert(key, value); }
    }
    Value::Object(safe)
}

#[cfg(test)]
#[path = "evidence/tests.rs"]
mod tests;
