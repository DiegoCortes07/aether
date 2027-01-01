//! What is not in this PC, read without contacting anything real: the sessions of a VM, the steps of a job and the
//! state of every project.
use super::*;
use crate::{
    aether::{compute::vm::gcloud::{inventory::tests::{vm as instance, Google}, TestGcloudScope}, ToolOutcome},
    model::{Agent, AgentEvent, Kind},
};

const ID: &str = "11111111-1111-4111-8111-111111111111";
const SSH: &str = "compute ssh --quiet --zone=us-central1-f --project=my-project aether-lab --command=echo ";

fn read(h: &Harness, tool: &str, args: Value) -> String {
    match h.aether.dispatch_call(&Call { tool: tool.into(), args }, "¿Qué sesiones hay?", None, None, 8_000, None) {
        ToolOutcome::Result(text) => text,
        _ => panic!("a read asks for nothing"),
    }
}

/// The VM of `rig`, which is in Google, and what it answers over SSH.
fn in_google(data: &Path, status: &str, answer: &[Value]) -> (Arc<Google>, TestGcloudScope) {
    let db = Store::open(data).unwrap();
    db.conn.execute("UPDATE compute_machines SET trust='google', host='35.1.2.3'", []).unwrap();
    let ip = (status == "RUNNING").then_some("35.1.2.3");
    let text = answer.iter().map(|row| format!("{row}\n")).collect::<String>();
    let google = Arc::new(Google::new(vec![
        ("compute instances list", Ok((0, json!([instance("aether-lab", status, ip)]).to_string(), String::new()))),
        ("compute machine-types describe", Ok((0, json!({"guestCpus":8, "memoryMb":32768}).to_string(), String::new()))),
        (SSH, Ok((0, text, String::new()))),
    ]));
    let scope = TestGcloudScope::install(data, google.clone());
    (google, scope)
}

fn sent_there(google: &Google) -> Vec<String> { google.asked.lock().unwrap().iter().filter(|line| line.starts_with("compute ssh")).cloned().collect() }

#[test]
fn the_sessions_of_a_machine_are_listed_and_filtered_here_without_sending_any_words() {
    let (h, cloud, data) = rig();
    let now = now_ms();
    let (google, _scope) = in_google(&data, "RUNNING", &[
        json!({"aether":1, "who":1, "found":2, "rows":[
            {"source":"claude", "id":ID, "time":now - 60_000, "cwd":"~/web", "title":"Arregla el menú con sk-ant-api03-fixture0000AAAAAAAAAAAAAAAAAAAAAAAAAAAA"},
            {"source":"claude", "id":"$(reboot)", "time":now, "cwd":"", "title":"raro"},
        ]}),
        json!({"aether":1, "who":2, "found":1, "rows":[{"source":"codex", "id":"otra-1234", "time":now - 7_200_000, "cwd":"/srv/api", "title":"Mide la API"}]}),
        json!({"aether":1, "who":3, "closed":1}),
    ]);
    let all: Value = serde_json::from_str(&read(&h, "session_list", json!({"machine":"nube"}))).unwrap();
    assert_eq!(all["sessions"].as_array().unwrap().iter().map(|row| row["id"].as_str().unwrap()).collect::<Vec<_>>(), [ID, "otra-1234"], "{all}");
    assert_eq!((all["sessions"][0]["account"].as_str(), all["sessions"][1]["account"].as_str()), (Some("la tuya"), Some("nube")));
    assert!(!all.to_string().contains("sk-ant-api03-fixture0000"), "{all}");
    assert!(all["notRead"].as_str().unwrap().contains("nube-compila"), "{all}");

    // What is looked for stays in this PC.
    let some: Value = serde_json::from_str(&read(&h, "session_list", json!({"machine":"nube", "query":"api", "folder":"/srv/api", "source":"codex", "sinceHoursAgo":24}))).unwrap();
    assert_eq!((some["found"].as_u64(), some["sessions"][0]["id"].as_str()), (Some(1), Some("otra-1234")), "{some}");
    let commands = sent_there(&google);
    assert!(commands[0].ends_with("|base64 -d|bash -s -- list any - 0 60 nube nube-compila"), "{}", commands[0]);
    assert!(commands[1].ends_with(" list codex - 0 60 nube nube-compila") && !commands[1].contains("srv"), "{}", commands[1]);
    assert!(cloud.seen.borrow().is_empty() && google.asked.lock().unwrap().iter().all(|line| !line.contains("start")), "only looked at");
}

#[test]
fn a_session_of_a_machine_is_read_by_pages_and_searched_here() {
    let (h, _, data) = rig();
    let entries: Vec<Value> = (61..=100).map(|n| json!({"n":n, "who":if n % 2 == 0 { "assistant" } else { "user" }, "at":"2026-12-30T10:00:00Z", "text":format!("Entrada {n}")})).collect();
    let (google, _scope) = in_google(&data, "RUNNING", &[json!({"aether":1, "who":1}), json!({"aether":1, "who":2, "source":"claude", "time":now_ms(), "total":100, "entries":entries})]);
    let page: Value = serde_json::from_str(&read(&h, "session_read", json!({"machine":"NUBE", "sessionId":ID}))).unwrap();
    let shown = page["entries"].as_array().unwrap();
    assert_eq!((shown.last().unwrap()["n"].as_u64(), page["total"].as_u64(), page["machine"].as_str()), (Some(100), Some(100), Some("nube")), "{page}");
    assert!(page["before"]["at"].as_u64().is_some() && page.get("next").is_none(), "{page}");
    assert!(sent_there(&google)[0].ends_with(&format!(" read any {ID} 0 40 nube nube-compila")));

    let hit: Value = serde_json::from_str(&read(&h, "session_read", json!({"machine":"nube", "sessionId":ID, "source":"claude", "query":"entrada 77"}))).unwrap();
    assert_eq!((hit["entries"].as_array().unwrap().len(), hit["entries"][0]["n"].as_u64()), (1, Some(77)), "{hit}");
    let asked = sent_there(&google);
    assert!(asked[1].ends_with(&format!(" read claude {ID} 0 400 nube nube-compila")), "{}", asked[1]);
    read(&h, "session_read", json!({"machine":"nube", "sessionId":ID, "at":61}));
    assert!(sent_there(&google)[2].ends_with(&format!(" read any {ID} 61 40 nube nube-compila")));
}

#[test]
fn what_cannot_be_read_there_says_its_kind_and_starts_nothing() {
    let (h, _, data) = rig();
    let refused = |args: Value, kind: &str, words: &str| {
        let text = read(&h, "session_read", args);
        assert!(text.starts_with(&format!("refused: [{kind}] ")) && text.contains(words), "{text}");
    };
    refused(json!({"machine":"nube", "sessionId":ID}), "no-tool", "Google Cloud");
    let (google, scope) = in_google(&data, "TERMINATED", &[]);
    refused(json!({"machine":"nube", "sessionId":ID}), "state", "está apagada");
    refused(json!({"machine":"otra", "sessionId":ID}), "arguments", "nube");
    refused(json!({"machine":"nube", "sessionId":"x; reboot"}), "arguments", "id entero");
    refused(json!({"machine":"nube", "sessionId":ID, "source":"opencode"}), "no-tool", "OpenCode");
    assert!(sent_there(&google).is_empty() && google.asked.lock().unwrap().iter().all(|line| !line.contains("instances start")));
    drop(scope);
    refused(json!({"machine":"nube", "sessionId":ID}), "access", "Google");
    let (_google, scope) = in_google(&data, "RUNNING", &[json!({"aether":1, "who":1}), json!({"aether":1, "who":2})]);
    refused(json!({"machine":"nube", "sessionId":ID}), "state", "no tiene esa sesión");
    drop(scope);
    // It ran and went wrong: that is no refusal.
    let (_google, _scope) = in_google(&data, "RUNNING", &[]);
    let text = read(&h, "session_list", json!({"machine":"nube"}));
    assert!(text.starts_with("failed: no pude leer las sesiones de «nube»"), "{text}");
    h.aether.restrict_fixture(true);
    assert!(read(&h, "session_list", json!({"machine":"nube"})).starts_with("refused: [access] "));
}

#[test]
fn a_local_answer_says_that_it_is_only_of_this_pc_when_there_are_machines() {
    let (h, _, _) = rig();
    let list: Value = serde_json::from_str(&read(&h, "session_list", json!({"machine":""}))).unwrap();
    assert_eq!(list["machines"], json!(["nube"]), "an empty machine is this PC: {list}");
    let miss: Value = serde_json::from_str(&read(&h, "session_read", json!({"sessionId":ID}))).unwrap();
    assert_eq!((miss["error"].as_str(), miss["machines"][0].as_str()), (Some("session not found"), Some("nube")), "{miss}");
    assert!(miss["scope"].as_str().unwrap().contains("solo este PC"));
    let (cloud, db) = lab(&[]);
    let (cloud, data) = (Arc::new(cloud), home(&db));
    drop(db);
    let alone = open_aether(&cloud, &data);
    let miss: Value = serde_json::from_str(&read(&alone, "session_read", json!({"sessionId":ID}))).unwrap();
    assert_eq!(miss, json!({"error":"session not found"}), "without machines nothing else has to be said");
}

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
fn a_job_in_the_cloud_is_read_by_the_id_that_the_world_shows() {
    let (h, cloud, data) = rig();
    finished_job(&h, &cloud);
    let run = jobs(&Store::open(&data).unwrap(), None).unwrap()[0].id().to_owned();
    let id = format!("cloud-{run}");

    // Nobody saw its steps: the machine still keeps them.
    let far = cloud.clone();
    *h.aether.cloud_link.lock().unwrap() = Some(Arc::new(move |_: &Path, machine: &Machine, body: &Value| {
        if body["op"] != "agent_steps" { return far.reply(machine, body); }
        Ok(json!({"ok":true, "rid":body["rid"], "result":{"steps":[{"kind":"thinks","text":"secreto"}, {"kind":"says","text":"Miro el menú"}, {"kind":"runs","text":"npm test"}], "next":3, "more":false}}))
    }));
    let page: Value = serde_json::from_str(&read(&h, "session_read", json!({"sessionId":id}))).unwrap();
    assert_eq!(page["entries"], json!([{"n":1, "what":"dice", "text":"Miro el menú"}, {"n":2, "what":"hace", "text":"npm test"}]), "{page}");
    assert!(!h.aether.assistant.events_arc().iter().any(|event| event.text.as_deref() == Some("Miro el menú")), "old steps are no news");

    // What was seen while it ran needs no machine.
    let mut event = AgentEvent::new(Agent::Claude, id.clone(), 1_000, Kind::Message);
    event.text = Some("Lo vi en directo".into());
    h.aether.assistant.event_store().push(event);
    *h.aether.cloud_link.lock().unwrap() = Some(Arc::new(|_: &Path, _: &Machine, _: &Value| panic!("nobody has to be asked")));
    let page: Value = serde_json::from_str(&read(&h, "session_read", json!({"sessionId":id}))).unwrap();
    assert_eq!((page["entries"][0]["text"].as_str(), page["entries"][0]["at"].as_u64()), (Some("Lo vi en directo"), Some(1_000)), "{page}");

    let none = read(&h, "session_read", json!({"sessionId":"cloud-00000000000000000000000000000000"}));
    assert!(none.starts_with("refused: [state] "), "{none}");
    assert!(read(&h, "session_read", json!({"sessionId":"cloud-x"})).starts_with("refused: [arguments] "));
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
