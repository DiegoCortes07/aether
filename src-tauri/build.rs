// The same digest the tests recompute; see `observer/build_id.rs`.
#[path = "src/observer/build_id/digest.rs"]
mod digest;

fn main() {
    // Any source change gives the observer and its clients a different build id.
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let id = digest::of_tree(&src).expect("hash src/ for the build id");
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rustc-env=AETHER_BUILD_ID={id}");
    tauri_build::build()
}
