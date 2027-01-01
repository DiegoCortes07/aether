//! What an order gets from the cloud, over real repositories and a machine that is made up.
use super::*;
use crate::aether::compute::auto::{delivery::tests::DeliveryCloud, explain, nobody, tests::git, Work};
use crate::aether::compute::machines::Machine;
use crate::aether::compute::vm::gcloud::{GcloudRunner, TestGcloudScope};
use crate::aether::workspace::SystemRunner;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

const RED: &str = "test login::entra ... FAILED\n\nfailures:\n    login::entra\n\ntest result: FAILED. 12 passed; 1 failed; 0 ignored\n";

/// The order's own branch, with a commit that no other one has.
fn ask(cloud: &DeliveryCloud, build: bool) -> Ask {
    let (_, tip) = cloud.add_worktree_branch("aether/encargo", "src/login.rs", "pub fn entra() {}\n", "Login");
    Ask { id: "ab12".repeat(8), branch: "aether/encargo".into(), commit: tip, build }
}

fn run_with(cloud: &DeliveryCloud, db: &mut Store, ask: &Ask, did: &RefCell<Vec<String>>, go_on: &dyn Fn() -> bool, io: &Io<'_>) -> Ended {
    let repo = Checkout::new(&SystemRunner, &cloud.pc);
    follow(db, &repo, &cloud.project, ask, &Hooks { say: &|_| {}, did: &|what| did.borrow_mut().push(what), go_on }, io)
}

fn run(cloud: &DeliveryCloud, db: &mut Store, ask: &Ask) -> Ended { cloud.with(|io| run_with(cloud, db, ask, &RefCell::default(), &|| true, io)) }

fn recipes(cloud: &DeliveryCloud) -> Vec<String> {
    let mut all: Vec<String> = cloud.build_specs.borrow().values().map(|(_, recipe, _)| recipe.clone()).collect();
    all.sort();
    all
}

#[test]
fn the_branch_of_an_order_is_checked_once_and_nothing_moves() {
    let (cloud, mut db) = DeliveryCloud::new();
    let ask = ask(&cloud, true);
    let before = git(&cloud.pc, &["for-each-ref", "--format=%(refname) %(objectname)", "refs/heads"]);
    let Ended::Passed { commit, checks, files } = run(&cloud, &mut db, &ask) else { panic!("it passes") };
    assert_eq!((commit.as_str(), checks.as_slice()), (ask.commit.as_str(), &["pruebas del proyecto", "compilación para Linux", "compilación para Windows"][..]));
    assert_eq!(files.len(), 10);
    assert!(files.iter().all(|(path, sha256)| aether_run::sha256(&std::fs::read(path).unwrap()) == *sha256));
    assert_eq!(git(&cloud.pc, &["for-each-ref", "--format=%(refname) %(objectname)", "refs/heads"]), before, "no branch moves");
    assert!(matches!(run(&cloud, &mut db, &ask), Ended::Passed { .. }), "the same id is the same check");
    assert_eq!((cloud.build_calls.get(), cloud.agent_calls.get()), (1, 0));
}

#[test]
fn without_a_build_only_the_tests_of_the_project_run() {
    let (cloud, mut db) = DeliveryCloud::new();
    let ask = ask(&cloud, false);
    assert_eq!(run(&cloud, &mut db, &ask), Ended::Passed { commit: ask.commit.clone(), checks: vec!["pruebas del proyecto"], files: vec![] });
    assert_eq!(recipes(&cloud), ["full"]);
}

#[test]
fn a_red_check_is_told_apart_from_a_machine_that_failed() {
    let (cloud, mut db) = DeliveryCloud::new();
    let first = ask(&cloud, false);
    cloud.build_behavior.set(Some(Arc::new(|_, _, call| ("failed", if call == 0 { RED.into() } else { "error: No space left on device\n".into() }))));
    let Ended::Failed { check, output } = run(&cloud, &mut db, &first) else { panic!("the code failed") };
    assert!(check == "las pruebas del proyecto" && output.contains("login::entra"), "{check}: {output}");
    let second = Ask { id: "cd34".repeat(8), ..first };
    assert!(matches!(run(&cloud, &mut db, &second), Ended::Broken(_)), "no agent can repair a full disk");
    assert_eq!(cloud.agent_calls.get(), 0, "the order repairs with its own agents");
}

#[test]
fn a_check_goes_on_where_it_was_after_a_restart() {
    let (cloud, mut db) = DeliveryCloud::new();
    let ask = ask(&cloud, true);
    cloud.build_behavior.set(Some(Arc::new(|_, _, _| ("running", String::new()))));
    cloud.closing.set(true);
    assert!(matches!(run(&cloud, &mut db, &ask), Ended::Silent(_)));
    drop(db);
    let mut db = Store::open(&cloud.data_dir).unwrap();
    cloud.closing.set(false);
    for (_, run) in cloud.build_outcomes.borrow_mut().iter_mut() { run.0 = "ok"; }
    assert!(matches!(run(&cloud, &mut db, &ask), Ended::Passed { .. }));
    assert_eq!(cloud.build_calls.get(), 1);
}

#[test]
fn nothing_starts_for_a_branch_that_moved_or_once_nobody_wants_it() {
    let (cloud, mut db) = DeliveryCloud::new();
    let ask = ask(&cloud, true);
    let other = Ask { commit: git(&cloud.pc, &["rev-parse", "main"]), ..ask.clone() };
    assert_eq!(run(&cloud, &mut db, &other), Ended::Moved);
    let gone = cloud.with(|io| run_with(&cloud, &mut db, &ask, &RefCell::default(), &|| false, io));
    assert!(matches!(gone, Ended::Broken(_)), "{gone:?}");
    assert_eq!((cloud.build_calls.get(), registry::list(&db, &cloud.project).unwrap().len()), (0, 0));
}

#[test]
fn what_the_user_cancels_is_not_a_machine_that_failed() {
    let (cloud, mut db) = DeliveryCloud::new();
    let ask = ask(&cloud, true);
    cloud.build_behavior.set(Some(Arc::new(|_, _, _| ("running", String::new()))));
    cloud.closing.set(true);
    run(&cloud, &mut db, &ask);
    cloud.closing.set(false);
    let repo = Checkout::new(&SystemRunner, &cloud.pc);
    let other = Ask { id: "cd34".repeat(8), ..ask.clone() };
    assert!(matches!(run(&cloud, &mut db, &other), Ended::Busy(_)), "one delivery at a time in a project");
    cloud.with(|io| cancel_delivery(&mut db, &repo, &cloud.project, Some(&ask.id), io)).unwrap();
    assert_eq!(run(&cloud, &mut db, &ask), Ended::Cancelled);
}

/// Google Cloud with one machine, which is off until somebody turns it on.
struct Google { on: Arc<AtomicBool>, starts: AtomicUsize }

/// What the machine answers. It goes off by itself, and every time it is asked it says when.
fn answer(cloud: &DeliveryCloud, on: &AtomicBool, stops_ms: u64, machine: &Machine, body: &Value) -> Result<Value, String> {
    if !on.load(Ordering::SeqCst) { return Err("remote outcome unknown".into()); }
    let mut reply = cloud.reply(machine, body)?;
    if matches!(body["op"].as_str(), Some("hello" | "probe")) { reply["result"]["stops_ms"] = json!(stops_ms); }
    Ok(reply)
}

const HOURS: u64 = 60 * 60_000;

impl GcloudRunner for Google {
    fn run(&self, args: &[String], _: Option<&[u8]>, _: Duration) -> Result<(i32, String, String), String> {
        let said = args.join(" ");
        let machine = |status: &str| json!({
            "name": "aether-lab", "zone": "https://www.googleapis.com/compute/v1/projects/lab-1/zones/us-central1-f", "status": status,
            "machineType": "https://www.googleapis.com/compute/v1/projects/lab-1/zones/us-central1-f/machineTypes/e2-standard-8",
            "lastStartTimestamp": "2026-12-29T12:36:08.655-08:00", "networkInterfaces": [{ "accessConfigs": [{ "natIP": "35.188.64.255" }] }],
        });
        let out = if said.starts_with("auth list") { r#"[{"account":"user@example.com","status":"ACTIVE"}]"#.to_owned() }
            else if said.starts_with("config get-value project") { "lab-1\n".to_owned() }
            else if said.starts_with("compute instances list") { json!([machine(if self.on.load(Ordering::SeqCst) { "RUNNING" } else { "TERMINATED" })]).to_string() }
            else if said.starts_with("compute instances start") { self.starts.fetch_add(1, Ordering::SeqCst); self.on.store(true, Ordering::SeqCst); String::new() }
            else if said.starts_with("compute instances describe") { machine("RUNNING").to_string() }
            // Whether it takes commands yet.
            else if said.starts_with("compute ssh ") && said.ends_with(" --command=true") { String::new() }
            else { panic!("nobody asked for this: {said}") };
        Ok((0, out, String::new()))
    }
}

#[test]
fn a_machine_that_is_off_is_turned_on_and_nothing_else_is_changed_in_it() {
    let (cloud, mut db) = DeliveryCloud::new();
    db.conn.execute("UPDATE compute_machines SET trust='google', host='35.188.64.255'", []).unwrap();
    let on = Arc::new(AtomicBool::new(false));
    let google = Arc::new(Google { on: on.clone(), starts: AtomicUsize::new(0) });
    let _scope = TestGcloudScope::install(&cloud.data_dir, google.clone());
    let ask = ask(&cloud, false);
    let did = RefCell::new(Vec::new());
    let look = |db: &mut Store| {
        let io = Io {
            events: None, now: &|| cloud.now.get(), say: &|what| cloud.said.borrow_mut().push(what.into()),
            request: &|_, machine, body| answer(&cloud, &on, cloud.now.get() + 8 * HOURS, machine, body),
            wait: &|time| { cloud.now.set(cloud.now.get() + time.as_millis() as u64); true },
        };
        run_with(&cloud, db, &ask, &did, &|| true, &io)
    };
    // It goes off half way: whoever follows the check turns it on again.
    cloud.build_behavior.set(Some(Arc::new(|_, _, _| ("running", String::new()))));
    let off = on.clone();
    *cloud.on_build_start.borrow_mut() = Some(Arc::new(move |_| off.store(false, Ordering::SeqCst)));
    let ended = look(&mut db);
    assert!(matches!(ended, Ended::Busy(_)), "{ended:?}\n{:?}\n{:#?}", did.borrow(), cloud.said.borrow());
    assert_eq!((google.starts.load(Ordering::SeqCst), did.borrow().as_slice()), (2, &["Prendí la VM «aether-lab» de Google Cloud".to_owned(), "Prendí la VM «aether-lab» de Google Cloud".to_owned()][..]));
    for (_, run) in cloud.build_outcomes.borrow_mut().iter_mut() { run.0 = "ok"; }
    let ended = look(&mut db);
    assert!(matches!(ended, Ended::Passed { .. }), "{ended:?}\n{:#?}", cloud.said.borrow());
    assert_eq!((cloud.build_calls.get(), google.starts.load(Ordering::SeqCst)), (1, 2));
}

#[test]
fn a_machine_about_to_go_off_is_left_to_go_off_and_turned_on_again() {
    let (cloud, mut db) = DeliveryCloud::new();
    db.conn.execute("UPDATE compute_machines SET trust='google', host='35.188.64.255'", []).unwrap();
    let on = Arc::new(AtomicBool::new(true));
    let google = Arc::new(Google { on: on.clone(), starts: AtomicUsize::new(0) });
    let _scope = TestGcloudScope::install(&cloud.data_dir, google.clone());
    let ask = ask(&cloud, false);
    let (did, left) = (RefCell::new(Vec::new()), Cell::new(23 * 60_000));
    let look = |db: &mut Store| {
        let io = Io {
            events: None, now: &|| cloud.now.get(), say: &|what| cloud.said.borrow_mut().push(what.into()),
            request: &|_, machine, body| answer(&cloud, &on, cloud.now.get() + left.get(), machine, body),
            wait: &|time| { cloud.now.set(cloud.now.get() + time.as_millis() as u64); true },
        };
        run_with(&cloud, db, &ask, &did, &|| true, &io)
    };
    let ended = look(&mut db);
    assert!(matches!(&ended, Ended::Busy(why) if why.contains("antes de apagarse sola") && why.ends_with("espero a que se apague y la prendo de nuevo")), "{ended:?}");
    assert_eq!((google.starts.load(Ordering::SeqCst), cloud.build_calls.get()), (0, 0), "others may be using it");
    on.store(false, Ordering::SeqCst);
    left.set(8 * HOURS);
    cloud.now.set(cloud.now.get() + HOURS);
    let ended = look(&mut db);
    assert!(matches!(ended, Ended::Passed { .. }), "{ended:?}\n{:#?}", cloud.said.borrow());
    assert_eq!((google.starts.load(Ordering::SeqCst), did.borrow().as_slice()), (1, &["Prendí la VM «aether-lab» de Google Cloud".to_owned()][..]));
}

#[test]
fn a_reason_goes_to_whoever_can_do_something_about_it() {
    let (cloud, db) = DeliveryCloud::new();
    let build = Work::Build { level: "full" };
    let kind = |why: &str| match refused(&db, why.into()) { Ended::Nowhere(_) => "nowhere", Ended::Yours(_) => "yours", Ended::Silent(_) => "silent", Ended::Busy(_) => "busy", _ => "broken" };
    let with = |sql: &str| { db.conn.execute(sql, []).unwrap(); nobody(&db, &cloud.project, &build, None).unwrap() };
    assert_eq!(kind(&with("UPDATE compute_machines SET state='paused'")), "yours");
    assert_eq!(kind(&with("UPDATE compute_machines SET state='blocked'")), "yours");
    assert_eq!(kind(&with("UPDATE compute_machines SET state='removed'")), "nowhere", "there is none");
    assert_eq!(kind(&explain("taller", "remote outcome unknown".into())), "silent");
    assert_eq!(kind(&explain("taller", "SSH key refused".into())), "yours");
    assert_eq!(kind("vincula una VM de Google revisada que cubra todo el plazo; usa /gasto manual ayuda"), "yours");
    assert_eq!(kind("se cortó la subida"), "broken");
    // One of the user's own that goes off: nobody here can turn it on.
    assert_eq!(kind("a «taller» le quedan 23 minutos útiles antes de apagarse sola y hacen falta 45. Detenla e iníciala para que el plazo vuelva a empezar"), "yours");
}


/// Its order was paused half way, or the window that followed it was closed, and the machine ended it since.
#[test]
fn one_that_nobody_follows_any_more_holds_no_check_of_another_branch() {
    let (cloud, mut db) = DeliveryCloud::new();
    // A machine of today, where builds wait for their turn.
    cloud.build_caps.borrow_mut().push(aether_run::BUILD_QUEUE_CAPABILITY);
    let first = ask(&cloud, false);
    cloud.build_behavior.set(Some(Arc::new(|_, _, _| ("running", String::new()))));
    cloud.closing.set(true);
    assert!(matches!(run(&cloud, &mut db, &first), Ended::Silent(_)));
    cloud.closing.set(false);
    cloud.build_behavior.set(None);
    for (_, run) in cloud.build_outcomes.borrow_mut().iter_mut() { run.0 = "ok"; }
    let (_, tip) = cloud.add_worktree_branch("aether/encargo-otro", "src/otro.rs", "pub fn otro() {}\n", "Otro");
    let second = Ask { id: "cd34".repeat(8), branch: "aether/encargo-otro".into(), commit: tip, build: false };
    let ended = run(&cloud, &mut db, &second);
    assert!(matches!(ended, Ended::Passed { .. }), "{ended:?}");
}
