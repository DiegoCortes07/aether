use super::autonomy::{effective_autonomy_for, set_flag, Preset, ProjectAutonomy, Scope, FLAGS, INVALID_PROJECT, UNKNOWN_FLAG};
use super::{AutonomySettings, Memory};

const PROJ: &str = r"C:\work\proj";

fn dev() -> AutonomySettings { Preset::Dev.flags() }

fn on() -> AutonomySettings { AutonomySettings { enabled: true, ..Default::default() } }

fn payload(m: &Memory) -> serde_json::Value {
    serde_json::from_str(&m.audit_list(1)[0].payload).expect("the audit payload is JSON")
}

#[test]
fn strict_is_everything_off_dev_is_exactly_its_four_switches_and_custom_is_anything_else() {
    assert_eq!(Preset::Strict.flags(), AutonomySettings::default());
    assert_eq!(dev(), AutonomySettings { enabled: true, auto_create: true, auto_spawn: true, edits: true, ..Default::default() });
    assert!(!dev().auto_kill && !dev().auto_verify && !dev().auto_message);
    assert_eq!(Preset::of(AutonomySettings::default()), Preset::Strict);
    assert_eq!(Preset::of(AutonomySettings { auto_kill: true, ..Default::default() }), Preset::Strict, "switches under a closed master switch count as off");
    assert_eq!(Preset::of(dev()), Preset::Dev);
    assert_eq!(Preset::of(AutonomySettings { auto_kill: true, ..dev() }), Preset::Custom);
    assert_eq!((Preset::parse(" DEV "), Preset::parse("strict"), Preset::parse("custom"), Preset::parse("yolo")), (Some(Preset::Dev), Some(Preset::Strict), None, None));
    assert_eq!([Preset::Strict.name(), Preset::Dev.name(), Preset::Custom.name()], ["strict", "dev", "custom"]);
}

#[test]
fn set_flag_knows_exactly_the_six_named_switches_and_refuses_any_other_word() {
    assert_eq!(FLAGS, ["enabled", "auto_spawn", "auto_kill", "auto_create", "edits", "auto_verify"]);
    let mut s = AutonomySettings::default();
    for flag in FLAGS { set_flag(&mut s, flag, true).unwrap(); }
    assert_eq!(s, AutonomySettings { enabled: true, auto_spawn: true, auto_kill: true, auto_create: true, edits: true, auto_verify: true, ..Default::default() });
    set_flag(&mut s, "AUTO_KILL", false).unwrap();
    assert!(!s.auto_kill);
    let before = s;
    assert_eq!(set_flag(&mut s, "push_initial", true), Err(UNKNOWN_FLAG.to_owned()));
    assert_eq!(set_flag(&mut s, "auto_message", true), Err(UNKNOWN_FLAG.to_owned()));
    assert_eq!(s, before, "a refused word changes nothing");
}

#[test]
fn the_master_switch_off_turns_everything_off_even_under_a_project_override() {
    let project = ProjectAutonomy { project: crate::assistant::norm(PROJ), profile: Preset::Dev, flags: dev(), updated_ms: 1 };
    assert_eq!(effective_autonomy_for(AutonomySettings::default(), Some(&project)), AutonomySettings::default());
    assert_eq!(effective_autonomy_for(AutonomySettings { edits: true, ..Default::default() }, Some(&project)), AutonomySettings::default());
    assert_eq!(effective_autonomy_for(on(), Some(&project)), dev());
    let strict = ProjectAutonomy { profile: Preset::Strict, flags: AutonomySettings::default(), ..project };
    assert_eq!(effective_autonomy_for(dev(), Some(&strict)), AutonomySettings::default(), "a strict project stays strict under a dev global");
    assert_eq!(effective_autonomy_for(dev(), None), dev());
}

#[test]
fn a_project_override_covers_its_folder_and_everything_beneath_it_but_not_a_sibling_with_a_longer_name() {
    let m = Memory::open_in_memory().unwrap();
    m.set_autonomy(&Scope::Global, on(), "test", 1).unwrap();
    m.set_autonomy(&Scope::Project(PROJ.into()), dev(), "test", 2).unwrap();
    m.set_autonomy(&Scope::Project(r"C:\work\proj\sub".into()), AutonomySettings::default(), "test", 3).unwrap();
    assert_eq!(m.effective_autonomy_for(Some(PROJ)), dev());
    assert_eq!(m.effective_autonomy_for(Some("C:/work/proj/src/lib")), dev(), "slash-insensitive, inherited by sub folders");
    if cfg!(windows) { assert_eq!(m.effective_autonomy_for(Some(r"c:\WORK\proj")), dev(), "case-insensitive on Windows"); }
    assert_eq!(m.effective_autonomy_for(Some(r"C:\work\proj\sub\deep")), AutonomySettings::default(), "the longest matching override wins");
    assert_eq!(m.effective_autonomy_for(Some(r"C:\work\proj2")), on(), "a sibling with a longer name is not beneath the project");
    assert_eq!(m.effective_autonomy_for(None), on());
    assert_eq!(m.autonomy_override_for(r"C:\work\proj\x").unwrap().map(|p| p.profile), Some(Preset::Dev));
}

#[test]
fn every_change_is_audited_with_its_scope_origin_before_and_after_in_the_same_step() {
    let m = Memory::open_in_memory().unwrap();
    m.set_autonomy(&Scope::Global, dev(), "/autonomy preset dev", 10).unwrap();
    assert_eq!(m.settings(), dev());
    let p = payload(&m);
    assert_eq!((p["scope"].as_str(), p["origin"].as_str(), p["before"]["enabled"].as_bool(), p["after"]["autoSpawn"].as_bool()), (Some("global"), Some("/autonomy preset dev"), Some(false), Some(true)));
    assert_eq!(m.audit_list(1)[0].action_kind, "autonomy_settings");

    m.set_autonomy(&Scope::Project(PROJ.into()), AutonomySettings { auto_kill: true, ..dev() }, "/autonomy set auto_kill on", 11).unwrap();
    let p = payload(&m);
    assert_eq!((p["scope"].as_str(), p["project"].as_str(), p["before"].is_null(), p["after"]["autoKill"].as_bool()), (Some("project"), Some(crate::assistant::norm(PROJ).as_str()), true, Some(true)));
    let stored = m.autonomy_override(PROJ).unwrap().unwrap();
    assert_eq!((stored.profile, stored.updated_ms, stored.flags.auto_kill), (Preset::Custom, 11, true));

    m.set_autonomy(&Scope::Project(PROJ.into()), dev(), "/autonomy preset dev", 12).unwrap();
    assert_eq!(payload(&m)["before"]["autoKill"].as_bool(), Some(true), "the previous override is the before");
    assert_eq!(m.autonomy_override(PROJ).unwrap().unwrap().profile, Preset::Dev);
    assert_eq!(m.audit_list(10).len(), 3);
}

#[test]
fn a_relative_network_or_root_project_is_refused_and_leaves_overrides_and_the_log_unchanged() {
    let m = Memory::open_in_memory().unwrap();
    for bad in ["proj", r"\\server\share\proj", "//server/share", "C:\\", "/", r"C:\work\..\proj", ""] {
        assert_eq!(m.set_autonomy(&Scope::Project(bad.into()), dev(), "test", 1), Err(INVALID_PROJECT.to_owned()), "{bad}");
    }
    assert!(m.audit_list(10).is_empty());
    assert!(m.autonomy_overrides().unwrap().is_empty());
}

#[test]
fn the_emergency_stop_closes_the_master_switch_and_clears_every_override_in_one_audited_step() {
    let m = Memory::open_in_memory().unwrap();
    m.set_autonomy(&Scope::Global, dev(), "test", 1).unwrap();
    m.set_autonomy(&Scope::Project(PROJ.into()), dev(), "test", 2).unwrap();
    m.set_autonomy(&Scope::Project(r"C:\work\other".into()), dev(), "test", 3).unwrap();
    assert_eq!(m.autonomy_emergency_stop(4).unwrap(), 2);
    assert!(!m.settings().enabled);
    assert_eq!(m.settings(), AutonomySettings { enabled: false, ..dev() }, "only the master switch moves; the other switches are kept for later");
    assert!(m.autonomy_overrides().unwrap().is_empty());
    assert_eq!(m.effective_autonomy_for(Some(PROJ)), AutonomySettings::default());
    let p = payload(&m);
    assert_eq!((p["scope"].as_str(), p["overridesCleared"].as_u64(), p["before"]["enabled"].as_bool(), p["after"]["enabled"].as_bool()), (Some("stop"), Some(2), Some(true), Some(false)));
    // Pressing it again with nothing on still answers and leaves a trace.
    assert_eq!(m.autonomy_emergency_stop(5).unwrap(), 0);
    assert_eq!(m.audit_list(10).len(), 5);
}

#[test]
fn a_damaged_override_reads_as_strict_and_auto_verify_defaults_off_in_older_values() {
    let m = Memory::open_in_memory().unwrap();
    m.set_autonomy(&Scope::Global, on(), "test", 1).unwrap();
    m.conn.lock().unwrap().execute("INSERT INTO project_autonomy_overrides VALUES (?1, 'dev', 'not json', 5)", [crate::assistant::norm(PROJ)]).unwrap();
    let damaged = m.autonomy_override(PROJ).unwrap().unwrap();
    assert_eq!((damaged.profile, damaged.flags), (Preset::Strict, AutonomySettings::default()));
    assert_eq!(m.effective_autonomy_for(Some(PROJ)), AutonomySettings::default(), "a damaged override fails closed");
    m.conn.lock().unwrap().execute("UPDATE jarvis_settings SET value = '{\"enabled\":true,\"edits\":true}'", []).unwrap();
    assert!(!m.settings().auto_verify);
    let mut s = m.settings();
    s.auto_verify = true;
    m.set_autonomy(&Scope::Global, s, "test", 2).unwrap();
    assert!(m.settings().auto_verify, "the new switch round-trips");
}

#[test]
fn a_dotdot_or_doubled_slash_folder_is_read_by_where_it_really_is() {
    let m = Memory::open_in_memory().unwrap();
    m.set_autonomy(&Scope::Global, on(), "test", 1).unwrap();
    m.set_autonomy(&Scope::Project(r"C:\work\\proj".into()), dev(), "test", 2).unwrap();
    assert_eq!(m.autonomy_overrides().unwrap()[0].project, crate::assistant::norm(PROJ), "doubled slashes collapse in the key");
    assert_eq!(m.effective_autonomy_for(Some(r"C:\work\proj\..\other")), on(), "`..` leaves the project");
    assert_eq!(m.effective_autonomy_for(Some(r"C:\work\other\..\proj\.\src")), dev(), "`..` and `.` can also lead into it");
    assert_eq!(m.effective_autonomy_for(Some(r"C:\work\\proj\src")), dev());
    assert_eq!(m.effective_autonomy_for(Some(r"C:\..\..\x")), AutonomySettings::default(), "climbing above the root fails closed");
}

#[test]
fn a_refused_change_leaves_the_global_value_and_the_log_as_they_were() {
    let m = Memory::open_in_memory().unwrap();
    m.set_autonomy(&Scope::Global, dev(), "test", 1).unwrap();
    let (before, log) = (m.settings(), m.audit_list(10).len());
    assert!(m.set_autonomy(&Scope::Project("relative".into()), on(), "test", 2).is_err());
    assert_eq!((m.settings(), m.audit_list(10).len()), (before, log));
}

#[test]
fn overrides_survive_a_memory_reset_and_are_listed_sorted() {
    let m = Memory::open_in_memory().unwrap();
    m.set_autonomy(&Scope::Project(r"C:\work\zeta".into()), dev(), "test", 1).unwrap();
    m.set_autonomy(&Scope::Project(r"C:\work\alpha".into()), dev(), "test", 2).unwrap();
    m.clear().unwrap();
    let keys: Vec<String> = m.autonomy_overrides().unwrap().into_iter().map(|p| p.project).collect();
    assert_eq!(keys, [crate::assistant::norm(r"C:\work\alpha"), crate::assistant::norm(r"C:\work\zeta")]);
}
