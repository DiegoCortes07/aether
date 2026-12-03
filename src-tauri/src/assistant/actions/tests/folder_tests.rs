//! Approved launch folders (`folders`): a start outside the roots asks once and carries the folder a yes would save;
//! once saved, later starts in that same folder count as starts inside a root; keys, agent data, AppData, system,
//! network, broad and root folders are never saved, and a saved folder that became one of them asks again.
use super::*;

fn ctx<'a>(mem: &'a Memory, settings: AutonomySettings, roots: &'a [String], saved: &'a [String], confirm_only: bool) -> AutoContext<'a> {
    AutoContext { settings, memory: Some(mem), only_sessions: None, waiting: &[], roots, launch_folders: saved, confirm_only }
}

/// The folder as `folders` saves it: its real path, without the `\\?\` prefix.
fn shown(path: &str) -> String {
    let real = std::path::Path::new(path).canonicalize().unwrap().to_string_lossy().into_owned();
    real.strip_prefix(r"\\?\").unwrap_or(&real).to_owned()
}

fn sub(base: &str, name: &str) -> String {
    let path = format!("{base}{SEP}{name}");
    std::fs::create_dir_all(&path).unwrap();
    path
}

#[test]
fn a_start_outside_the_roots_asks_and_carries_its_folder_and_once_saved_that_folder_starts_like_one_inside_a_root() {
    let (w, reg, mem) = (world(), Registry::new(), memory());
    let (outside, root) = (dir(), dir());
    let roots = [root.clone()];
    let spawn = raw("term_spawn", &outside, "claude");
    // Not saved yet: it waits for the yes whatever the switches say, and the pending start carries what a yes saves.
    let Issued::Pending(asked) = reg.issue_with(&spawn, &w, &[], &ctx(&mem, all_on(), &roots, &[], false), NOW).unwrap() else { panic!("asks first") };
    assert_eq!(reg.remembered_folder(&asked.token), Some(Ok(shown(&outside))));
    // The registry itself never saves: running that token (as a code-authorized caller would) leaves nothing saved.
    assert!(reg.execute(&asked.token, &asked.proposal, &w, Some(&mem), NOW + 1).is_ok());
    assert!(mem.aether_launch_folders().is_empty(), "only the user's yes on the card saves a folder (Assistant::execute_user_approved)");
    assert_eq!(reg.remembered_folder(&asked.token), None, "a used token carries nothing");

    // Saved: with automatic starts switched on it starts alone, as inside a root, and carries nothing to save again.
    let saved = [shown(&outside)];
    let Issued::Auto(done) = reg.issue_with(&spawn, &w, &[], &ctx(&mem, all_on(), &roots, &saved, false), NOW).unwrap() else { panic!("starts like inside a root") };
    assert_eq!(done.status, "ok");
    // With the switches off, or from a caller that wants the yes, it waits, as inside a root.
    for c in [ctx(&mem, AutonomySettings::default(), &roots, &saved, false), ctx(&mem, all_on(), &roots, &saved, true)] {
        let Issued::Pending(p) = reg.issue_with(&spawn, &w, &[], &c, NOW).unwrap() else { panic!("the switches still decide") };
        assert_eq!(reg.remembered_folder(&p.token), None, "a saved folder is not saved again");
    }
    // Any spelling of the same folder counts, and the agent starts where the user named it.
    let spelled = spelled_another_way(&outside);
    let Issued::Auto(again) = reg.issue_with(&raw("term_spawn", &spelled, "claude"), &w, &[], &ctx(&mem, all_on(), &roots, &saved, false), NOW).unwrap() else { panic!("{spelled}") };
    assert_eq!(again.proposal.target_session, spelled);
    // Only that folder: one below it asks, and would be saved on its own.
    let below = sub(&outside, "sub");
    let Issued::Pending(p) = reg.issue_with(&raw("term_spawn", &below, "claude"), &w, &[], &ctx(&mem, all_on(), &roots, &saved, false), NOW).unwrap() else { panic!("a folder below asks") };
    assert_eq!(reg.remembered_folder(&p.token), Some(Ok(shown(&below))));
    // A working root itself still always asks, is never saved even when its path was saved, and its card and reply say
    // nothing of this (it carries nothing).
    let with_root = [shown(&root)];
    let Issued::Pending(p) = reg.issue_with(&raw("term_spawn", &root, "claude"), &w, &[], &ctx(&mem, all_on(), &roots, &with_root, false), NOW).unwrap() else { panic!("a root always asks") };
    assert_eq!(reg.remembered_folder(&p.token), None);
    // Inside a root nothing changes: it starts alone with the switches on and carries nothing to save.
    let inside = sub(&root, "proyecto");
    assert!(matches!(reg.issue_with(&raw("term_spawn", &inside, "claude"), &w, &[], &ctx(&mem, all_on(), &roots, &[], false), NOW).unwrap(), Issued::Auto(_)));
    assert_eq!(w.log().len(), 4, "the yes-less starts above, and nothing else: {:?}", w.log());
    let _ = (std::fs::remove_dir_all(outside), std::fs::remove_dir_all(root));
}

#[test]
fn keys_agent_data_appdata_system_network_broad_and_root_folders_are_never_saved() {
    let (base, root) = (dir(), dir());
    let roots = [root.clone()];
    assert_eq!(folders::rememberable(&base, &roots), Ok(shown(&base)), "a plain folder outside the roots");
    for name in [".ssh", ".claude", ".codex", "AppData", ".gentle-shell", ".git", ".aws"] {
        let protected = sub(&base, name);
        assert_eq!(folders::rememberable(&protected, &roots), Err(folders::PROTECTED), "{protected}");
        let inner = sub(&protected, "proyecto");
        assert_eq!(folders::rememberable(&inner, &roots), Err(folders::PROTECTED), "below a protected folder: {inner}");
    }
    // A system folder: `C:\Windows` here, the twelve Unix directories in `unix_system_dirs` below.
    #[cfg(windows)]
    assert_eq!(folders::rememberable(r"C:\Windows", &roots), Err(folders::PROTECTED), "a system folder");
    for network in [r"\\servidor\compartida\proyecto", "//servidor/compartida"] {
        assert_eq!(folders::rememberable(network, &roots), Err(folders::NETWORK), "{network}");
    }
    let drive = std::path::Path::new(&base).ancestors().last().unwrap().to_string_lossy().into_owned();
    assert_eq!(folders::rememberable(&drive, &roots), Err(folders::BROAD), "a whole drive: {drive}");
    if let Ok(home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
        assert_eq!(folders::rememberable(&home, &roots), Err(folders::BROAD), "the home folder");
    }
    assert_eq!(folders::rememberable(&root, &roots), Err(folders::ROOT), "a root itself");
    let parent = std::path::Path::new(&root).parent().unwrap().to_string_lossy().into_owned();
    assert_eq!(folders::rememberable(&parent, &roots), Err(folders::HOLDS_ROOT), "a folder that holds a root");
    assert_eq!(folders::rememberable(&sub(&root, "dentro"), &roots), Err(folders::INSIDE_ROOT));
    for ambiguous in ["proyecto".to_owned(), format!("{base}{SEP}..{SEP}otra"), format!("{base}\u{202E}"), String::new()] {
        assert_eq!(folders::rememberable(&ambiguous, &roots), Err(folders::AMBIGUOUS), "{ambiguous:?}");
    }
    assert_eq!(folders::rememberable(&format!("{base}{SEP}no-existe"), &roots), Err(folders::UNAVAILABLE));
    let _ = (std::fs::remove_dir_all(base), std::fs::remove_dir_all(root));
}

#[test]
fn a_saved_folder_that_became_protected_a_root_or_holds_one_asks_again() {
    let (base, root) = (dir(), dir());
    let saved = [shown(&base)];
    assert_eq!(folders::approved(&base, &saved, std::slice::from_ref(&root)), Some(base.clone()));
    assert_eq!(folders::approved(&base, &saved, std::slice::from_ref(&base)), None, "it is a root now");
    let inner_root = sub(&base, "raiz");
    assert_eq!(folders::approved(&base, &saved, &[inner_root]), None, "it holds a root now");
    let keys = sub(&base, ".ssh");
    assert_eq!(folders::approved(&keys, &[shown(&keys)], std::slice::from_ref(&root)), None, "a protected folder never counts, even saved");
    assert_eq!(folders::approved(&base, &[], std::slice::from_ref(&root)), None, "nothing saved");
    std::fs::remove_dir_all(&base).unwrap();
    assert_eq!(folders::approved(&base, &saved, std::slice::from_ref(&root)), None, "a deleted folder");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_revocation_finds_the_saved_folder_by_any_spelling_and_also_when_it_no_longer_exists() {
    let base = dir();
    let gone = if cfg!(windows) { r"C:\ya\no\existe" } else { "/ya/no/existe" }.to_owned();
    let saved = vec![shown(&base), gone.clone()];
    assert_eq!(folders::find(&spelled_another_way(&base), &saved), Some(shown(&base)));
    #[cfg(windows)]
    {
        assert_eq!(folders::find("c:/ya/no/existe/", &saved), Some(gone.clone()));
        assert_eq!(folders::find(r"C:\otra", &saved), None);
    }
    #[cfg(unix)]
    {
        assert_eq!(folders::find("/ya/no/existe/", &saved), Some(gone.clone()));
        assert_eq!(folders::find("/YA/NO/EXISTE", &saved), None, "letter case counts on Unix");
        assert_eq!(folders::find("/otra", &saved), None);
    }
    assert_eq!(folders::find("  ", &saved), None);
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn saving_and_revoking_a_folder_is_audited_once_each_and_a_repeat_writes_nothing() {
    let mem = memory();
    assert!(mem.aether_launch_folders().is_empty());
    assert_eq!(mem.aether_add_launch_folder(r"C:\Users\u\Documents\app", 10), Ok(true));
    assert_eq!(mem.aether_add_launch_folder(r"C:\Users\u\Documents\app", 11), Ok(false), "already saved");
    assert_eq!(mem.aether_add_launch_folder(r"D:\trabajo", 12), Ok(true));
    assert_eq!(mem.aether_launch_folders(), [r"C:\Users\u\Documents\app".to_owned(), r"D:\trabajo".to_owned()], "oldest first");
    assert!(mem.aether_roots().is_empty(), "the roots are not touched");
    assert_eq!(mem.aether_remove_launch_folder(r"C:\Users\u\Documents\app", 13), Ok(true));
    assert_eq!(mem.aether_remove_launch_folder(r"C:\Users\u\Documents\app", 14), Ok(false), "already revoked");
    assert_eq!(mem.aether_launch_folders(), [r"D:\trabajo".to_owned()]);
    let rows: Vec<(String, String, bool)> = mem.audit_list(10).into_iter().map(|a| (a.action_kind, a.payload, a.approved_by_user)).collect();
    let kinds: Vec<&str> = rows.iter().map(|(k, _, _)| k.as_str()).collect();
    assert_eq!(kinds.iter().filter(|k| **k == "aether_launch_folder_add").count(), 2, "{rows:?}");
    assert_eq!(kinds.iter().filter(|k| **k == "aether_launch_folder_remove").count(), 1, "{rows:?}");
    assert!(rows.iter().all(|(_, payload, approved)| *approved && payload.contains(':')), "the path, nothing else: {rows:?}");
}

#[cfg(unix)]
mod unix_system_dirs {
    use super::*;
    use crate::platform_paths::UNIX_SYSTEM_DIRS;

    #[test]
    fn each_system_directory_and_anything_below_it_is_never_saved() {
        let roots = [dir()];
        for name in UNIX_SYSTEM_DIRS {
            for folder in [format!("/{name}"), format!("/{name}/"), format!("/{name}/child"), format!("/{name}/a/b")] {
                assert_eq!(folders::rememberable(&folder, &roots), Err(folders::PROTECTED), "{folder}");
            }
        }
        // `..` is refused as ambiguous before the folder is read, so it cannot hide one either.
        assert_eq!(folders::rememberable("/tmp/../etc", &roots), Err(folders::AMBIGUOUS));
        let _ = std::fs::remove_dir_all(&roots[0]);
    }

    #[test]
    fn a_name_that_only_starts_like_a_system_directory_or_differs_in_case_is_not_one() {
        let roots = [dir()];
        for folder in ["/etcetera", "/Etc", "/ETC/passwd", "/usr2", "/Usr/bin", "/binary"] {
            assert_eq!(folders::rememberable(folder, &roots), Err(folders::UNAVAILABLE), "{folder}: it is not /etc, it simply does not exist");
        }
        let _ = std::fs::remove_dir_all(&roots[0]);
    }

    #[test]
    fn a_link_to_a_system_directory_is_refused_as_the_directory_it_leads_to() {
        let (base, roots) = (dir(), [dir()]);
        let link = format!("{base}/etc-link");
        std::os::unix::fs::symlink("/etc", &link).unwrap();
        assert_eq!(folders::rememberable(&link, &roots), Err(folders::PROTECTED));
        let _ = std::fs::remove_dir_all(&base);
        let _ = std::fs::remove_dir_all(&roots[0]);
    }

    #[test]
    fn tmp_a_folder_in_the_home_and_the_filesystem_root_keep_their_answers() {
        let (base, roots) = (dir(), [dir()]);
        assert_eq!(folders::rememberable(&base, &roots), Ok(shown(&base)), "/tmp is not in the list");
        assert_eq!(folders::rememberable(&sub(&base, "proyecto"), &roots), Ok(shown(&sub(&base, "proyecto"))));
        let home = std::env::var("HOME").unwrap();
        assert_eq!(folders::rememberable(&format!("{home}/aether-probe-no-existe-{}", uuid::Uuid::new_v4()), &roots), Err(folders::UNAVAILABLE), "not protected, only absent");
        assert_eq!(folders::rememberable("/", &roots), Err(folders::BROAD), "the filesystem root is a whole drive");
        let _ = std::fs::remove_dir_all(&base);
        let _ = std::fs::remove_dir_all(&roots[0]);
    }
}

#[cfg(unix)]
mod aether_data_dirs {
    use super::*;
    use crate::platform_paths::fixture::{Fixture, Mode};
    use crate::platform_paths::with_env_for_test;

    #[test]
    fn aether_s_own_folders_and_anything_under_them_are_never_saved_as_a_launch_folder() {
        let (fx, roots) = (Fixture::new(), [dir()]);
        for mode in Fixture::modes() {
            with_env_for_test(fx.env(mode), || {
                for folder in fx.protected(mode) {
                    for path in [folder.clone(), folder.join("child"), folder.join("a/b")] {
                        assert_eq!(folders::rememberable(&path.to_string_lossy(), &roots), Err(folders::PROTECTED), "{mode:?} {path:?}");
                    }
                }
            });
        }
        let _ = std::fs::remove_dir_all(&roots[0]);
    }

    #[test]
    fn a_link_to_aether_s_folder_is_refused_as_the_folder_it_leads_to() {
        let (fx, roots) = (Fixture::new(), [dir()]);
        let link = fx.base.join("alias");
        std::os::unix::fs::symlink(fx.home.join(".local/share/aether"), &link).unwrap();
        with_env_for_test(fx.env(Mode::Plain), || {
            assert_eq!(folders::rememberable(&link.to_string_lossy(), &roots), Err(folders::PROTECTED));
        });
        let _ = std::fs::remove_dir_all(&roots[0]);
    }

    #[test]
    fn a_sibling_such_as_aether_notes_and_an_ordinary_project_are_still_saved() {
        let (fx, roots) = (Fixture::new(), [dir()]);
        for mode in Fixture::modes() {
            with_env_for_test(fx.env(mode), || {
                for folder in fx.allowed(mode) {
                    let text = folder.to_string_lossy().into_owned();
                    assert_eq!(folders::rememberable(&text, &roots), Ok(shown(&text)), "{mode:?} {folder:?}");
                }
            });
        }
        let _ = std::fs::remove_dir_all(&roots[0]);
    }
}
