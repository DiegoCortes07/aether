//! What Google says of the VMs of the person: whether each one is on, and what was rented. It only reads.
use super::{brief_err, parse_instance_value, safe_gcp_token, GcloudRunner};
use crate::timeutil::parse_iso_ms;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(25);

/// A VM as Google describes it. It is also kept, for when Google cannot be asked.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub(in crate::aether::compute) struct Rented {
    pub project: String,
    pub zone: String,
    pub name: String,
    /// In the words of Google: `RUNNING`, `TERMINATED`…
    pub status: String,
    pub machine_type: String,
    pub cpus: Option<u64>,
    pub memory_mib: Option<u64>,
    pub disk_gb: Option<u64>,
    pub started_ms: Option<u64>,
    pub stopped_ms: Option<u64>,
    /// The address it has now. It changes, so it is not kept.
    #[serde(skip)]
    pub ip: Option<String>,
}

impl Rented {
    fn is(&self, other: &Self) -> bool {
        (&self.project, &self.zone, &self.name) == (&other.project, &other.zone, &other.name)
    }

    pub fn is_on(&self) -> bool { self.status == "RUNNING" }

    pub fn is_off(&self) -> bool { matches!(self.status.as_str(), "TERMINATED" | "STOPPED" | "SUSPENDED") }

    pub fn says(&self) -> &'static str {
        match self.status.as_str() {
            "RUNNING" => "encendida",
            "TERMINATED" | "STOPPED" => "apagada",
            "SUSPENDED" => "suspendida",
            "STOPPING" | "SUSPENDING" | "PENDING_STOP" => "apagándose",
            "PROVISIONING" | "STAGING" => "arrancando",
            "REPAIRING" => "en reparación",
            _ => "en un estado que Aether no conoce",
        }
    }
}

/// What Aether already knows of a machine that it reaches in Google.
pub(in crate::aether::compute) struct Known {
    pub host: String,
    pub last: Option<Rented>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::aether::compute) struct Seen {
    /// One for each machine that was asked about, in the same order. `None` when Google does not have it.
    pub linked: Vec<Option<Rented>>,
    pub others: Vec<Rented>,
}

/// One message for each project, which says everything but what a type of machine has. That never changes: it is asked
/// the first time only.
pub(in crate::aether::compute) fn look(runner: &dyn GcloudRunner, known: &[Known]) -> Result<Seen, String> {
    let mut projects: Vec<Option<&str>> = known.iter().map(|k| k.last.as_ref().map(|vm| vm.project.as_str())).collect();
    projects.sort_unstable();
    projects.dedup();
    let mut vms: Vec<Rented> = Vec::new();
    for project in projects {
        for vm in list(runner, project)? {
            if !vms.iter().any(|seen| seen.is(&vm)) { vms.push(vm); }
        }
    }
    let mut linked: Vec<Option<Rented>> = known.iter()
        .map(|k| take(&mut vms, |vm| k.last.as_ref().is_some_and(|last| last.is(vm)))).collect();
    for (k, found) in known.iter().zip(&mut linked) {
        if found.is_none() { *found = take(&mut vms, |vm| vm.ip.as_deref() == Some(k.host.as_str())); }
    }
    // A stopped VM may have no address. The only one of the project can only be the only machine that is missing.
    let missing: Vec<usize> = (0..known.len()).filter(|at| linked[*at].is_none()).collect();
    if let ([only], [vm]) = (&missing[..], &vms[..]) {
        if vm.ip.is_none() && known[*only].last.is_none() { linked[*only] = vms.pop(); }
    }
    for vm in linked.iter_mut().flatten() {
        let before = known.iter().filter_map(|k| k.last.as_ref()).find(|last| last.machine_type == vm.machine_type && last.cpus.is_some());
        let size = match before {
            Some(last) => last.cpus.zip(last.memory_mib),
            None => written(&vm.machine_type).or_else(|| size(runner, vm)),
        };
        if let Some((cpus, memory)) = size { (vm.cpus, vm.memory_mib) = (Some(cpus), Some(memory)); }
    }
    Ok(Seen { linked, others: vms })
}

fn take(vms: &mut Vec<Rented>, wanted: impl Fn(&Rented) -> bool) -> Option<Rented> {
    let at = vms.iter().position(|vm| wanted(vm))?;
    Some(vms.remove(at))
}

/// Without a project, the one that gcloud has chosen. All the zones: a VM may be in any of them.
fn list(runner: &dyn GcloudRunner, project: Option<&str>) -> Result<Vec<Rented>, String> {
    let mut args = ["compute", "instances", "list"].map(str::to_owned).to_vec();
    if let Some(project) = project.filter(|id| safe_gcp_token(id)) { args.push(format!("--project={project}")); }
    let items: Vec<Value> = ask(runner, args)?;
    Ok(items.iter().filter_map(parse).collect())
}

fn ask<T: serde::de::DeserializeOwned>(runner: &dyn GcloudRunner, mut args: Vec<String>) -> Result<T, String> {
    args.extend(["--format=json".to_owned(), "--quiet".to_owned()]);
    let (code, out, err) = runner.run(&args, None, TIMEOUT).map_err(|why| reason(&why))?;
    if code != 0 { return Err(reason(&brief_err(&err, &out))); }
    serde_json::from_str(&out).map_err(|_| "la respuesta de gcloud no se entiende".into())
}

/// What the person can do about it. The rest is what gcloud said, without the address of any account.
fn reason(why: &str) -> String {
    let low = why.to_lowercase();
    let says = |words: &[&str]| words.iter().any(|word| low.contains(word));
    if says(&["gcloud_not_found"]) { return "en este PC no está instalado gcloud, el programa de Google".into(); }
    if says(&["auth login", "reauth", "credential", "active account"]) {
        return "gcloud no tiene la sesión abierta; ejecuta «gcloud auth login»".into();
    }
    if says(&["[project]"]) { return "gcloud no tiene ningún proyecto elegido; ejecuta «gcloud config set project <ID>»".into(); }
    why.split_whitespace().filter(|word| !word.contains('@')).collect::<Vec<_>>().join(" ")
}

fn parse(item: &Value) -> Option<Rented> {
    let project = item.get("zone")?.as_str()?.split("/projects/").nth(1)?.split('/').next()?;
    let vm = parse_instance_value(item, project)?;
    let time = |name: &str| item.get(name).and_then(Value::as_str).and_then(instant);
    let disks = item.get("disks").and_then(Value::as_array);
    Some(Rented {
        // One disk of unknown size makes the whole unknown.
        disk_gb: disks.and_then(|all| all.iter().map(|disk| number(&disk["diskSizeGb"])).sum::<Option<u64>>()).filter(|gb| *gb > 0),
        started_ms: time("lastStartTimestamp"),
        stopped_ms: time("lastStopTimestamp"),
        project: vm.project, zone: vm.zone, name: vm.name, status: vm.status.to_uppercase(),
        machine_type: vm.machine_type, cpus: None, memory_mib: None, ip: vm.nat_ip,
    })
}

/// Google writes some numbers as text.
fn number(value: &Value) -> Option<u64> { value.as_u64().or_else(|| value.as_str()?.parse().ok()) }

/// Google writes the hour of its own offices: «2026-12-29T12:36:08.655-08:00».
fn instant(text: &str) -> Option<u64> {
    let text = text.trim();
    if text.ends_with('Z') { return parse_iso_ms(text); }
    let (local, zone) = text.split_at_checked(text.len().checked_sub(6)?)?;
    let (hours, minutes) = zone.get(1..)?.split_once(':')?;
    let away = (hours.parse::<u64>().ok()? * 60 + minutes.parse::<u64>().ok()?) * 60_000;
    let at = parse_iso_ms(&format!("{local}Z"))?;
    match zone.as_bytes()[0] { b'-' => at.checked_add(away), b'+' => at.checked_sub(away), _ => None }
}

/// Processors and MiB of a type whose name carries them, as in «e2-custom-4-8192».
fn written(machine_type: &str) -> Option<(u64, u64)> {
    let mut numbers = machine_type.split_once("custom-")?.1.split('-').map(|n| n.parse().ok());
    Some((numbers.next()??, numbers.next()??))
}

fn size(runner: &dyn GcloudRunner, vm: &Rented) -> Option<(u64, u64)> {
    if ![&vm.machine_type, &vm.zone, &vm.project].into_iter().all(|word| safe_gcp_token(word)) { return None; }
    let args = vec!["compute".into(), "machine-types".into(), "describe".into(), vm.machine_type.clone(),
        format!("--zone={}", vm.zone), format!("--project={}", vm.project)];
    let kind: Value = ask(runner, args).ok()?;
    Some((number(&kind["guestCpus"])?, number(&kind["memoryMb"])?))
}

#[cfg(test)]
pub(in crate::aether::compute) mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Mutex;

    /// Answers each question with the first line whose beginning it is, and keeps what was asked.
    pub(in crate::aether::compute) struct Google {
        pub asked: Mutex<Vec<String>>,
        pub says: Vec<(&'static str, Result<(i32, String, String), String>)>,
    }

    impl Google {
        pub fn new(says: Vec<(&'static str, Result<(i32, String, String), String>)>) -> Self { Self { asked: Mutex::default(), says } }
        pub fn of(vms: Value) -> Self {
            Self::new(vec![
                ("compute instances list", Ok((0, vms.to_string(), String::new()))),
                ("compute machine-types describe e2-standard-8", Ok((0, json!({"guestCpus":8, "memoryMb":32768}).to_string(), String::new()))),
            ])
        }
        fn asked(&self) -> Vec<String> { self.asked.lock().unwrap().clone() }
    }

    impl GcloudRunner for Google {
        fn run(&self, args: &[String], stdin: Option<&[u8]>, _: Duration) -> Result<(i32, String, String), String> {
            assert!(stdin.is_none());
            let line = args.join(" ");
            self.asked.lock().unwrap().push(line.clone());
            self.says.iter().find(|(start, _)| line.starts_with(start)).map_or_else(|| Err(format!("nobody asks «{line}»")), |(_, said)| said.clone())
        }
    }

    pub(in crate::aether::compute) fn vm(name: &str, status: &str, ip: Option<&str>) -> Value {
        json!({
            "name":name, "status":status,
            "zone":"https://www.googleapis.com/compute/v1/projects/my-project/zones/us-central1-f",
            "machineType":"https://www.googleapis.com/compute/v1/projects/my-project/zones/us-central1-f/machineTypes/e2-standard-8",
            "lastStartTimestamp":"2026-12-29T12:36:08.655-08:00", "lastStopTimestamp":"2026-12-29T10:00:00.000-08:00",
            "disks":[{"boot":true, "diskSizeGb":"100"}, {"diskSizeGb":"20"}],
            "networkInterfaces":[{"accessConfigs":ip.map_or_else(|| json!([{}]), |ip| json!([{"natIP":ip}]))}],
        })
    }

    fn at(host: &str, last: Option<&Rented>) -> Known { Known { host: host.into(), last: last.cloned() } }

    #[test]
    fn google_says_the_state_and_what_was_rented_and_the_type_is_asked_once() {
        let google = Google::of(json!([vm("other", "TERMINATED", None), vm("lab", "RUNNING", Some("35.1.2.3"))]));
        let seen = look(&google, &[at("35.1.2.3", None)]).unwrap();
        let lab = seen.linked[0].clone().unwrap();
        assert_eq!((lab.name.as_str(), lab.project.as_str(), lab.zone.as_str(), lab.says()), ("lab", "my-project", "us-central1-f", "encendida"));
        assert_eq!((lab.cpus, lab.memory_mib, lab.disk_gb), (Some(8), Some(32_768), Some(120)));
        assert_eq!(lab.started_ms, parse_iso_ms("2026-12-29T20:36:08.655Z"));
        assert_eq!((seen.others.len(), seen.others[0].name.as_str(), seen.others[0].cpus), (1, "other", None));
        assert_eq!(google.asked(), ["compute instances list --format=json --quiet",
            "compute machine-types describe e2-standard-8 --zone=us-central1-f --project=my-project --format=json --quiet"]);

        // Later it stops and loses its address, or starts with another one: it is still the same VM.
        for (status, ip, says) in [("TERMINATED", None, "apagada"), ("RUNNING", Some("35.9.9.9"), "encendida")] {
            let google = Google::of(json!([vm("other", "RUNNING", None), vm("lab", status, ip)]));
            let again = look(&google, &[at("35.1.2.3", Some(&lab))]).unwrap().linked[0].clone().unwrap();
            assert_eq!((again.name.as_str(), again.says(), again.cpus), ("lab", says, Some(8)));
            assert_eq!(google.asked(), ["compute instances list --project=my-project --format=json --quiet"]);
        }
    }

    #[test]
    fn a_vm_without_address_is_only_recognized_when_it_can_be_no_other() {
        let missing = |vms: Value, known: &[Known]| look(&Google::of(vms), known).unwrap().linked.iter().filter(|vm| vm.is_none()).count();
        assert_eq!(missing(json!([vm("lab", "TERMINATED", None)]), &[at("35.1.2.3", None)]), 0);
        assert_eq!(missing(json!([vm("lab", "TERMINATED", None), vm("other", "TERMINATED", None)]), &[at("35.1.2.3", None)]), 1);
        assert_eq!(missing(json!([vm("lab", "TERMINATED", None)]), &[at("35.1.2.3", None), at("35.1.2.4", None)]), 2);
        assert_eq!(missing(json!([vm("lab", "RUNNING", Some("35.9.9.9"))]), &[at("35.1.2.3", None)]), 1);
        let gone = Rented { project: "my-project".into(), zone: "us-central1-f".into(), name: "gone".into(), ..Rented::default() };
        assert_eq!(missing(json!([vm("lab", "TERMINATED", None)]), &[at("35.1.2.3", Some(&gone))]), 1, "that one was another VM");
        assert_eq!(missing(json!([]), &[at("35.1.2.3", None)]), 1);
    }

    #[test]
    fn why_google_did_not_answer_is_said_without_naming_an_account() {
        let why = |said: Result<(i32, String, String), String>| look(&Google::new(vec![("compute instances list", said)]), &[at("35.1.2.3", None)]).unwrap_err();
        let failed = |text: &str| why(Ok((1, String::new(), text.into())));
        assert!(why(Err("gcloud_not_found: nada".into())).contains("no está instalado gcloud"));
        assert!(failed("ERROR: You do not currently have an active account selected. Please run: $ gcloud auth login").contains("«gcloud auth login»"));
        assert!(failed("ERROR: The required property [project] is not currently set.").contains("ningún proyecto elegido"));
        let refused = failed("ERROR: User [person@example.com] does not have permission to list");
        assert!(refused.contains("does not have permission") && !refused.contains('@'), "{refused}");
        assert!(why(Ok((0, "{".into(), String::new()))).contains("no se entiende"));
    }

    #[test]
    fn what_google_leaves_out_stays_unknown() {
        let mut bare = vm("lab", "RUNNING", Some("35.1.2.3"));
        for name in ["disks", "lastStartTimestamp", "lastStopTimestamp"] { bare.as_object_mut().unwrap().remove(name); }
        bare["machineType"] = json!("n4-unknown-2");
        let lab = look(&Google::of(json!([bare])), &[at("35.1.2.3", None)]).unwrap().linked[0].clone().unwrap();
        assert_eq!((lab.cpus, lab.memory_mib, lab.disk_gb, lab.started_ms, lab.stopped_ms), (None, None, None, None, None));
        assert_eq!(written("e2-custom-4-8192"), Some((4, 8192)));
        assert_eq!(written("custom-2-4096"), Some((2, 4096)));
        assert_eq!(written("n2-custom-8-65536-ext"), Some((8, 65_536)));
        assert_eq!((written("e2-custom-medium-2048"), written("e2-standard-8")), (None, None));
        assert_eq!(instant("2026-12-29T12:36:08+05:30"), parse_iso_ms("2026-12-29T07:06:08Z"));
        for text in ["", "ayer", "2026-12-29T12:36:08", "2026-12-29T12:36:08x08:00"] { assert_eq!(instant(text), None, "{text}"); }
    }
}
