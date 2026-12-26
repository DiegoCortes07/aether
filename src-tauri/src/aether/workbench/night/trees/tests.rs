use super::*;
use std::fs;

fn commit(dir: &Path, file: &str, text: &str) -> String {
    fs::write(dir.join(file), text).unwrap();
    git(dir, &["add", "--", file]).unwrap();
    git(dir, &["commit", "-m", "prueba"]).unwrap();
    git(dir, &["rev-parse", "HEAD"]).unwrap()
}

fn fixture() -> (PathBuf, String) {
    let dir = std::env::temp_dir()
        .join(uuid::Uuid::new_v4().to_string())
        .join("repo");
    fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-b", "main"]).unwrap();
    git(&dir, &["config", "user.name", "Test"]).unwrap();
    git(&dir, &["config", "user.email", "test@example.invalid"]).unwrap();
    let base = commit(&dir, "original", "base");
    (dir, base)
}

fn attempt(repo: &Path, base: &str, file: &str, text: &str) -> Attempt {
    let key = uuid::Uuid::new_v4().simple().to_string();
    let (path, branch) = plan(repo, "main", base, &key).unwrap();
    assert!(!path.exists() && tip(repo, &branch).is_err());
    let mut a = Attempt {
        path,
        branch,
        key,
        base: base.into(),
        ..Default::default()
    };
    create(repo, &a).unwrap();
    assert_eq!(inspect(repo, &a, None, false).unwrap(), base);
    assert!(inspect(repo, &a, None, true).is_err());
    a.head = Some(commit(&a.path, file, text));
    assert_eq!(
        inspect(repo, &a, None, true).unwrap(),
        a.head.as_ref().unwrap().as_str()
    );
    a
}

#[test]
fn isolated_restart_and_selective_review() {
    let (repo, base) = fixture();
    let a = attempt(&repo, &base, "one", "1");
    let b = attempt(&repo, &base, "two", "2");
    assert!(create(&repo, &a).is_err());
    assert!(discard(
        &repo,
        &Attempt {
            path: b.path.clone(),
            ..a.clone()
        }
    )
    .is_err());
    assert!(inspect(&repo, &b, a.head.as_deref(), true).is_err());
    discard(&repo, &b).unwrap();
    assert!(!b.path.exists() && tip(&repo, &b.branch).is_err());
    assert_eq!(tip(&repo, "main").unwrap(), base);
    let sha = accept(&repo, "main", &base, &[a], &mut |dir, _| {
        assert!(dir.join("one").exists() && !dir.join("two").exists());
        Ok(())
    })
    .unwrap();
    assert_eq!(tip(&repo, "main").unwrap(), sha);
    assert!(diff(&repo, &base, &sha, true).unwrap().contains("one"));
    assert!(repo.join("one").exists() && !repo.join("two").exists());
}

#[test]
fn isolated_recipe_and_interrupted_joint_publication() {
    let (repo, base) = fixture();
    let selected = [
        attempt(&repo, &base, "one", "1"),
        attempt(&repo, &base, "two", "2"),
    ];
    let joint = prepare(&repo, "main", &base, &selected, &mut |before, after, _| {
        assert_ne!(before, repo);
        assert_ne!(after, repo);
        assert_ne!(before, after);
        assert_eq!(git(before, &["rev-parse", "HEAD"])?, base);
        assert!(!before.join("one").exists() && after.join("one").exists());
        Ok(())
    })
    .unwrap();
    assert_eq!(tip(&repo, "main").unwrap(), base);
    // Simulate a crash on either side of the ff with the same persisted object.
    publish(&repo, "main", &base, &selected, &joint).unwrap();
    publish(&repo, "main", &base, &selected, &joint).unwrap();
    assert_eq!(tip(&repo, "main").unwrap(), joint);
    let moved = commit(&repo, "extra", "new");
    assert!(publish(&repo, "main", &base, &selected, &joint).is_err());
    assert_eq!(tip(&repo, "main").unwrap(), moved);
}

#[test]
fn joint_check_precedes_publication() {
    let (repo, base) = fixture();
    let selected = [
        attempt(&repo, &base, "one", "1"),
        attempt(&repo, &base, "two", "2"),
    ];
    let check = |dir: &Path, sha: &str| {
        assert!(dir.join("one").exists() && dir.join("two").exists());
        assert_eq!(git(dir, &["rev-parse", "HEAD"]).unwrap(), sha);
        assert_eq!(tip(&repo, "main").unwrap(), base);
    };
    assert_eq!(
        accept(&repo, "main", &base, &selected, &mut |dir, sha| {
            check(dir, sha);
            Err("falló".into())
        })
        .unwrap_err(),
        "falló"
    );
    let sha = accept(&repo, "main", &base, &selected, &mut |dir, sha| {
        check(dir, sha);
        Ok(())
    })
    .unwrap();
    assert_eq!(tip(&repo, "main").unwrap(), sha);
    assert!(repo.join("one").exists() && repo.join("two").exists());
}

#[test]
fn conflict_dirty_or_moved_ref_fails_closed() {
    let (repo, base) = fixture();
    let a = attempt(&repo, &base, "original", "other");
    let b = attempt(&repo, &base, "original", "different");
    assert!(accept(
        &repo,
        "main",
        &base,
        &[a.clone(), b.clone()],
        &mut |_, _| panic!()
    )
    .is_err());
    assert_eq!(tip(&repo, "main").unwrap(), base);
    assert_eq!(fs::read_to_string(repo.join("original")).unwrap(), "base");
    fs::write(a.path.join("extra"), "keep").unwrap();
    assert!(discard(&repo, &a).is_err());
    assert!(a.path.join("extra").exists());
    let moved = commit(&repo, "extra", "new");
    assert!(accept(&repo, "main", &base, &[b], &mut |_, _| panic!()).is_err());
    assert_eq!(tip(&repo, "main").unwrap(), moved);
}

#[test]
fn linear_history_cannot_smuggle_a_discarded_sibling_into_another_track() {
    let (repo, base) = fixture();
    let mut other = attempt(&repo, &base, "two", "2");
    other.track = "F2".into();
    let mut dirty = attempt(&repo, other.head.as_ref().unwrap(), "one", "1");
    dirty.track = "F1".into();
    let mut own = attempt(&repo, &base, "separate", "okay");
    own.track = "F1".into();
    discard(&repo, &other).unwrap();
    assert!(independent(
        &repo,
        "F1",
        dirty.head.as_deref().unwrap(),
        &[other.clone()]
    )
    .is_err());
    independent(&repo, "F1", own.head.as_deref().unwrap(), &[other]).unwrap();
    assert_eq!(tip(&repo, "main").unwrap(), base);
    discard(&repo, &dirty).unwrap();
    discard(&repo, &own).unwrap();
    fs::remove_dir_all(repo.parent().unwrap()).unwrap();
}
