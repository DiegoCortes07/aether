// The same digest the tests recompute; see `observer/build_id.rs`.
#[path = "src/observer/build_id/digest.rs"]
mod digest;

fn main() {
    // Any source change gives the observer and its clients a different build id.
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let id = digest::of_tree(&src).expect("hash src/ for the build id");
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rustc-env=AETHER_BUILD_ID={id}");
    // What the terminal host runs (launch argv, Gentle Shell extension and handoff): a client compares it with the
    // running host's before a launch, so a host left from another build never starts a session its own old way.
    let terminal = digest::of_tree(&src.join("terminal")).expect("hash src/terminal for the host build id");
    println!("cargo:rustc-env=AETHER_TERMINAL_BUILD_ID={terminal}");
    tauri_build::build()
}
