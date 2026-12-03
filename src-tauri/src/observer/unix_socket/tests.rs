use super::*;
use crate::observer::data_root::DataRoot;
use crate::observer::ownership::Ownership;
use std::ffi::OsString;
use std::os::unix::fs::{symlink, FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::net::UnixListener;
use std::time::Instant;

/// A fresh base folder under the temp dir (never the user's runtime or data folders); removed on drop.
struct Base(PathBuf);
impl Base {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("aether-us-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    /// The (not yet created) socket folder.
    fn dir(&self) -> PathBuf { self.0.join("run") }
}
impl Drop for Base {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

fn mode(path: &Path) -> u32 { std::fs::symlink_metadata(path).unwrap().permissions().mode() & 0o777 }

const SHORT: Duration = Duration::from_millis(150);

fn pair(dir: &Path, label: &str) -> (LocalSocketEndpoint, SocketStream, SocketStream) {
    let mut endpoint = LocalSocketEndpoint::create_in(dir, label, None).unwrap();
    let client = SocketStream::connect_in(dir, label, DEFAULT_TIMEOUT).unwrap();
    let server = endpoint.accept(DEFAULT_TIMEOUT).unwrap();
    (endpoint, server, client)
}

/// An ownership guard over a fresh data root: the proof that this process may reclaim a stale socket.
fn guard() -> (crate::observer::ownership::Guard, Base) {
    let base = Base::new();
    let root = DataRoot::new(base.0.join("root")).unwrap();
    std::fs::create_dir_all(root.as_path()).unwrap();
    (Ownership::try_acquire(&root).unwrap().unwrap(), base)
}

#[test]
fn folder_is_created_0700_and_socket_0600() {
    let base = Base::new();
    let endpoint = LocalSocketEndpoint::create_in(&base.dir(), "t-modes", None).unwrap();
    let path = socket_path_in(&base.dir(), "t-modes").unwrap();
    assert_eq!(mode(&base.dir()), 0o700);
    assert_eq!(mode(&path), 0o600);
    assert!(std::fs::symlink_metadata(&path).unwrap().file_type().is_socket());
    drop(endpoint);
}

#[test]
fn creation_tightens_a_restrictive_umask_neutral_folder_it_made_itself() {
    // The folder is made by this call, so it ends exactly 0700 whatever the process umask was.
    let base = Base::new();
    let _endpoint = LocalSocketEndpoint::create_in(&base.dir(), "t-umask", None).unwrap();
    assert_eq!(mode(&base.dir()), 0o700);
}

#[test]
fn a_symlinked_folder_is_refused_by_server_and_client() {
    let base = Base::new();
    let real = base.0.join("real");
    std::fs::create_dir(&real).unwrap();
    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o700)).unwrap();
    symlink(&real, base.dir()).unwrap();
    let error = LocalSocketEndpoint::create_in(&base.dir(), "t-link", None).err().unwrap();
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    let error = SocketStream::connect_in(&base.dir(), "t-link", SHORT).err().unwrap();
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    assert_eq!(std::fs::read_dir(&real).unwrap().count(), 0, "nothing may be created behind the link");
}

/// The folder is Aether's own (`.../aether`, which other parts of Aether may have made `0755`): the serving side tightens it
/// to `0700` and uses it. A client never loosens or tightens anything: it only refuses.
#[test]
fn a_folder_of_ours_with_group_or_other_bits_is_tightened_by_the_server_and_refused_by_a_client() {
    for bits in [0o750, 0o770, 0o705, 0o707, 0o755, 0o701] {
        let base = Base::new();
        std::fs::create_dir(base.dir()).unwrap();
        std::fs::set_permissions(base.dir(), std::fs::Permissions::from_mode(bits)).unwrap();
        let error = SocketStream::connect_in(&base.dir(), "t-bits", SHORT).err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied, "{bits:o}");
        assert_eq!(mode(&base.dir()), bits, "a client must not chmod: {bits:o}");
        let mut endpoint = LocalSocketEndpoint::create_in(&base.dir(), "t-bits", None).unwrap_or_else(|e| panic!("{bits:o}: {e}"));
        assert_eq!(mode(&base.dir()), 0o700, "{bits:o}");
        let _client = SocketStream::connect_in(&base.dir(), "t-bits", DEFAULT_TIMEOUT).unwrap();
        assert!(endpoint.accept(DEFAULT_TIMEOUT).is_ok(), "the tightened folder is used");
    }
}

#[test]
fn the_server_never_tightens_a_symlink_or_what_it_points_at() {
    let base = Base::new();
    let real = base.0.join("real");
    std::fs::create_dir(&real).unwrap();
    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o755)).unwrap();
    symlink(&real, base.dir()).unwrap();
    let error = LocalSocketEndpoint::create_in(&base.dir(), "t-lnk", None).err().unwrap();
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    assert_eq!(mode(&real), 0o755, "the link's target is not ours to chmod");
    assert_eq!(std::fs::read_dir(&real).unwrap().count(), 0);
}

#[test]
fn the_server_refuses_a_file_in_place_of_the_folder_and_leaves_it_alone() {
    let base = Base::new();
    std::fs::write(base.dir(), b"x").unwrap();
    std::fs::set_permissions(base.dir(), std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(LocalSocketEndpoint::create_in(&base.dir(), "t-file2", None).err().unwrap().kind(), io::ErrorKind::PermissionDenied);
    assert_eq!(mode(&base.dir()), 0o644);
}

#[test]
fn a_folder_of_another_user_is_never_tightened() {
    // The decision is pure: only a real directory owned by us may be tightened (a test cannot own a folder as another user).
    let own = 1000;
    assert!(may_tighten(true, false, own, 0o40755, own));
    assert!(!may_tighten(true, false, own + 1, 0o40755, own), "another user's folder");
    assert!(!may_tighten(true, true, own, 0o40755, own), "a symlink");
    assert!(!may_tighten(false, false, own, 0o100644, own), "not a directory");
    assert!(!may_tighten(true, false, own, 0o40700, own), "nothing to tighten");
}

#[test]
fn a_regular_file_in_place_of_the_folder_is_refused() {
    let base = Base::new();
    std::fs::write(base.dir(), b"not a folder").unwrap();
    let error = LocalSocketEndpoint::create_in(&base.dir(), "t-file", None).err().unwrap();
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    let error = SocketStream::connect_in(&base.dir(), "t-file", SHORT).err().unwrap();
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    assert_eq!(std::fs::read(base.dir()).unwrap(), b"not a folder");
}

#[test]
fn folder_policy_refuses_everything_but_an_own_private_directory() {
    let own = 1000;
    assert_eq!(folder_problem(true, false, own, 0o40700, own), None);
    assert_eq!(folder_problem(true, false, own, 0o40500, own), None);
    assert!(folder_problem(true, false, 0, 0o40700, own).is_some(), "owned by another user");
    assert!(folder_problem(true, false, own + 1, 0o40700, own).is_some());
    assert!(folder_problem(true, true, own, 0o40700, own).is_some(), "symlink");
    assert!(folder_problem(false, false, own, 0o100700, own).is_some(), "not a directory");
    for bits in [0o40710, 0o40701, 0o40770, 0o40777, 0o40750, 0o40755] {
        assert!(folder_problem(true, false, own, bits, own).is_some(), "{bits:o}");
    }
}

#[test]
fn peer_allowed_only_for_the_same_user() {
    assert!(peer_allowed(1000, 1000));
    assert!(!peer_allowed(0, 1000));
    assert!(!peer_allowed(1001, 1000));
    assert!(!peer_allowed(1000, 0));
    assert!(peer_allowed(0, 0));
}

#[test]
fn a_same_user_round_trip_is_accepted_on_both_ends() {
    let base = Base::new();
    let (_endpoint, mut server, mut client) = pair(&base.dir(), "t-trip");
    server.verify_peer_user().unwrap();
    client.verify_peer_user().unwrap();
    client.write_all(b"ping").unwrap();
    let mut got = [0; 4];
    server.read_exact(&mut got).unwrap();
    assert_eq!(&got, b"ping");
    server.write_all(b"pong").unwrap();
    client.read_exact(&mut got).unwrap();
    assert_eq!(&got, b"pong");
}

#[test]
fn peer_credentials_name_this_process_user() {
    let base = Base::new();
    let (_endpoint, server, client) = pair(&base.dir(), "t-cred");
    let own = unsafe { libc::geteuid() };
    assert_eq!(server.peer_uid().unwrap(), own);
    assert_eq!(client.peer_uid().unwrap(), own);
}

#[test]
fn accept_times_out_with_timed_out_and_keeps_listening() {
    let base = Base::new();
    let mut endpoint = LocalSocketEndpoint::create_in(&base.dir(), "t-accept", None).unwrap();
    let started = Instant::now();
    let error = endpoint.accept(SHORT).err().unwrap();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    assert!(started.elapsed() >= SHORT / 2 && started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
    let _client = SocketStream::connect_in(&base.dir(), "t-accept", DEFAULT_TIMEOUT).unwrap();
    assert!(endpoint.accept(DEFAULT_TIMEOUT).is_ok(), "still listening after a timeout");
}

#[test]
fn read_times_out_with_timed_out_and_the_stream_stays_usable() {
    let base = Base::new();
    let mut endpoint = LocalSocketEndpoint::create_in(&base.dir(), "t-read", None).unwrap();
    let mut client = SocketStream::connect_in(&base.dir(), "t-read", SHORT).unwrap();
    let mut server = endpoint.accept(SHORT).unwrap();
    let started = Instant::now();
    let error = server.read(&mut [0; 8]).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    assert!(started.elapsed() >= SHORT / 2 && started.elapsed() < Duration::from_secs(3));
    let error = client.read(&mut [0; 8]).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut, "the client end carries its own deadline");
    client.write_all(b"x").unwrap();
    assert_eq!(server.read(&mut [0; 8]).unwrap(), 1);
}

#[test]
fn write_times_out_with_timed_out_when_the_peer_never_reads() {
    let base = Base::new();
    let mut endpoint = LocalSocketEndpoint::create_in(&base.dir(), "t-write", None).unwrap();
    let _client = SocketStream::connect_in(&base.dir(), "t-write", SHORT).unwrap();
    let mut server = endpoint.accept(SHORT).unwrap();
    let chunk = [7u8; 4096];
    let started = Instant::now();
    let error = loop {
        match server.write(&chunk) {
            Ok(_) => assert!(started.elapsed() < Duration::from_secs(20), "the buffer never filled"),
            Err(error) => break error,
        }
    };
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
}

#[test]
fn a_closed_peer_reads_as_end_of_stream_and_an_empty_read_is_zero() {
    let base = Base::new();
    let (_endpoint, mut server, client) = pair(&base.dir(), "t-eof");
    assert_eq!(server.read(&mut []).unwrap(), 0);
    drop(client);
    assert_eq!(server.read(&mut [0; 8]).unwrap(), 0);
}

#[test]
fn writing_to_a_closed_peer_is_an_error_not_a_signal() {
    let base = Base::new();
    let (_endpoint, mut server, client) = pair(&base.dir(), "t-pipe");
    drop(client);
    let mut failed = false;
    for _ in 0..50 {
        if server.write(b"data").is_err() { failed = true; break; }
    }
    assert!(failed, "a write to a closed peer must fail (and must not kill the process with SIGPIPE)");
}

#[test]
fn a_second_accept_waits_until_the_previous_stream_is_gone() {
    let base = Base::new();
    let (mut endpoint, server, _client) = pair(&base.dir(), "t-lease");
    assert!(endpoint.accept(SHORT).is_err(), "one connection at a time");
    drop(server);
    let _again = SocketStream::connect_in(&base.dir(), "t-lease", DEFAULT_TIMEOUT).unwrap();
    assert!(endpoint.accept(DEFAULT_TIMEOUT).is_ok());
    endpoint.reset().unwrap();
}

#[test]
fn a_path_longer_than_sun_path_is_a_clear_error_and_creates_nothing() {
    let base = Base::new();
    let long = base.0.join("d".repeat(200));
    let error = socket_path_in(&long, "t-long").unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    assert!(error.to_string().contains("too long"), "{error}");
    let error = LocalSocketEndpoint::create_in(&long, "t-long", None).err().unwrap();
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    let error = SocketStream::connect_in(&long, "t-long", SHORT).err().unwrap();
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    assert!(!long.exists());
    // One byte under the limit still works (the NUL terminator is counted).
    let room = sun_path_capacity() - 1;
    let name = format!("observer-{}.sock", "x");
    let fill = room - base.0.join("a").as_os_str().len() - 1 - name.len();
    let exact = base.0.join("a".repeat(1 + fill));
    assert_eq!(socket_path_in(&exact, "x").unwrap().as_os_str().len(), room);
    let over = base.0.join("a".repeat(2 + fill));
    assert!(socket_path_in(&over, "x").is_err());
}

#[test]
fn invalid_labels_are_refused_before_any_os_call() {
    let base = Base::new();
    for label in ["", "a/b", "..", "a.b", "a b", &"x".repeat(97)] {
        let error = socket_path_in(&base.dir(), label).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{label:?}");
        assert_eq!(LocalSocketEndpoint::create_in(&base.dir(), label, None).err().unwrap().kind(), io::ErrorKind::InvalidInput);
        assert_eq!(SocketStream::connect_in(&base.dir(), label, SHORT).err().unwrap().kind(), io::ErrorKind::InvalidInput);
    }
    assert!(!base.dir().exists());
    assert!(socket_path_in(Path::new("/t"), &"x".repeat(64)).is_ok(), "a long label still fits a short folder");
}

#[test]
fn the_socket_path_spells_the_label_under_the_runtime_folder_and_falls_back_without_xdg_runtime_dir() {
    let env = |vars: &'static [(&'static str, &'static str)]| move |name: &str| vars.iter().find(|(k, _)| *k == name).map(|(_, v)| OsString::from(*v));
    let with_xdg = env(&[("XDG_RUNTIME_DIR", "/run/user/1000"), ("HOME", "/home/u")]);
    assert_eq!(socket_path_from(&with_xdg, "v1-ab").unwrap(), PathBuf::from("/run/user/1000/aether/observer-v1-ab.sock"));
    for unset in [env(&[("HOME", "/home/u")]), env(&[("XDG_RUNTIME_DIR", ""), ("HOME", "/home/u")]), env(&[("XDG_RUNTIME_DIR", "relative"), ("HOME", "/home/u")])] {
        assert_eq!(socket_path_from(&unset, "v1-ab").unwrap(), PathBuf::from("/home/u/.local/state/aether/observer-v1-ab.sock"));
    }
    let state = env(&[("XDG_STATE_HOME", "/state"), ("HOME", "/home/u")]);
    assert_eq!(socket_path_from(&state, "v1-ab").unwrap(), PathBuf::from("/state/aether/observer-v1-ab.sock"));
    assert_eq!(socket_path_from(&env(&[]), "v1-ab").unwrap_err().kind(), io::ErrorKind::NotFound);
}

/// Binds and drops a listener without removing the file: what a killed observer leaves behind.
fn leave_stale(path: &Path) {
    drop(UnixListener::bind(path).unwrap());
    assert!(std::fs::symlink_metadata(path).unwrap().file_type().is_socket());
}

#[test]
fn a_stale_socket_is_replaced_only_by_the_holder_of_the_ownership_lock() {
    let base = Base::new();
    let dir = base.dir();
    std::fs::create_dir(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let path = socket_path_in(&dir, "t-stale").unwrap();
    leave_stale(&path);
    let before = std::fs::symlink_metadata(&path).unwrap().ino();
    // A second name keeps the stale inode allocated: once unlinked, ext4 and tmpfs may hand the same inode number to
    // the new socket, which would make the comparison below say "not replaced" although it was.
    let witness = dir.join("stale-witness");
    std::fs::hard_link(&path, &witness).unwrap();

    let error = LocalSocketEndpoint::create_in(&dir, "t-stale", None).err().unwrap();
    assert_eq!(error.kind(), io::ErrorKind::AddrInUse, "without the lock the path is not ours to unlink");
    assert_eq!(std::fs::symlink_metadata(&path).unwrap().ino(), before);

    let (owner, _root) = guard();
    let mut endpoint = LocalSocketEndpoint::create_in(&dir, "t-stale", Some(&owner)).unwrap();
    assert_ne!(std::fs::symlink_metadata(&path).unwrap().ino(), before, "the stale file was replaced");
    assert_eq!(std::fs::symlink_metadata(&witness).unwrap().ino(), before, "the stale socket was unlinked, not reused");
    assert_eq!(mode(&path), 0o600);
    let _client = SocketStream::connect_in(&dir, "t-stale", DEFAULT_TIMEOUT).unwrap();
    assert!(endpoint.accept(DEFAULT_TIMEOUT).is_ok());
}

#[test]
fn a_live_socket_is_never_unlinked_by_a_second_endpoint_even_with_the_lock() {
    let base = Base::new();
    let first = LocalSocketEndpoint::create_in(&base.dir(), "t-live", None).unwrap();
    let path = socket_path_in(&base.dir(), "t-live").unwrap();
    let ino = std::fs::symlink_metadata(&path).unwrap().ino();
    let (owner, _root) = guard();
    for proof in [None, Some(&owner)] {
        let error = LocalSocketEndpoint::create_in(&base.dir(), "t-live", proof).err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::AddrInUse);
        assert_eq!(std::fs::symlink_metadata(&path).unwrap().ino(), ino, "the live observer's socket stays");
    }
    let mut first = first;
    let _client = SocketStream::connect_in(&base.dir(), "t-live", DEFAULT_TIMEOUT).unwrap();
    assert!(first.accept(DEFAULT_TIMEOUT).is_ok(), "the first endpoint was not disturbed");
}

#[test]
fn only_a_socket_is_ever_removed_as_stale() {
    let base = Base::new();
    let dir = base.dir();
    std::fs::create_dir(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let path = socket_path_in(&dir, "t-notsock").unwrap();
    let (owner, _root) = guard();
    std::fs::write(&path, b"precious").unwrap();
    assert!(LocalSocketEndpoint::create_in(&dir, "t-notsock", Some(&owner)).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"precious");
    std::fs::remove_file(&path).unwrap();
    let elsewhere = base.0.join("elsewhere");
    std::fs::write(&elsewhere, b"target").unwrap();
    symlink(&elsewhere, &path).unwrap();
    assert!(LocalSocketEndpoint::create_in(&dir, "t-notsock", Some(&owner)).is_err());
    assert!(std::fs::symlink_metadata(&path).unwrap().file_type().is_symlink());
    assert_eq!(std::fs::read(&elsewhere).unwrap(), b"target");
}

#[test]
fn the_owner_removes_its_own_socket_on_drop_but_never_a_replacement() {
    let base = Base::new();
    let endpoint = LocalSocketEndpoint::create_in(&base.dir(), "t-drop", None).unwrap();
    let path = socket_path_in(&base.dir(), "t-drop").unwrap();
    drop(endpoint);
    assert!(!path.exists(), "no socket file after a clean exit");

    let endpoint = LocalSocketEndpoint::create_in(&base.dir(), "t-drop", None).unwrap();
    std::fs::remove_file(&path).unwrap();
    let replacement = UnixListener::bind(&path).unwrap();
    drop(endpoint);
    assert!(std::fs::symlink_metadata(&path).unwrap().file_type().is_socket(), "another file at the path is not ours to remove");
    drop(replacement);
}

#[test]
fn the_client_distinguishes_missing_stale_and_foreign_paths() {
    let base = Base::new();
    assert_eq!(SocketStream::connect_in(&base.dir(), "t-none", SHORT).err().unwrap().kind(), io::ErrorKind::NotFound, "no folder");
    std::fs::create_dir(base.dir()).unwrap();
    std::fs::set_permissions(base.dir(), std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(SocketStream::connect_in(&base.dir(), "t-none", SHORT).err().unwrap().kind(), io::ErrorKind::NotFound, "no socket");
    let path = socket_path_in(&base.dir(), "t-none").unwrap();
    leave_stale(&path);
    assert_eq!(SocketStream::connect_in(&base.dir(), "t-none", SHORT).err().unwrap().kind(), io::ErrorKind::ConnectionRefused, "stale socket");
    std::fs::remove_file(&path).unwrap();
    std::fs::write(&path, b"x").unwrap();
    assert_eq!(SocketStream::connect_in(&base.dir(), "t-none", SHORT).err().unwrap().kind(), io::ErrorKind::PermissionDenied, "not a socket");
}

#[test]
fn a_connect_to_a_full_backlog_times_out_instead_of_blocking() {
    let base = Base::new();
    let dir = base.dir();
    let _endpoint = LocalSocketEndpoint::create_in(&dir, "t-busy", None).unwrap();
    let started = Instant::now();
    let mut held = Vec::new();
    let error = loop {
        match SocketStream::connect_in(&dir, "t-busy", SHORT) {
            Ok(stream) => held.push(stream),
            Err(error) => break error,
        }
        assert!(held.len() < 5000 && started.elapsed() < Duration::from_secs(60), "the backlog never filled");
    };
    assert_eq!(error.kind(), io::ErrorKind::TimedOut, "same kind as a busy pipe on Windows");
}
