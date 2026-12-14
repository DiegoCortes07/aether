// The same digest the tests recompute; see `observer/build_id.rs`.
#[path = "src/observer/build_id/digest.rs"]
mod digest;
// The version label from git's commit count; see `version.rs`.
#[path = "src/version/label.rs"]
mod label;

fn main() {
    // Any source change gives the observer and its clients a different build id.
    // A shared target can reuse a build-script binary compiled in a sibling
    // worktree. Hash the checkout Cargo is building now, not the binary's origin.
    let src = std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR")
        .expect("Cargo must identify the current package directory")).join("src");
    let id = digest::of_tree(&src).expect("hash src/ for the build id");
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rustc-env=AETHER_BUILD_ID={id}");
    // What the terminal host runs (launch argv, Gentle Shell extension and handoff): a client compares it with the
    // running host's before a launch, so a host left from another build never starts a session its own old way.
    let terminal = digest::of_tree(&src.join("terminal")).expect("hash src/terminal for the host build id");
    println!("cargo:rustc-env=AETHER_TERMINAL_BUILD_ID={terminal}");
    version();
}

/// `AETHER_VERSION`: Cargo.toml's major and minor and, as the patch, the commits after `label::BASE_COMMITS`. Without
/// git or its history, Cargo.toml's own version. Reruns when HEAD moves: a commit appends to HEAD's reflog.
fn version() {
    let git = |args: &[&str]| {
        std::process::Command::new("git").args(args).current_dir(env!("CARGO_MANIFEST_DIR")).output().ok()
            .filter(|out| out.status.success()).map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
    };
    for path in ["HEAD", "logs/HEAD"] {
        if let Some(file) = git(&["rev-parse", "--path-format=absolute", "--git-path", path]) {
            println!("cargo:rerun-if-changed={file}");
        }
    }
    let package = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
    let version = match git(&["rev-list", "--count", "HEAD"]).as_deref().and_then(label::parse_count) {
        Some(commits) => label::label(&std::env::var("CARGO_PKG_VERSION_MAJOR").unwrap_or_default(), &std::env::var("CARGO_PKG_VERSION_MINOR").unwrap_or_default(), commits),
        None => package,
    };
    println!("cargo:rustc-env=AETHER_VERSION={version}");
}
