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

use super::evidence::{MAX_ARCHIVE_BYTES, MAX_EXPANDED_BYTES};
const RESERVE_BYTES: u64 = 512 * 1024 * 1024;
const REQUIRED_SPACE_MB: u64 = (MAX_ARCHIVE_BYTES + MAX_EXPANDED_BYTES + RESERVE_BYTES) / (1024 * 1024);
const TIMEOUT: Duration = Duration::from_secs(120);
pub(super) const SPACE: &str = "No hay espacio libre verificable suficiente para guardar y expandir el archivo de resultados (mínimo 712 MiB, incluida reserva). Libera espacio y vuelve a intentar.";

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
    preflight(root, destination)?;
    let path = temp_path(root);
    let mut file = create_private(&path).map_err(|_| "Could not create a private download file.")?;
    let secure_file = super::private::same_file(&path, &file)
        && file.metadata().is_ok_and(|meta| super::private::regular(&meta));
    if !secure_file {
        remove_if_same(&path, &file);
        drop(file);
        return Err("Could not create a private download file.".into());
    }
    let cleanup_file = file.try_clone().map_err(|_| {
        remove_if_same(&path, &file);
        "Could not create a private download file."
    })?;
    let route = format!("repos/{slug}/actions/artifacts/{artifact_id}/zip");
    let mut command = Command::new("gh");
    command.args(["api", "--hostname", "github.com", "--method", "GET", &route])
        .current_dir(root).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    crate::aether::workspace::pin_saved_gh(&mut command);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    let (job, mut child) = match crate::opencode_process::spawn_owned(&mut command) {
        Ok(result) => result,
        Err(_) => {
            remove_if_same(&path, &cleanup_file);
            return Err("GitHub CLI unavailable.".into());
        }
    };
    // spawn_owned supplies both pipes. Discard diagnostics, not just the filename:
    // credentials can appear anywhere in gh's stderr.
    let diagnostics = child.stderr.take().map(|mut pipe| thread::spawn(move || {
        let _ = io::copy(&mut pipe, &mut io::sink());
    }));
    let Some(mut stdout) = child.stdout.take() else {
        let _ = job.terminate(1);
        let _ = child.kill(); let _ = child.wait();
        remove_if_same(&path, &cleanup_file);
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
    let mut stream_result = None;
    let status = loop {
        if stream_result.is_none() {
            match receiver.try_recv() {
                Ok(result) => {
                    let failed = result.is_err();
                    stream_result = Some(result);
                    if failed {
                        let _ = job.terminate(1);
                        let _ = child.kill();
                        break child.wait().ok();
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    stream_result = Some(Err("Artifact download failed."));
                    let _ = job.terminate(1);
                    let _ = child.kill();
                    break child.wait().ok();
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if started.elapsed() < TIMEOUT => thread::sleep(Duration::from_millis(25)),
            Ok(None) => {
                timed_out = true;
                let _ = job.terminate(1);
                let _ = child.kill();
                break child.wait().ok();
            }
            Err(_) => {
                stream_result = Some(Err("Artifact download failed."));
                let _ = job.terminate(1);
                let _ = child.kill();
                break child.wait().ok();
            }
        }
    };
    drop(job); // Close descendants before joining readers, including inherited pipes.
    if let Some(reader) = diagnostics { let _ = reader.join(); }
    let _ = reader.join();
    if stream_result.is_none() { stream_result = receiver.try_recv().ok(); }
    let _ = child.wait();
    let result = match (timed_out, status, stream_result) {
        (true, _, _) => Err("Artifact download timed out."),
        (_, Some(status), Some(Ok(()))) if status.success() => Ok(()),
        (_, _, Some(Err(error))) => Err(error),
        _ => Err("Artifact download failed."),
    };
    if let Err(error) = result {
        remove_if_same(&path, &cleanup_file);
        return Err(error.into());
    }
    if !super::private::same_file(&path, &cleanup_file) {
        return Err("Could not confirm private archive identity.".into());
    }
    let checked = match super::evidence::validate_artifact(&path, api_digest, expected, destination) {
        Ok(checked) => checked,
        Err(_) => {
            remove_if_same(&path, &cleanup_file);
            return Err("Downloaded artifact did not pass evidence validation.".into());
        }
    };
    remove_if_same(&path, &cleanup_file);
    Ok(checked)
}

fn remove_if_same(path: &Path, file: &File) {
    if super::private::same_file(path, file) {
        let _ = fs::remove_file(path);
    }
}

fn preflight(root: &Path, destination: Option<&Path>) -> Result<(), String> {
    if !private_root(root) {
        return Err("Trusted download directory unavailable.".into());
    }
    if let Some(path) = destination {
        if !direct_child(root, path) {
            return Err("Choose a fresh private download destination.".into());
        }
        match fs::symlink_metadata(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            _ => return Err("Choose a fresh private download destination.".into()),
        }
    }
    if !enough_free_space(aether_worktrees::resources::sample(root).disk_free_mb) {
        return Err(SPACE.into());
    }
    Ok(())
}

fn private_root(root: &Path) -> bool {
    if !root.is_absolute() || !super::private::safe_dir(root) { return false; }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::symlink_metadata(root).is_ok_and(|meta| meta.permissions().mode() & 0o077 == 0)
    }
    #[cfg(not(unix))]
    { true }
}

fn direct_child(root: &Path, destination: &Path) -> bool {
    use std::path::Component;
    let Ok(relative) = destination.strip_prefix(root) else { return false; };
    let mut components = relative.components();
    matches!(components.next(), Some(Component::Normal(_))) && components.next().is_none()
}

fn enough_free_space(free_mb: Option<u64>) -> bool {
    free_mb.is_some_and(|free| free >= REQUIRED_SPACE_MB)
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
