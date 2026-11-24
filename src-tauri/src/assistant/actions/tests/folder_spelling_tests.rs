//! Approved launch folders (`folders`) against links and spellings (independent verification of the feature): a saved
//! folder replaced by a directory junction asks again, other spellings of protected folders (trailing dot or blank, 8.3
//! short name, `\\?\` and `\\.\` prefixes, a data stream, slashes, case) are never saved nor approved, and every
//! spelling of an approved folder counts while the folders below and above it do not.
use super::*;
use std::path::Path;
use std::process::Command;

fn shown(path: &str) -> String {
    let real = Path::new(path).canonicalize().unwrap().to_string_lossy().into_owned();
    real.strip_prefix(r"\\?\").unwrap_or(&real).to_owned()
}

fn sub(base: &str, name: &str) -> String {
    let path = format!("{base}\\{name}");
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// A directory junction (no admin rights needed).
fn junction(link: &str, target: &str) -> bool {
    Command::new("cmd").args(["/C", "mklink", "/J", link, target]).output().is_ok_and(|o| o.status.success())
}

/// The 8.3 short name of `path`, when the volume generates one.
fn short(path: &str) -> Option<String> {
    use std::os::windows::process::CommandExt;
    let out = Command::new("cmd").raw_arg(format!("/C for %I in (\"{path}\") do @echo %~sI")).output().ok()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (!s.is_empty() && !s.eq_ignore_ascii_case(path)).then_some(s)
}

fn ctx<'a>(mem: &'a Memory, roots: &'a [String], saved: &'a [String]) -> AutoContext<'a> {
    AutoContext { settings: all_on(), memory: Some(mem), only_sessions: None, waiting: &[], roots, launch_folders: saved, confirm_only: false }
}

#[test]
fn a_saved_folder_replaced_by_a_junction_into_ssh_asks_again_and_is_never_saved() {
    let (base, root) = (dir(), dir());
    let roots = [root.clone()];
    let app = sub(&base, "app");
    let keys = sub(&base, ".ssh");
    let saved = [shown(&app)];
    assert_eq!(folders::approved(&app, &saved, &roots), Some(app.clone()));
    std::fs::remove_dir(&app).unwrap();
    assert!(junction(&app, &keys), "mklink /J");
    let approved = folders::approved(&app, &saved, &roots);
    let rememberable = folders::rememberable(&app, &roots);
    let (w, reg, mem) = (world(), Registry::new(), memory());
    let issued = reg.issue_with(&raw("term_spawn", &app, "claude"), &w, &[], &ctx(&mem, &roots, &saved), NOW).unwrap();
    let remembered = match &issued { Issued::Pending(p) => reg.remembered_folder(&p.token), Issued::Auto(_) => None };
    let _ = std::fs::remove_dir(&app);
    let _ = (std::fs::remove_dir_all(&base), std::fs::remove_dir_all(&root));
    assert_eq!(approved, None, "a link into .ssh never counts");
    assert_eq!(rememberable, Err(folders::PROTECTED));
    assert!(matches!(issued, Issued::Pending(_)), "it asks, whatever the switches say");
    assert_eq!(remembered, Some(Err(folders::PROTECTED)));
    assert!(w.log().is_empty());
}

#[test]
fn a_saved_folder_replaced_by_a_junction_to_another_plain_folder_asks_again_there_and_at_the_link() {
    let (base, root) = (dir(), dir());
    let roots = [root.clone()];
    let app = sub(&base, "app");
    let other = sub(&base, "other");
    let saved = [shown(&app)];
    std::fs::remove_dir(&app).unwrap();
    assert!(junction(&app, &other), "mklink /J");
    let via_link = folders::approved(&app, &saved, &roots);
    let never_approved = folders::approved(&other, &saved, &roots);
    let (w, reg, mem) = (world(), Registry::new(), memory());
    let issued = reg.issue_with(&raw("term_spawn", &other, "claude"), &w, &[], &ctx(&mem, &roots, &saved), NOW).unwrap();
    let ran_alone = matches!(issued, Issued::Auto(_));
    let _ = std::fs::remove_dir(&app);
    let _ = (std::fs::remove_dir_all(&base), std::fs::remove_dir_all(&root));
    assert_eq!(via_link, None, "the saved path now leads to a folder the user never approved");
    assert_eq!(never_approved, None, "{other} was never approved");
    assert!(!ran_alone, "an agent started alone in {other}, which the user never approved: {:?}", w.log());
}

#[test]
fn other_spellings_of_protected_folders_are_never_saved_nor_approved() {
    let (base, root) = (dir(), dir());
    let roots = [root.clone()];
    let keys = sub(&base, ".ssh");
    let local = sub(&sub(&base, "AppData"), "Local");
    let claude = sub(&base, ".claude");
    let mut spellings = vec![
        format!("{keys}."), format!("{keys} "), format!("{keys}. ."), format!("{keys}\\"), keys.replace('\\', "/"), keys.to_uppercase(),
        format!(r"\\?\{keys}"), local.replace(r"\AppData\", r"\AppData.\"), local.replace(r"\AppData\", r"\appdata \"), format!("{claude}."),
        format!(r"\\?\{local}"), format!(r"\\.\{keys}"), format!("{keys}::$DATA"),
    ];
    spellings.extend([&keys, &local, &claude].iter().filter_map(|p| short(p)));
    let saved = [shown(&keys), shown(&local), shown(&claude)];
    let results: Vec<(String, Result<String, &'static str>, Option<String>)> =
        spellings.iter().map(|s| (s.clone(), folders::rememberable(s, &roots), folders::approved(s, &saved, &roots))).collect();
    let _ = (std::fs::remove_dir_all(&base), std::fs::remove_dir_all(&root));
    for (spelled, remember, approved) in results {
        assert!(remember.is_err(), "{spelled:?} would be saved: {remember:?}");
        assert_eq!(approved, None, "{spelled:?} counts as approved");
    }
}

#[test]
fn any_spelling_of_an_approved_folder_counts_and_none_below_or_above_it() {
    let (base, root) = (dir(), dir());
    let roots = [root.clone()];
    let app = sub(&base, "app");
    let below = sub(&app, "inner");
    let saved = [shown(&app)];
    let mut spellings = vec![app.clone(), app.to_uppercase(), app.replace('\\', "/"), format!("{app}\\"), format!("  {app}  "), format!("{app}.")];
    spellings.extend(short(&app));
    let counted: Vec<(String, Option<String>)> = spellings.iter().map(|s| (s.clone(), folders::approved(s, &saved, &roots))).collect();
    let below_counts = folders::approved(&below, &saved, &roots);
    let above_counts = folders::approved(&base, &saved, &roots);
    let prefixed = folders::approved(&format!(r"\\?\{app}"), &saved, &roots);
    let _ = (std::fs::remove_dir_all(&base), std::fs::remove_dir_all(&root));
    for (spelled, approved) in counted { assert_eq!(approved.as_deref(), Some(spelled.trim()), "{spelled:?}"); }
    assert_eq!(below_counts, None);
    assert_eq!(above_counts, None);
    assert_eq!(prefixed, None, "a \\\\?\\ path is refused (it asks), never approved");
}
