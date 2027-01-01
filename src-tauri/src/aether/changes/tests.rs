use super::file::{self, Access, End, NotSaved};
use super::*;
use crate::aether::workspace::SystemRunner;
use serde_json::{json, Value};

pub(crate) const NOW: u64 = 10_000_000;

/// An event of session `id` in `project`; `more` adds or replaces fields.
pub(crate) fn event(id: &str, project: &str, ts: u64, kind: &str, more: Value) -> AgentEvent {
    let mut value = json!({ "id": format!("{id}-{ts}-{kind}"), "agent": "claude", "sessionId": id, "project": project, "ts": NOW - 1000 + ts, "kind": kind });
    value.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    serde_json::from_value(value).unwrap()
}

/// A finished edit of `detail`.
pub(crate) fn edit(id: &str, project: &str, ts: u64, detail: &str) -> AgentEvent {
    event(id, project, ts, "tool.end", json!({ "tool": "Edit", "detail": detail, "callId": format!("c{ts}"), "status": "ok" }))
}

fn tree_at(root: &str, files: &[(&str, State)]) -> Tree {
    let files = files.iter().map(|(rel, state)| Changed { rel: (*rel).to_owned(), state: *state, added: Some(1), removed: Some(0) }).collect();
    Tree { root: root.into(), seen_as: None, project: root.into(), linked: false, git: true, branch: Some("main".into()), base: None, base_name: None, files, partial: false, more: 0, note: None }
}

fn linked(root: &str, project: &str, files: &[(&str, State)]) -> Tree {
    Tree { project: project.into(), linked: true, ..tree_at(root, files) }
}

/// The row of `rel` as `session evidence` ties, sorted.
fn ties(s: &Snapshot, rel: &str) -> Vec<(String, Evidence)> {
    let row = s.rows.iter().find(|r| r.rel == rel).unwrap_or_else(|| panic!("no row {rel}: {:?}", s.rows));
    let mut ties: Vec<_> = row.who.iter().map(|w| (s.authors[w.author].session.clone(), w.evidence)).collect();
    ties.sort_by(|a, b| a.0.cmp(&b.0));
    ties
}

fn names(s: &Snapshot, group: &Group) -> Vec<String> {
    group.rows.iter().map(|r| s.rows[*r].rel.clone()).collect()
}

fn observed(session: &str) -> (String, Evidence) {
    (session.to_owned(), Evidence::Observed)
}

#[test]
fn a_file_belongs_to_the_session_whose_edit_tool_named_it() {
    let events = [edit("a", "/w/app", 1, "/w/app/src/x.rs (+2/-1)"), edit("b", "/w/app", 2, "src/y.rs"), event("b", "/w/app", 3, "tool.end", json!({ "tool": "Read", "detail": "/w/app/src/z.rs" }))];
    let s = build(&events, vec![tree_at("/w/app", &[("src/x.rs", State::Modified), ("src/y.rs", State::Added), ("src/z.rs", State::Modified)])], NOW);
    assert_eq!(ties(&s, "src/x.rs"), [observed("a")]);
    assert_eq!(ties(&s, "src/y.rs"), [observed("b")], "a path relative to the session's folder");
    assert!(ties(&s, "src/z.rs").is_empty(), "reading a file is not editing it");
}

#[test]
fn several_agents_that_edited_one_file_are_all_named() {
    let events = [edit("a", "/w/app", 1, "/w/app/x.rs"), edit("b", "/w/app", 2, "/w/app/x.rs"), edit("a", "/w/app", 3, "/w/app/x.rs")];
    let s = build(&events, vec![tree_at("/w/app", &[("x.rs", State::Modified)])], NOW);
    assert_eq!(ties(&s, "x.rs"), [observed("a"), observed("b")]);
    let groups = s.by_agent();
    assert_eq!(groups.len(), 2);
    assert!(groups.iter().all(|g| names(&s, g) == ["x.rs"]), "the file is in the group of each");
}

#[test]
fn an_edit_that_failed_or_whose_path_was_cut_names_nobody() {
    let events = [
        event("a", "/w/app", 1, "tool.start", json!({ "tool": "Edit", "detail": "/w/app/x.rs", "callId": "k" })),
        event("a", "/w/app", 2, "tool.end", json!({ "tool": "Edit", "callId": "k", "status": "error" })),
        edit("a", "/w/app", 3, "/w/app/very/long…"),
    ];
    let s = build(&events, vec![tree_at("/w/app", &[("x.rs", State::Modified)])], NOW);
    assert!(ties(&s, "x.rs").is_empty());
    assert_eq!(s.rows.len(), 1);
}

#[test]
fn an_edit_nobody_saw_end_well_names_nobody() {
    let start = event("a", "/w/app", 1, "tool.start", json!({ "tool": "Edit", "detail": "/w/app/x.rs", "callId": "k", "status": "pending" }));
    let trees = || vec![tree_at("/w/app", &[("x.rs", State::Modified)])];
    // The user said no to it and the turn ended: Claude Code sends no end for the call.
    let s = build(&[start.clone(), event("a", "/w/app", 2, "turn.end", json!({}))], trees(), NOW);
    assert!(ties(&s, "x.rs").is_empty());
    // An end with no path of its own (Gentle Shell): the start says which file it was.
    let s = build(&[start, event("a", "/w/app", 2, "tool.end", json!({ "tool": "Edit", "callId": "k", "status": "ok" })), event("a", "/w/app", 3, "turn.end", json!({}))], trees(), NOW);
    assert_eq!(ties(&s, "x.rs"), [observed("a")]);
    // Codex says no status: only its own words for a patch it applied count.
    let patch = |answer: &str| {
        let events = [
            event("c", "/w/app", 1, "tool.start", json!({ "agent": "codex", "tool": "apply_patch", "detail": "x.rs", "callId": "p" })),
            event("c", "/w/app", 2, "tool.end", json!({ "agent": "codex", "tool": "apply_patch", "callId": "p", "text": answer })),
            event("c", "/w/app", 3, "turn.end", json!({ "agent": "codex" })),
        ];
        ties(&build(&events, trees(), NOW), "x.rs")
    };
    assert_eq!(patch("Exit code: 0\nOutput:\nSuccess. Updated the following files:\nM x.rs\n"), [observed("c")]);
    assert!(patch("apply_patch verification failed: Failed to find expected lines in x.rs").is_empty());
    assert!(patch("aborted before dispatch").is_empty());
}

#[test]
fn a_long_list_is_cut_without_losing_what_an_agent_edited() {
    let names: Vec<String> = (0..MAX_FILES + 20).map(|i| format!("build/{i:04}.txt")).chain(["src/z.rs".to_owned()]).collect();
    let files: Vec<(&str, State)> = names.iter().map(|n| (n.as_str(), State::Untracked)).collect();
    let events = [edit("a", "/w/app", 1, "src/z.rs")];
    let s = build(&events, vec![tree_at("/w/app", &files)], NOW);
    let mine = s.rows.iter().find(|r| r.rel == "src/z.rs").unwrap();
    assert_eq!((mine.state, ties(&s, "src/z.rs")), (State::Untracked, vec![observed("a")]));
    assert_eq!(s.rows.len(), MAX_FILES + 1);
    assert_eq!(s.trees[0].note.as_deref(), Some("20 archivos más sin mostrar"));
    // A file that is not in a list known to be short is not said to be the same.
    let s = build(&events, vec![Tree { partial: true, ..tree_at("/w/app", &[]) }], NOW);
    assert_eq!(s.rows[0].state, State::Unknown);
}

#[test]
fn git_alone_names_an_agent_only_in_a_worktree_where_one_worked() {
    let files = [("shell.txt", State::Modified)];
    let events = [edit("a", "/w/app", 1, "/w/app/x.rs")];
    let s = build(&events, vec![tree_at("/w/app", &files)], NOW);
    assert!(ties(&s, "shell.txt").is_empty(), "the user writes in the checkout too");

    let events = [edit("a", "/w/app-worktrees/m", 1, "x.rs")];
    let s = build(&events, vec![linked("/w/app-worktrees/m", "/w/app", &files)], NOW);
    assert_eq!(ties(&s, "shell.txt"), [("a".to_owned(), Evidence::Worktree)]);

    let two = [edit("a", "/w/app-worktrees/m", 1, "x.rs"), event("b", "/w/app-worktrees/m", 2, "prompt", json!({}))];
    let s = build(&two, vec![linked("/w/app-worktrees/m", "/w/app", &files)], NOW);
    assert!(ties(&s, "shell.txt").is_empty(), "two sessions worked there");

    // One that runs elsewhere but edited inside the worktree is a second one too.
    let two = [edit("a", "/w/app-worktrees/m", 1, "x.rs"), edit("b", "/w/app", 2, "/w/app-worktrees/m/y.rs")];
    let s = build(&two, vec![linked("/w/app-worktrees/m", "/w/app", &files)], NOW);
    assert!(ties(&s, "shell.txt").is_empty());
}

#[test]
fn a_sub_agent_counts_as_its_root_session() {
    let events = [
        event("root", "/w/app", 1, "prompt", json!({})),
        event("child", "/w/app", 2, "tool.end", json!({ "tool": "Write", "detail": "/w/app/x.rs", "parentSessionId": "root", "status": "ok" })),
        event("root", "/w/app", 3, "tool.end", json!({ "tool": "Edit", "detail": "/w/app/y.rs", "actor": "Explore", "actorId": "7", "status": "ok" })),
    ];
    let s = build(&events, vec![tree_at("/w/app", &[("x.rs", State::Added), ("y.rs", State::Modified)])], NOW);
    assert_eq!(ties(&s, "x.rs"), [observed("root")]);
    assert_eq!(ties(&s, "y.rs"), [observed("root")]);
    assert_eq!(s.authors.len(), 1);
}

#[test]
fn an_open_edit_of_a_session_at_work_marks_the_file() {
    let start = event("a", "/w/app", 1, "tool.start", json!({ "tool": "Edit", "detail": "/w/app/x.rs", "callId": "k" }));
    let trees = || vec![tree_at("/w/app", &[("x.rs", State::Modified)])];
    let live = |events: &[AgentEvent], now: u64| -> Vec<(String, bool)> {
        let s = build(events, trees(), now);
        s.live_on(&s.rows[0]).into_iter().map(|(a, editing)| (a.session.clone(), editing)).collect()
    };
    assert_eq!(live(std::slice::from_ref(&start), NOW), [("a".to_owned(), true)]);
    let ended = event("a", "/w/app", 2, "tool.end", json!({ "tool": "Edit", "detail": "/w/app/x.rs", "callId": "k", "status": "ok" }));
    assert_eq!(live(&[start.clone(), ended.clone()], NOW), [("a".to_owned(), false)], "still at work, the tool is done");
    let rest = event("a", "/w/app", 3, "turn.end", json!({}));
    assert!(live(&[start.clone(), ended, rest.clone()], NOW).is_empty(), "the agent rests");
    assert!(live(&[start.clone(), rest], NOW).is_empty(), "a call its turn left without an end is not running");
    assert!(live(&[start], NOW + 2 * assistant::LIVE_WINDOW_MS).is_empty(), "a session silent for hours is not live");
}

#[test]
fn a_file_git_no_longer_sees_different_stays_listed_after_the_ones_that_differ() {
    let events = [edit("a", "/w/app", 1, "/w/app/a-reverted.rs"), edit("a", "/w/app", 2, "/w/app/b.rs"), edit("a", "/w/app", 3, "/elsewhere/notes.md")];
    let s = build(&events, vec![tree_at("/w/app", &[("b.rs", State::Modified)])], NOW);
    let groups = s.by_agent();
    assert_eq!(names(&s, &groups[0]), ["b.rs", "/elsewhere/notes.md", "a-reverted.rs"]);
    let by_project = s.by_project();
    assert_eq!(by_project.iter().map(|g| g.head).collect::<Vec<_>>(), [Head::Tree { tree: 0, first: true }, Head::Outside]);
    assert_eq!(names(&s, &by_project[1]), ["/elsewhere/notes.md"]);
}

#[test]
fn by_agent_puts_the_ones_at_work_first_and_the_unattributed_last() {
    let events = [
        edit("live", "/w/app", 1, "/w/app/1.rs"),
        edit("old", "/w/app", 2, "/w/app/2.rs"),
        event("old", "/w/app", 3, "turn.end", json!({})),
        edit("recent", "/w/app", 4, "/w/app/3.rs"),
        event("recent", "/w/app", 5, "turn.end", json!({})),
    ];
    let files = [("1.rs", State::Modified), ("2.rs", State::Modified), ("3.rs", State::Modified), ("mine.rs", State::Untracked)];
    let s = build(&events, vec![tree_at("/w/app", &files)], NOW);
    let heads: Vec<String> = s.by_agent().iter().map(|g| match g.head { Head::Author(a) => s.authors[a].session.clone(), _ => "nobody".into() }).collect();
    assert_eq!(heads, ["live", "recent", "old", "nobody"]);
}

#[test]
fn by_project_keeps_a_checkout_and_its_worktrees_together() {
    let x = [("x.rs", State::Modified)];
    let mut noted = tree_at("/w/empty", &[]);
    noted.note = Some("git no pudo".into());
    let trees = vec![linked("/w/app-worktrees/m", "/w/app", &x), tree_at("/w/other", &x), tree_at("/w/app", &x), linked("/w/app-worktrees/n", "/w/app", &x), tree_at("/w/clean", &[]), noted];
    let s = build(&[], trees, NOW);
    let heads: Vec<_> = s.by_project().iter().map(|g| g.head).collect();
    let at = |tree, first| Head::Tree { tree, first };
    assert_eq!(heads, [at(2, true), at(0, false), at(3, false), at(1, true), at(5, true)], "a folder with nothing to show is left out unless something went wrong");
}

#[test]
fn a_nested_worktree_takes_its_files_from_the_checkout_around_it() {
    let events = [edit("a", "/w/app/wt/m", 1, "/w/app/wt/m/x.rs")];
    let s = build(&events, vec![tree_at("/w/app", &[]), linked("/w/app/wt/m", "/w/app", &[("x.rs", State::Modified)])], NOW);
    assert_eq!(ties(&s, "x.rs"), [observed("a")]);
    assert_eq!(s.rows.len(), 1);
}

#[cfg(windows)]
#[test]
fn windows_spellings_of_one_path_are_one_file() {
    let events = [edit("a", r"C:\W\App", 1, r"c:\w\app\SRC\X.rs (+1)"), edit("a", r"C:\W\App", 2, "C:/W/App/src/./x.rs")];
    let s = build(&events, vec![tree_at(r"C:\W\App", &[("src/x.rs", State::Modified)])], NOW);
    assert_eq!(s.rows.len(), 1);
    assert_eq!(ties(&s, "src/x.rs"), [observed("a")]);
}

#[test]
fn folders_are_listed_once_the_latest_first() {
    let events = [edit("a", "/w/one", 1, "x.rs"), edit("a", "/w/two", 2, "x.rs"), edit("a", "/w/one/", 3, "x.rs"), edit("a", "relative", 4, "x.rs")];
    assert_eq!(folders(&events, &["/w/two".into(), "/w/mission".into()]), ["/w/one/", "/w/two", "/w/mission"]);
}

#[test]
fn the_diff_listing_pairs_letters_with_counts() {
    let out = ":100644 100644 a b M\0a b.rs\0:000000 100644 0 b A\0new.rs\0:100644 000000 a 0 D\0old\tx.rs\0:100644 100644 a b M\0img.png\0\
               3\t1\ta b.rs\09\t0\tnew.rs\00\t4\told\tx.rs\0-\t-\timg.png\0";
    let files: Vec<_> = parse_diff(out).0.into_iter().map(|f| (f.rel, f.state, f.added, f.removed)).collect();
    assert_eq!(
        files,
        [
            ("a b.rs".to_owned(), State::Modified, Some(3), Some(1)),
            ("new.rs".to_owned(), State::Added, Some(9), Some(0)),
            ("old\tx.rs".to_owned(), State::Deleted, Some(0), Some(4)),
            ("img.png".to_owned(), State::Modified, None, None),
        ]
    );
}

/// A folder of its own with a repository `app` in it; everything is removed at the end.
pub(crate) struct Lab(pub(crate) PathBuf);

impl Lab {
    pub(crate) fn new() -> Self {
        let base = std::env::temp_dir().canonicalize().unwrap().join(format!("aether-changes-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(base.join("app")).unwrap();
        let text = base.to_string_lossy().into_owned();
        let lab = Lab(PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text)));
        lab.git("app", &["init", "-q", "-b", "main"]);
        lab.git("app", &["config", "core.autocrlf", "false"]);
        lab.write("app/a.txt", b"one\ntwo\n");
        lab.write("app/gone.txt", b"bye\n");
        lab.commit("app");
        lab
    }
    pub(crate) fn git(&self, dir: &str, args: &[&str]) {
        let out = std::process::Command::new("git").args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"]).args(args).current_dir(self.0.join(dir)).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }
    pub(crate) fn commit(&self, dir: &str) {
        self.git(dir, &["add", "-A"]);
        self.git(dir, &["commit", "-q", "-m", "c"]);
    }
    pub(crate) fn write(&self, rel: &str, bytes: &[u8]) {
        let path = self.0.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    pub(crate) fn read(&self, rel: &str) -> Vec<u8> {
        std::fs::read(self.0.join(rel)).unwrap()
    }
    pub(crate) fn path(&self, rel: &str) -> String {
        self.0.join(rel).to_string_lossy().into_owned()
    }
    pub(crate) fn roots(&self) -> Vec<String> {
        vec![self.path("app")]
    }
    /// A mission's worktree, beside the repository as `dispatch` creates it: outside the root.
    pub(crate) fn worktree(&self) -> String {
        self.git("app", &["worktree", "add", "-q", "-b", "aether/m", "../app-worktrees/m"]);
        "app-worktrees/m".into()
    }
    fn names_left(&self, dir: &str) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.0.join(dir)).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n != ".git").collect();
        names.sort();
        names
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn states(tree: &Tree) -> Vec<(&str, State, Option<u32>, Option<u32>)> {
    tree.files.iter().map(|f| (f.rel.as_str(), f.state, f.added, f.removed)).collect()
}

#[test]
fn a_checkout_is_read_against_head() {
    let lab = Lab::new();
    lab.write("app/.gitignore", b"target/\n");
    lab.commit("app");
    lab.write("app/a.txt", b"one\nTWO\nthree\n");
    lab.write("app/new/n.txt", b"1\n2\n");
    lab.write("app/staged.txt", b"1\n");
    lab.write("app/target/out.txt", b"x\n");
    lab.git("app", &["add", "staged.txt"]);
    std::fs::remove_file(lab.0.join("app/gone.txt")).unwrap();
    let access = Access { roots: lab.roots(), seen: vec![] };
    // Two folders of one checkout are one tree.
    let trees = scan(&SystemRunner, &[lab.path("app"), lab.path("app/new")], &access);
    assert_eq!(trees.len(), 1);
    let tree = &trees[0];
    assert_eq!((tree.git, tree.linked, tree.branch.as_deref(), tree.base.as_deref()), (true, false, Some("main"), None));
    assert_eq!(
        states(tree),
        [("a.txt", State::Modified, Some(2), Some(1)), ("gone.txt", State::Deleted, Some(0), Some(1)), ("new/n.txt", State::Untracked, Some(2), None), ("staged.txt", State::Added, Some(1), Some(0))]
    );
    assert_eq!(diff(&SystemRunner, tree, "a.txt", &access).unwrap().additions, 2);
}

#[test]
fn a_worktree_is_read_against_where_it_left_its_repository() {
    let lab = Lab::new();
    let wt = lab.worktree();
    lab.write(&format!("{wt}/a.txt"), b"one\ntwo\ncommitted\n");
    std::fs::remove_file(lab.0.join(&wt).join("gone.txt")).unwrap();
    lab.commit(&wt);
    lab.write(&format!("{wt}/a.txt"), b"one\ntwo\ncommitted\npending\n");
    // What the repository did since is not the agent's.
    lab.write("app/later.txt", b"x\n");
    lab.commit("app");
    let access = Access { roots: lab.roots(), seen: vec![lab.path(&wt)] };
    let trees = scan(&SystemRunner, &[lab.path(&wt)], &access);
    let tree = &trees[0];
    assert_eq!((tree.linked, tree.branch.as_deref(), tree.base_name.as_deref()), (true, Some("aether/m"), Some("main")));
    assert_eq!(key_of(&tree.project), key(&lab.path("app")));
    assert_eq!(states(tree), [("a.txt", State::Modified, Some(2), Some(0)), ("gone.txt", State::Deleted, Some(0), Some(1))]);
    let shown = diff(&SystemRunner, tree, "a.txt", &access).unwrap();
    assert_eq!((shown.additions, shown.deletions), (2, 0));
    let shown = diff(&SystemRunner, tree, "gone.txt", &access).unwrap();
    assert_eq!((shown.state, shown.deletions), ("deleted", 1), "a deletion the branch already committed");
}

#[test]
fn a_folder_the_user_neither_works_in_nor_saw_is_not_read_and_a_secret_is_not_shown() {
    let lab = Lab::new();
    assert!(scan(&SystemRunner, &[lab.path("app")], &Access::default()).is_empty());
    lab.write("app/.env", b"KEY=1\n");
    let access = Access { roots: vec![], seen: vec![lab.path("app")] };
    let trees = scan(&SystemRunner, &[lab.path("app")], &access);
    assert_eq!(states(&trees[0]), [(".env", State::Untracked, None, None)], "listed, its content never read");
    assert!(diff(&SystemRunner, &trees[0], ".env", &access).is_err());
    assert!(diff(&SystemRunner, &trees[0], "../outside.txt", &access).is_err());
}

#[test]
fn hundreds_of_modified_files_are_read() {
    let lab = Lab::new();
    let name = |i: usize| format!("app/src/components/dashboard/widgets/part{i:04}.tsx");
    (0..700).for_each(|i| lab.write(&name(i), b"a\n"));
    lab.commit("app");
    (0..700).for_each(|i| lab.write(&name(i), b"bb\n"));
    let trees = scan(&SystemRunner, &[lab.path("app")], &Access { roots: lab.roots(), seen: vec![] });
    assert_eq!((trees[0].files.len(), trees[0].partial, trees[0].note.clone()), (700, false, None));
    assert!(trees[0].files.iter().all(|f| (f.state, f.added, f.removed) == (State::Modified, Some(1), Some(1))));
}

#[test]
fn reading_runs_nothing_the_repository_chooses() {
    let lab = Lab::new();
    lab.write("app/.gitattributes", b"*.txt filter=evil\n");
    lab.write("app/plain.rs", b"a\n");
    lab.commit("app");
    lab.git("app", &["config", "filter.evil.clean", "touch ../RAN; cat"]);
    lab.git("app", &["config", "filter.evil.process", "touch ../RAN"]);
    lab.git("app", &["config", "filter.evil.required", "true"]);
    lab.write("app/a.txt", b"one\nTWO\n");
    lab.write("app/plain.rs", b"b\n");
    let access = Access { roots: lab.roots(), seen: vec![] };
    let trees = scan(&SystemRunner, &[lab.path("app")], &access);
    assert_eq!(states(&trees[0]), [("a.txt", State::Modified, None, None), ("plain.rs", State::Modified, Some(1), Some(1))], "{:?}", trees[0].note);
    assert_eq!(diff(&SystemRunner, &trees[0], "a.txt", &access).unwrap().state, "filtered");
    assert!(!lab.0.join("RAN").exists());
    // A name the setting that turns it off cannot say: nothing is compared, and the folder says so.
    lab.git("app", &["config", "filter.a=b.clean", "touch ../RAN; cat"]);
    let trees = scan(&SystemRunner, &[lab.path("app")], &access);
    assert!(trees[0].files.is_empty() && trees[0].partial && trees[0].note.is_some());
    assert!(!lab.0.join("RAN").exists());
}

#[test]
fn a_file_is_shown_whole_with_its_changes_in_place() {
    let lab = Lab::new();
    let text = |changed: &str| (1..=6000).map(|n| if n == 3000 { format!("{changed}\n") } else { format!("a line of the file, number {n}\n") }).collect::<String>();
    lab.write("app/long.txt", text("before").as_bytes());
    lab.write("app/same.txt", b"x\ny\n");
    lab.commit("app");
    lab.write("app/long.txt", text("after").as_bytes());
    lab.write("app/new.txt", text("new").as_bytes());
    let access = Access { roots: lab.roots(), seen: vec![] };
    let trees = scan(&SystemRunner, &[lab.path("app")], &access);
    let lines = |rel: &str| {
        let shown = diff(&SystemRunner, &trees[0], rel, &access).unwrap();
        assert!(!shown.truncated && shown.hunks.len() == 1, "{rel}: {} {}", shown.state, shown.hunks.len());
        shown.hunks.into_iter().flat_map(|h| h.lines).map(|l| (l.kind, l.new, l.text)).collect::<Vec<_>>()
    };
    let long = lines("long.txt");
    assert_eq!(long.len(), 6001, "every line, and the one it had before");
    assert_eq!(long[2999..3001], [("del", None, "before".to_owned()), ("add", Some(3000), "after".to_owned())]);
    assert_eq!((long[0].1, long[6000].1), (Some(1), Some(6000)));
    assert_eq!(lines("new.txt").len(), 6000);
    assert_eq!(lines("same.txt"), [("ctx", Some(1), "x".to_owned()), ("ctx", Some(2), "y".to_owned())], "one without differences is still shown");
}

#[test]
fn reading_leaves_the_index_alone() {
    let lab = Lab::new();
    lab.write("app/icon.png", b"\0png");
    lab.write("app/other.png", b"\0png");
    lab.commit("app");
    // The same bytes with another time: what a refresh would write down.
    for touched in ["app/a.txt", "app/icon.png"] {
        std::fs::File::options().write(true).open(lab.0.join(touched)).unwrap().set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(60)).unwrap();
    }
    let index = || std::fs::read(lab.0.join("app/.git/index")).unwrap();
    let before = index();
    let access = Access { roots: lab.roots(), seen: vec![] };
    let trees = scan(&SystemRunner, &[lab.path("app")], &access);
    assert!(trees[0].files.is_empty(), "a touched file is not a modified one: {:?}", trees[0].files);
    assert_eq!(diff(&SystemRunner, &trees[0], "a.txt", &access).unwrap().state, "unchanged");
    assert!(index() == before);
    // An agent that holds the lock does not stop the reading.
    lab.write("app/.git/index.lock", b"");
    lab.write("app/a.txt", b"one\nTWO\n");
    lab.write("app/other.png", b"\0new one");
    let trees = scan(&SystemRunner, &[lab.path("app")], &access);
    assert_eq!(states(&trees[0]), [("a.txt", State::Modified, Some(1), Some(1)), ("other.png", State::Modified, None, None)]);
}

#[test]
fn a_repository_that_names_another_checkout_is_still_read() {
    let lab = Lab::new();
    lab.write("app/some/longer/folder/name/x.txt", b"x\n");
    lab.git("app", &["config", "core.worktree", &lab.path("app/some/longer/folder/name").replace('\\', "/")]);
    assert_eq!(scan(&SystemRunner, &[lab.path("app")], &Access { roots: lab.roots(), seen: vec![] }).len(), 1);
}

#[cfg(windows)]
#[test]
fn a_protected_file_is_not_shown_through_a_junction() {
    let lab = Lab::new();
    lab.write("app/.secrets/k.txt", b"SECRET\n");
    let link = |path: &str| lab.path(path).replace('/', "\\");
    assert!(std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(link("app/docs")).arg(link("app/.secrets")).output().unwrap().status.success());
    let access = Access { roots: lab.roots(), seen: vec![] };
    let trees = scan(&SystemRunner, &[lab.path("app")], &access);
    assert!(diff(&SystemRunner, &trees[0], "docs/k.txt", &access).is_err());
    std::fs::remove_dir(lab.0.join("app/docs")).unwrap();
}

#[test]
fn a_folder_without_git_is_a_tree_without_files() {
    let lab = Lab::new();
    lab.write("loose/x.txt", b"x");
    let trees = scan(&SystemRunner, &[lab.path("loose")], &Access { roots: vec![lab.path("loose")], seen: vec![] });
    assert_eq!((trees.len(), trees[0].git, trees[0].files.len()), (1, false, 0));
}

#[test]
fn lines_go_back_to_the_same_bytes_whatever_their_ends() {
    for bytes in [b"".as_slice(), b"a", b"a\n", b"a\r\nb\nc\r\n", b"\xEF\xBB\xBFa\r\n\r\nb", b"\n\n", b"a\rb\n", "ñ 日本\n".as_bytes()] {
        let (bom, lines) = file::split(bytes).unwrap();
        assert_eq!(lines.last().unwrap().end, End::None);
        assert_eq!(file::join(bom, lines.iter().map(|l| (l.text.as_str(), l.end))), bytes, "{bytes:?}");
    }
    assert!(file::split(b"a\0b").is_err());
    assert!(file::split(b"\xff\xfe").is_err());
    assert!(file::split(&vec![b'a'; file::MAX_BYTES + 1]).is_err());
}

#[test]
fn a_save_writes_the_file_and_nothing_else() {
    let lab = Lab::new();
    let opened = file::open(&SystemRunner, &lab.0.join("app"), "a.txt", &lab.roots()).unwrap();
    assert_eq!((opened.base.as_slice(), opened.lines.len()), (b"one\ntwo\n".as_slice(), 3));
    file::save(&SystemRunner, &opened.root, "a.txt", &opened.base, b"one\nTWO\n", &lab.roots()).unwrap();
    assert_eq!(lab.read("app/a.txt"), b"one\nTWO\n");
    assert_eq!(lab.names_left("app"), ["a.txt", "gone.txt"], "no temporary file is left");
    let status = std::process::Command::new("git").args(["status", "--porcelain"]).current_dir(lab.0.join("app")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&status.stdout), " M a.txt\n", "neither staged nor committed");
}

#[test]
fn a_file_that_changed_on_disk_since_it_was_opened_is_not_overwritten() {
    let lab = Lab::new();
    let opened = file::open(&SystemRunner, &lab.0.join("app"), "a.txt", &lab.roots()).unwrap();
    let save = |base: &[u8], mine: &[u8]| file::save(&SystemRunner, &opened.root, "a.txt", base, mine, &lab.roots());
    lab.write("app/a.txt", b"one\nagent\n");
    assert_eq!(save(&opened.base, b"mine\n"), Err(NotSaved::Conflict(b"one\nagent\n".to_vec())));
    assert_eq!(lab.read("app/a.txt"), b"one\nagent\n");
    assert_eq!(lab.names_left("app"), ["a.txt", "gone.txt"]);
    // Even when there is nothing of mine to write, saying «saved» would be a lie.
    assert!(matches!(save(&opened.base, &opened.base), Err(NotSaved::Conflict(_))));
    // Deciding over the version found needs that version to be there still.
    lab.write("app/a.txt", b"one\nagent again\n");
    assert!(matches!(save(b"one\nagent\n", b"mine\n"), Err(NotSaved::Conflict(_))));
    save(b"one\nagent again\n", b"mine\n").unwrap();
    assert_eq!(lab.read("app/a.txt"), b"mine\n");
    std::fs::remove_file(lab.0.join("app/a.txt")).unwrap();
    assert!(matches!(save(b"mine\n", b"x\n"), Err(NotSaved::Refused(_))), "a deleted file is not created again");
    assert!(!lab.0.join("app/a.txt").exists());
}

#[test]
fn the_comparison_is_repeated_with_the_new_file_already_written() {
    let lab = Lab::new();
    let path = lab.0.join("app/a.txt");
    let refused = crate::aether::edit::patch::write_atomic_when(&path, b"mine\n", |new| {
        assert_eq!(std::fs::read(new).unwrap(), b"mine\n");
        assert_eq!(std::fs::read(&path).unwrap(), b"one\ntwo\n", "not replaced yet");
        Err::<(), _>("no".to_owned())
    });
    assert_eq!(refused, Err("no".to_owned()));
    assert_eq!(lab.read("app/a.txt"), b"one\ntwo\n");
    assert_eq!(lab.names_left("app"), ["a.txt", "gone.txt"]);
}

#[test]
fn only_folders_of_the_roots_and_worktrees_their_repository_lists_are_editable() {
    let lab = Lab::new();
    let wt = lab.worktree();
    let allowed = |dir: &str, roots: &[String]| file::editable(&SystemRunner, &lab.0.join(dir), roots).is_ok();
    assert!(allowed("app", &lab.roots()));
    assert!(allowed(&wt, &lab.roots()), "a mission's worktree sits beside its repository");
    assert!(!allowed("app", &[]) && !allowed(&wt, &[]), "no roots, nothing to write");
    lab.write("other/x.txt", b"x");
    assert!(!allowed("other", &lab.roots()));
    // A folder that claims to be a worktree of the repository, which does not list it.
    lab.write("fake/x.txt", b"x");
    std::fs::copy(lab.0.join(&wt).join(".git"), lab.0.join("fake/.git")).unwrap();
    assert!(!allowed("fake", &lab.roots()));
    // The other way round: the worktree is in a root and its repository is not.
    assert!(!allowed("app", &[lab.path(&wt)]));
}

#[test]
fn the_write_guards_hold_for_the_editor() {
    let lab = Lab::new();
    lab.write("outside.txt", b"x\n");
    lab.write("app/.env", b"KEY=1\n");
    lab.write("app/bin.dat", b"a\0b");
    let open = |rel: &str| file::open(&SystemRunner, &lab.0.join("app"), rel, &lab.roots());
    for rel in ["../outside.txt", ".git/config", ".env", "bin.dat", "missing.txt", "", "."] {
        assert!(open(rel).is_err(), "{rel}");
        let saved = file::save(&SystemRunner, &lab.0.join("app"), rel, b"x\n", b"y\n", &lab.roots());
        assert!(matches!(saved, Err(NotSaved::Refused(_))), "{rel}: {saved:?}");
    }
    assert!(open(&lab.path("outside.txt")).is_err());
    assert_eq!(lab.read("outside.txt"), b"x\n");
    assert!(matches!(file::save(&SystemRunner, &lab.0.join("app"), "a.txt", b"one\ntwo\n", b"a\0", &lab.roots()), Err(NotSaved::Refused(_))));
}

#[cfg(unix)]
#[test]
fn a_link_out_of_the_folder_is_refused_and_the_mode_is_kept() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let lab = Lab::new();
    lab.write("outside.txt", b"x\n");
    symlink(lab.0.join("outside.txt"), lab.0.join("app/link.txt")).unwrap();
    assert!(file::open(&SystemRunner, &lab.0.join("app"), "link.txt", &lab.roots()).is_err());
    let path = lab.0.join("app/a.txt");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    file::save(&SystemRunner, &lab.0.join("app"), "a.txt", b"one\ntwo\n", b"x\n", &lab.roots()).unwrap();
    assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o755);
}

#[test]
fn what_the_chat_itself_changed_is_signed_by_it_while_git_still_reports_it() {
    let own = [("/w/app".to_owned(), "x.rs".to_owned(), 7), ("/w/app".to_owned(), "hecho.rs".to_owned(), 9), ("/w/otra".to_owned(), "y.rs".to_owned(), 9)];
    let mut s = build(&[edit("a", "/w/app", 1, "/w/app/x.rs")], vec![tree_at("/w/app", &[("x.rs", State::Modified), ("y.rs", State::Modified)])], NOW);
    sign(&mut s, &own);
    assert_eq!(ties(&s, "x.rs"), [observed("AETHER"), observed("a")]);
    assert!(ties(&s, "y.rs").is_empty(), "the same name in another folder is another file");
    assert!(!s.rows.iter().any(|row| row.rel == "hecho.rs"));
    let author = s.authors.iter().find(|a| a.session == "AETHER").unwrap();
    assert!(author.last_ts == 7 && !author.live);
}
