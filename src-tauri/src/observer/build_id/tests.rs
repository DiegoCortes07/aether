use super::*;
use std::fs;
use std::path::PathBuf;

struct Tree(PathBuf);
impl Tree {
    fn new() -> Self {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("build-id-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(path.join("sub")).unwrap();
        Self(path)
    }
    fn put(&self, rel: &str, text: &str) { fs::write(self.0.join(rel), text).unwrap(); }
    fn id(&self) -> String { digest::of_tree(&self.0).unwrap() }
}
impl Drop for Tree {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

#[test]
fn the_build_id_is_sixteen_lowercase_hex_digits() {
    assert_eq!(BUILD_ID.len(), 16);
    assert!(BUILD_ID.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)), "{BUILD_ID}");
}

#[test]
fn the_build_id_is_the_digest_of_the_source_tree_it_was_built_from() {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    assert_eq!(digest::of_tree(&src).unwrap(), BUILD_ID);
}

#[test]
fn the_terminal_host_build_id_is_the_digest_of_the_terminal_sources_only() {
    let terminal = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src").join("terminal");
    assert_eq!(digest::of_tree(&terminal).unwrap(), crate::terminal::HOST_BUILD_ID);
    assert_ne!(crate::terminal::HOST_BUILD_ID, BUILD_ID, "a change elsewhere in the app does not make a running host stale");
}

#[test]
fn the_digest_changes_with_content_and_with_the_set_of_files() {
    let tree = Tree::new();
    tree.put("a.rs", "one");
    tree.put("sub/b.rs", "two");
    let base = tree.id();
    assert_eq!(base, tree.id(), "stable for an unchanged tree");
    tree.put("sub/b.rs", "twp");
    let edited = tree.id();
    assert_ne!(edited, base);
    tree.put("c.rs", "");
    assert_ne!(tree.id(), edited);
}

#[test]
fn the_digest_does_not_depend_on_the_order_files_were_created_in() {
    let (one, two) = (Tree::new(), Tree::new());
    one.put("a.rs", "x"); one.put("sub/b.rs", "y");
    two.put("sub/b.rs", "y"); two.put("a.rs", "x");
    assert_eq!(one.id(), two.id());
}

#[test]
fn moving_content_between_files_changes_the_digest() {
    let (one, two) = (Tree::new(), Tree::new());
    one.put("a.rs", "x"); one.put("b.rs", "y");
    two.put("a.rs", "y"); two.put("b.rs", "x");
    assert_ne!(one.id(), two.id());
}
