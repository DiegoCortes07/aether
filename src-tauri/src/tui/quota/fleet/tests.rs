use super::*;
use crate::tui::quota::{quota_model, Quota};
use ratatui::text::Line;
use std::sync::mpsc::{channel, Sender};

const HOUR: u64 = 60 * MINUTE;
const NOW: u64 = 1_000 * HOUR;

fn host(cpu: Option<u64>) -> Host {
    Host { cpu, memory_free_mb: Some(18 * 1024), memory_mb: Some(32 * 1024), disk_free_mb: Some(125 * 1024), disk_mb: Some(477 * 1024) }
}

fn usage(cpu: u64) -> Usage {
    Usage { os: Some("Debian GNU/Linux 13".into()), cpus: Some(8), cpu_percent: Some(cpu), memory_mib: Some(32_099), memory_free_mib: Some(25_856),
        disk_mib: Some(100_352), disk_free_mib: Some(54_272), up_ms: Some(5 * HOUR), stops_ms: None }
}

fn vm(power: Power) -> Gear {
    Gear { name: "aether-lab".into(), linked: true, power, since_ms: Some(NOW - 5 * HOUR), kind: Some("e2-standard-8".into()), cpus: Some(8),
        memory_mib: Some(32_768), disk_mib: Some(100 * 1024), usage: None, unmeasured: None }
}

fn on(cpu: u64) -> Gear { Gear { usage: Some((usage(cpu), NOW)), ..vm(Power::On) } }

/// What the board shows after those machines were heard in the first visit.
fn told(gears: Vec<Gear>) -> Fleet { known(gears).fleet(NOW, false) }

/// This PC and a VM that is on, for the tests of who draws them.
pub(in crate::tui) fn sample() -> Fleet { told(vec![on(12)]) }

fn known(gears: Vec<Gear>) -> Known {
    let mut known = Known { visit: 1, ..Known::default() };
    known.measured(host(Some(34)));
    known.heard(Round { gears, refused: false }, 1);
    known
}

fn text(lines: &[Line]) -> Vec<String> { lines.iter().map(|line| line.to_string().trim_end().to_owned()).collect() }

fn colours(line: &Line) -> Vec<Color> { line.spans.iter().filter(|span| !span.content.trim().is_empty()).filter_map(|span| span.style.fg).collect() }

#[test]
fn a_machine_is_a_card_with_its_state_its_processor_its_memory_and_its_disk() {
    let mut fleet = told(vec![on(12)]);
    // This PC says its own system and processors, whatever they are where the test runs.
    fleet.cards[0].spec = vec!["Windows".into(), "16 CPU".into()];
    let rows = text(&fleet.column(32, 40));
    assert_eq!(rows, [
        "▣ Este PC            ● encendido",
        "CPU   ▁▁▁▁▁▁▁▁▁▁▁▁▁▁▃        34%",
        "RAM   ━━━━━━━────────   14/32 GB",
        "Disco ━━━━━━━━━━━──── 352/477 GB",
        "Windows · 16 CPU",
        "",
        "▤ aether-lab         ● encendida",
        "CPU   ▁▁▁▁▁▁▁▁▁▁▁▁▁▁▂        12%",
        "RAM   ━━━────────────  6,1/31 GB",
        "Disco ━━━━━━━────────   45/98 GB",
        "e2-standard-8 · 8 vCPU",
        "Debian GNU/Linux 13",
        "desde hace 5 h",
    ]);
    for width in 1..90 {
        for height in 0..30 {
            let lines = fleet.column(width, height);
            assert!(lines.len() <= height && lines.iter().all(|line| line.width() <= width), "{width}x{height}: {:?}", text(&lines));
        }
        assert!(fleet.line(width).width() <= width);
    }
}

#[test]
fn what_does_not_fit_gives_way_until_each_machine_is_a_row_and_the_rest_are_counted() {
    let spare = Gear { name: "otra".into(), linked: false, usage: None, ..vm(Power::Off("apagada")) };
    let fleet = told(vec![on(12), spare]);
    let whole = text(&fleet.column(28, 40));
    assert!(whole.contains(&String::new()) && whole.contains(&"Sin vincular".to_owned()) && whole.last().unwrap().ends_with("○ apagada"), "{whole:?}");
    let tight = text(&fleet.column(28, whole.len() - 1));
    assert!(!tight.contains(&String::new()) && tight.iter().any(|row| row.starts_with("e2-standard-8")), "the air goes first: {tight:?}");
    let low = text(&fleet.column(28, 7));
    assert!(low.iter().any(|row| row == "CPU 12% · RAM 19%"), "{low:?}");
    assert_eq!(text(&fleet.column(28, 3)), ["▣ Este PC      ● 34% · 44%", "▤ aether-lab   ● 12% · 19%", "▤ otra           ○ apagada"]
        .map(|row| { let (name, said) = row.split_once("  ").unwrap(); format!("{name}{}{}", " ".repeat(28 - Line::from(name).width() - Line::from(said.trim()).width()), said.trim()) }));
    let cut = text(&fleet.column(28, 2));
    assert_eq!((cut.len(), cut[1].as_str()), (2, "+2 más: /nube"));
    // A wide panel puts the three bars side by side.
    let wide = text(&fleet.column(70, 12));
    assert!(wide.iter().any(|row| row.contains("CPU ") && row.contains("RAM ") && row.contains("Disco ") && row.contains('━')), "{wide:?}");
}

#[test]
fn what_is_nearly_full_is_said_in_colour_and_an_old_measurement_never_is() {
    assert_eq!([0, 74, 75, 89, 90, 100].map(load), [Load::Calm, Load::Calm, Load::High, Load::High, Load::Full, Load::Full]);
    let cpu = |fleet: &Fleet| colours(&fleet.column(32, 40)[7]);
    assert!(cpu(&told(vec![on(12)])).contains(&theme::CALM));
    let full = cpu(&told(vec![on(97)]));
    assert_eq!(full.iter().filter(|colour| **colour == theme::RUBY).count(), 2, "the bar and its number: {full:?}");
    // On, but nobody has been able to measure it for a while.
    let old = told(vec![Gear { usage: Some((usage(97), NOW - 12 * MINUTE)), unmeasured: Some(Unmeasured::Failed), ..vm(Power::On) }]);
    assert!(!old.cards[1].live && !cpu(&old).contains(&theme::RUBY), "{:?}", cpu(&old));
    let rows = text(&old.column(32, 40));
    assert!(rows.contains(&"medido hace 12 min".to_owned()) && rows.contains(&"no pudo medirse ahora".to_owned()), "{rows:?}");
}

#[test]
fn each_state_has_its_word_and_what_nobody_measured_has_no_bar() {
    for (power, sign, said, hint) in [
        (Power::Off("apagada"), Sign::Off, "apagada", "desde hace 5 h"),
        (Power::Off("suspendida"), Sign::Off, "suspendida", "desde hace 5 h"),
        (Power::Changing("arrancando"), Sign::Changing, "arrancando", ""),
        (Power::Deaf, Sign::Trouble, "no contesta", "encendida, pero no contesta a Aether"),
        (Power::Moved, Sign::Trouble, "otra dirección", "pide «prepara la máquina de la nube»"),
        (Power::Unknown, Sign::Unknown, "sin respuesta", "contestó hace 5 h"),
    ] {
        let fleet = told(vec![vm(power)]);
        let card = &fleet.cards[1];
        assert_eq!((card.sign, card.said.as_str(), card.cpu, &card.memory), (sign, said, None, &None), "{power:?}");
        let rows = text(&fleet.column(60, 40));
        assert!(rows.iter().any(|row| row.starts_with("▤ aether-lab") && row.ends_with(&format!("{} {said}", sign.mark()))), "{rows:?}");
        assert!(rows.iter().any(|row| row.contains(hint)), "{rows:?}");
        assert!(rows.iter().any(|row| row.contains("e2-standard-8 · 8 vCPU · 32 GB de RAM · disco de 100 GB")), "what it has is known: {rows:?}");
    }
    // Off, the last measurement would read as if it were using something.
    let off = told(vec![Gear { usage: Some((usage(50), NOW - HOUR)), ..vm(Power::Off("apagada")) }]);
    assert!(off.cards[1].cpu.is_none() && off.cards[1].disk.is_none(), "{:?}", off.cards[1]);
    // A program that is older than the measurement says what to ask for.
    let old = told(vec![Gear { unmeasured: Some(Unmeasured::OldInCloud), ..vm(Power::On) }]);
    assert!(text(&old.column(60, 40)).contains(&"para ver su uso, pide «actualiza la VM»".to_owned()));
    // A real zero is a zero, not an unknown.
    let idle = told(vec![on(0)]);
    assert_eq!(idle.cards[1].cpu, Some(0));
    assert!(text(&idle.column(32, 40))[7].ends_with(" 0%"));
}

#[test]
fn a_machine_that_stops_by_itself_says_when_and_louder_when_it_is_soon() {
    let stops = |after: u64| told(vec![Gear { usage: Some((Usage { stops_ms: Some(NOW + after), ..usage(12) }, NOW)), ..vm(Power::On) }]).cards[1].foot.clone();
    let later = stops(2 * HOUR);
    assert!(later.iter().any(|(text, asks)| text.starts_with("se apaga a las ") && !asks), "{later:?}");
    assert!(stops(10 * MINUTE).iter().any(|(text, asks)| text.starts_with("se apaga a las ") && *asks));
    assert_eq!(told(vec![on(12)]).cards[1].foot.len(), 1, "only since when it is on");
}

#[test]
fn until_the_machines_answer_in_this_visit_their_state_is_not_shown_as_known() {
    let mut known = known(vec![on(12)]);
    known.visit = 2;
    let asking = known.fleet(NOW + 3 * HOUR, false);
    assert_eq!((asking.cards[0].sign, asking.cards[1].sign, asking.cards[1].live), (Sign::On, Sign::Asking, false));
    assert!(asking.cards[1].foot.contains(&("medido hace 3 h".to_owned(), false)), "{:?}", asking.cards[1].foot);
    let paused = known.fleet(NOW + 3 * HOUR, true);
    assert_eq!((paused.cards[1].said.as_str(), paused.notes.len()), ("en pausa", 1));

    // With nobody to ask, this PC is there and the rest is said in words.
    let alone = told(Vec::new());
    assert_eq!(alone.cards.len(), 1);
    assert!(alone.notes[0].starts_with("Sin máquinas vinculadas"), "{:?}", alone.notes);
    assert_eq!(Known { visit: 1, ..Known::default() }.fleet(NOW, false).notes, ["Buscando tus máquinas…"]);
    // Google only matters for the machines that do not say it themselves.
    let refused = |gear: Gear| { let mut known = Known { visit: 1, ..Known::default() }; known.heard(Round { gears: vec![gear], refused: true }, 1); known.fleet(NOW, false).notes };
    assert_eq!((refused(on(12)).len(), refused(vm(Power::Unknown)).len()), (0, 1));
}

#[test]
fn the_processor_is_followed_along_time_and_the_newest_is_at_the_right() {
    let mut known = known(vec![on(0)]);
    for cpu in [50, 100] { known.heard(Round { gears: vec![on(cpu)], refused: false }, 1); }
    let row = text(&known.fleet(NOW, false).column(32, 40))[7].clone();
    assert!(row.starts_with("CPU") && row.contains("▁▄▇") && row.ends_with("100%"), "{row}");
    for cpu in 0..200 { known.heard(Round { gears: vec![on(cpu % 100)], refused: false }, 1); }
    assert_eq!((known.traces.len(), known.traces[0].1.len()), (1, TRACE));
    known.heard(Round::default(), 1);
    assert!(known.traces.is_empty(), "a machine that is gone leaves nothing");
}

#[test]
fn one_line_over_the_chat_names_the_machines_while_there_is_room() {
    let fleet = told(vec![on(12)]);
    assert_eq!(fleet.line(100).to_string(), "▣ Este PC CPU 34% · RAM 44%    ▤ aether-lab CPU 12% · RAM 19%");
    assert_eq!(fleet.line(50).to_string(), "▣ CPU 34% · RAM 44%    ▤ CPU 12% · RAM 19%");
    assert_eq!(fleet.line(32).to_string(), "▣ 34% · 44%    ▤ 12% · 19%");
}

#[test]
fn the_names_over_the_corner_say_which_one_is_shown_and_take_the_click() {
    let bright = |line: &Line| line.spans.iter().filter(|span| span.style.fg == Some(theme::TEXT)).map(|span| span.content.to_string()).collect::<Vec<_>>();
    assert_eq!((bright(&tabs(false, 24)), bright(&tabs(true, 24))), (vec!["CUOTAS".to_owned()], vec!["EQUIPOS".to_owned()]));
    assert_eq!(tabs(false, 24).to_string(), "CUOTAS  EQUIPOS       F8");
    assert_eq!(tabs(false, 16).to_string(), "CUOTAS  EQUIPOS", "the key goes before the names");
    assert_eq!([0, 5, 6, 7, 8, 14, 15, 23].map(tab_at), [Some(false), Some(false), None, None, Some(true), Some(true), None, None]);
    assert!(hint(false, 33).is_none());
    assert_eq!((hint(false, 34).unwrap().to_string(), hint(true, 60).unwrap().to_string()), (" F8 equipos ".into(), " F8 cuotas ".into()));
}

#[test]
fn aether_opens_with_the_quotas_and_the_choice_is_this_sessions() {
    assert!(!showing());
    let said = crate::tui::quota::shown::command("equipos");
    assert!(showing() && said.contains("/cuotas ver") && !said.contains("Alt+]"), "{said}");
    on_screen(false);
    assert!(crate::tui::quota::shown::command("máquinas").contains("Alt+]"), "a folded column is said");
    on_screen(true);
    crate::tui::quota::shown::command("ver");
    assert!(!showing());

    let quota = quota_model(&[], None, 0);
    let (titled, plain) = (quota.clone().with_machines(Some(told(vec![on(12)]))), quota.lines(60, 20));
    assert_eq!((quota.title(), titled.title()), ("Cuotas", "Equipos"));
    assert!(text(&titled.lines(60, 20))[0].starts_with("▣ Este PC"));
    assert_eq!(titled.with_machines(None).lines(60, 20), plain, "the quotas are as they were");
    assert!(Quota::empty().machines.is_none());
}

/// Answers with a machine that is on, and says what it was asked.
struct Fake(Sender<&'static str>);

impl Source for Fake {
    fn kept(&mut self) -> Round { let _ = self.0.send("kept"); Round { gears: vec![vm(Power::Unknown)], refused: false } }
    fn ask(&mut self, came: bool) -> Round { let _ = self.0.send(if came { "came" } else { "again" }); Round { gears: vec![on(12)], refused: false } }
}

#[test]
fn nobody_is_asked_until_somebody_looks_and_then_they_are_asked_again_and_again() {
    let (asked, told) = channel();
    let read = asked.clone();
    let quick = Duration::from_millis(20);
    let pace = Pace { here: quick, machines: quick, quiet: quick, again: Duration::ZERO };
    let watch = Watch::start(pace, move |_| { let _ = read.send("here"); host(Some(34)) }, Fake(asked));
    assert!(told.recv_timeout(Duration::from_millis(200)).is_err(), "opening Aether asks nobody");
    watch.look(NOW, true);
    assert!(told.recv_timeout(Duration::from_millis(200)).is_err(), "nor does a corner that is not looked at");

    let first = watch.look(NOW, false);
    assert_eq!(first.cards[0].sign, Sign::On);
    let wait = Duration::from_secs(20);
    let (mut machines, mut here) = (Vec::new(), 0);
    while machines.len() < 4 || here < 2 {
        match told.recv_timeout(wait).expect("it goes on while somebody looks") { "here" => here += 1, other => machines.push(other) }
    }
    assert_eq!(machines[..4], ["kept", "came", "again", "again"]);
    let until = Instant::now() + wait;
    while watch.look(NOW, false).cards.get(1).is_none_or(|card| card.sign != Sign::On) {
        assert!(Instant::now() < until, "its answer reaches the board");
        std::thread::sleep(quick);
    }
    drop(watch);
    // Both threads end and let go of what they hold.
    while told.recv_timeout(wait).is_ok() {}
    assert!(matches!(told.try_recv(), Err(std::sync::mpsc::TryRecvError::Disconnected)));
}

#[test]
fn sizes_and_ages_are_read_at_a_glance() {
    assert_eq!([gb(0), gb(512), gb(6_243), gb(10_240), gb(32_099), gb(488_000)], ["0", "0,5", "6,1", "10", "31", "477"]);
    assert_eq!([ago(0), ago(MINUTE), ago(61 * MINUTE), ago(47 * HOUR), ago(48 * HOUR)], ["un momento", "1 min", "1 h", "47 h", "2 días"]);
    assert_eq!(part(Some(5), Some(0)), None);
    assert_eq!(part(Some(11), Some(10)), None, "what contradicts itself is unknown");
    assert_eq!(part(Some(0), Some(1_024)).unwrap().used, 100);
}
