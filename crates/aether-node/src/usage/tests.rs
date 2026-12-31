use super::*;

const STAT: &str = "cpu  100 0 50 800 50 0 0 0 30 0\ncpu0 50 0 25 400 25 0 0 0 15 0\ncpu1 50 0 25 400 25 0 0 0 15 0\nintr 9 9\nctxt 5\n";

#[test]
fn the_processors_are_measured_between_two_readings() {
    // What a guest used is inside `user` and is not counted twice.
    assert_eq!(ticks(STAT), Some((150, 1000)));
    assert_eq!(cpus(STAT), Some(2));
    assert_eq!(busy((150, 1000), (175, 1100)), Some(25));
    assert_eq!(busy((150, 1000), (150, 1100)), Some(0));
    assert_eq!(busy((150, 1000), (250, 1100)), Some(100));
}

#[test]
fn a_reading_that_proves_nothing_is_not_a_zero() {
    assert_eq!(busy((150, 1000), (150, 1000)), None, "no time went by");
    assert_eq!(busy((150, 1000), (140, 1100)), None);
    for text in ["", "cpu0 1 2 3 4 5\n", "cpu  1 2 3\n", "cpu  1 2 3 x 5\n"] { assert_eq!(ticks(text), None, "{text:?}"); }
    assert_eq!(mib("MemTotal: x kB\n", "MemTotal"), None);
    assert_eq!(mib("", "MemTotal"), None);
    assert_eq!(os_name("ID=debian\nPRETTY_NAME=\"\"\n"), None);
}

#[test]
fn memory_and_system_are_read_by_their_exact_name() {
    let text = "MemTotal:       32869376 kB\nMemFree:          204800 kB\nMemAvailable:   20971520 kB\nMemAvailableX: 1 kB\n";
    assert_eq!((mib(text, "MemTotal"), mib(text, "MemAvailable")), (Some(32_099), Some(20_480)));
    assert_eq!(os_name("ID=debian\nPRETTY_NAME=\"Debian GNU/Linux 13 (trixie)\"\n").as_deref(), Some("Debian GNU/Linux 13 (trixie)"));
}

#[test]
fn the_answer_names_its_machine_and_measures_this_one() {
    let answer = reply(7, "nube", &std::env::temp_dir());
    assert_eq!((&answer["rid"], &answer["ok"], &answer["result"]["machine"]), (&json!(7), &json!(true), &json!("nube")));
    let read: Usage = serde_json::from_value(answer["result"].clone()).unwrap();
    assert!(read.cpus.is_some() && read.memory_mib.is_some() && read.disk_mib.is_some() && read.up_ms.is_some(), "{answer}");
    assert_eq!(read, read.clone().checked());
}
