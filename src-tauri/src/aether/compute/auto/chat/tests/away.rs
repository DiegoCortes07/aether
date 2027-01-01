//! What is not in this PC, read without contacting anything real.
use super::*;

/// An agent that left its work, whose steps nobody saw.
fn finished_job(h: &Harness, cloud: &Cloud) {
    cloud.leaves(&[("menu.md", "hecho\n")]);
    cloud.states.set(vec![(0, "completed")]);
    asked(h, cloud, json!({"action":"agent","agent":"claude","task":"Revisa el menú"}));
    h.aether.say("sí").unwrap();
    notice(h, "terminó en la nube");
    idle(h);
}

#[test]
fn the_state_without_a_project_tells_the_jobs_of_all_of_them_with_their_dates_also_when_the_machine_is_off() {
    let (h, cloud, data) = rig();
    finished_job(&h, &cloud);
    cloud.states.set(vec![(0, "off")]);
    let status = |args: Value| match h.aether.run_direct(&Call { tool: TOOL.into(), args }).unwrap() { Direct::Answer(text) => text, other => panic!("{other:?}") };
    let db = Store::open(&data).unwrap();
    let job = jobs(&db, None).unwrap().remove(0);
    let day = db.day(job.changed_ms);
    assert!(day.len() == 16 && day.starts_with("20"), "{day}");

    let text = status(json!({"action":"status"}));
    assert!(text.contains("Trabajos y entregas de todos los proyectos: 0 en marcha"), "{text}");
    let row = text.lines().find(|line| line.starts_with("- app · ")).unwrap_or_else(|| panic!("{text}"));
    assert!(row.contains(&job.id()[..8]) && row.contains("Claude en «nube» («Revisa el menú»)") && row.ends_with(&day), "{row}");
    assert!(answered(&h, &cloud, json!({"action":"status"})).lines().any(|line| line.contains("«Revisa el menú»") && line.ends_with(&day)), "its own project says it too");

    // Three days later, what happened today is none of it.
    db.conn.execute("UPDATE runs SET changed_ms=?1", [now_ms() - 3 * 24 * 3_600_000]).unwrap();
    let text = status(json!({"action":"status", "sinceHoursAgo":24}));
    assert!(text.contains("en las últimas 24 h: 0") && !text.contains("«Revisa el menú»"), "{text}");
    assert!(status(json!({"action":"status", "sinceHoursAgo":100})).contains("«Revisa el menú»"));
    assert!(matches!(h.aether.run_direct(&Call { tool: TOOL.into(), args: json!({"action":"result", "sinceHoursAgo":1}) }).unwrap(), Direct::Refused(why) if why.contains("sinceHoursAgo")));

    // A folder that this chat may not open is only counted.
    h.memory.aether_remove_root(&cloud.pc.to_string_lossy(), now_ms()).unwrap();
    let text = status(json!({"action":"status"}));
    assert!(text.contains("Y 1 de carpetas que este chat no puede abrir.") && !text.contains("- app · "), "{text}");
}
