//! Bounded, non-interactive retrieval of one already-authorized Actions artifact.
//! This module does not select projects, grant consent, or execute artifact files.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const MAX_ARCHIVE_BYTES: u64 = 100 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(120);

/// Download and validate one archive. Caller is responsible for prior user
/// confirmation, allowlist selection, and binding `expected` to the selected run.
pub(super) fn download(
    root: &Path,
    slug: &str,
    artifact_id: u64,
    api_digest: &str,
    expected: &super::evidence::ExpectedIdentity,
    destination: Option<&Path>,
) -> Result<super::evidence::ValidatedEvidence, String> {
    if !safe_slug(slug) || artifact_id == 0 || !api_digest.strip_prefix("sha256:").is_some_and(|sha|
        sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))) {
        return Err("Invalid artifact request.".into());
    }
    let meta = fs::symlink_metadata(root).map_err(|_| "Trusted download directory unavailable.")?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err("Trusted download directory unavailable.".into());
    }
    let path = temp_path(root);
    let mut file = create_private(&path).map_err(|_| "Could not create a private download file.")?;
    let route = format!("repos/{slug}/actions/artifacts/{artifact_id}/zip");
    let mut command = Command::new("gh");
    command.args(["api", "--hostname", "github.com", "--method", "GET", &route])
        .current_dir(root).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null())
        .env_remove("GH_REPO").env_remove("GH_HOST")
        .env("GH_PROMPT_DISABLED", "1").env("GH_PAGER", "").env("PAGER", "");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    let (job, mut child) = crate::opencode_process::spawn_owned(&mut command)
        .map_err(|_| { let _ = fs::remove_file(&path); "GitHub CLI unavailable." })?;
    // spawn_owned supplies both pipes. Discard diagnostics, not just the filename:
    // credentials can appear anywhere in gh's stderr.
    let diagnostics = child.stderr.take().map(|mut pipe| thread::spawn(move || {
        let _ = io::copy(&mut pipe, &mut io::sink());
    }));
    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill(); let _ = child.wait(); let _ = fs::remove_file(&path);
        return Err("Could not read artifact response.".into());
    };
    let (sender, receiver) = std::sync::mpsc::sync_channel(1);
    let reader = thread::spawn(move || {
        let result = copy_capped(&mut stdout, &mut file, MAX_ARCHIVE_BYTES)
            .and_then(|()| file.sync_all().map_err(|_| "Could not save artifact."));
        let _ = sender.send(result);
    });
    let started = Instant::now();
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if started.elapsed() < TIMEOUT => thread::sleep(Duration::from_millis(25)),
            Ok(None) => {
                timed_out = true;
                let _ = child.kill();
                break child.wait().ok();
            }
            Err(_) => { let _ = child.kill(); break child.wait().ok(); }
        }
    };
    drop(job); // Close descendants before joining readers, including inherited pipes.
    if let Some(reader) = diagnostics { let _ = reader.join(); }
    let _ = reader.join();
    let stream_result = receiver.try_recv().ok();
    let _ = child.wait();
    let result = match (timed_out, status, stream_result) {
        (true, _, _) => Err("Artifact download timed out."),
        (_, Some(status), Some(Ok(()))) if status.success() => Ok(()),
        (_, _, Some(Err(error))) => Err(error),
        _ => Err("Artifact download failed."),
    };
    if let Err(error) = result { let _ = fs::remove_file(&path); return Err(error.into()); }
    let checked = match super::evidence::validate_artifact(&path, api_digest, expected, destination) {
        Ok(checked) => checked,
        Err(_) => {
            let _ = fs::remove_file(&path);
            return Err("Downloaded artifact did not pass evidence validation.".into());
        }
    };
    let _ = fs::remove_file(path);
    Ok(checked)
}

fn copy_capped(reader: &mut impl Read, file: &mut impl Write, limit: u64) -> Result<(), &'static str> {
    let mut buffer = [0u8; 64 * 1024];
    let mut remaining = limit;
    loop {
        let count = reader.read(&mut buffer).map_err(|_| "Artifact download failed.")?;
        if count == 0 { return Ok(()); }
        let keep = remaining.min(count as u64) as usize;
        file.write_all(&buffer[..keep]).map_err(|_| "Could not save artifact.")?;
        if keep < count { return Err("Artifact exceeds size limit."); }
        remaining -= count as u64;
    }
}

fn safe_slug(slug: &str) -> bool {
    let expected = format!("github.com/{slug}");
    crate::aether::github_ci::repo_slug(&format!("https://{expected}.git")).as_deref() == Some(expected.as_str())
}

fn temp_path(root: &Path) -> PathBuf {
    root.join(format!(".compute-artifact-{}.zip", uuid::Uuid::new_v4().simple()))
}

fn create_private(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).read(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

#[cfg(test)]
#[path = "download/tests.rs"]
mod tests;
