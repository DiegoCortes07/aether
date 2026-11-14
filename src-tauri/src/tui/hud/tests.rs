use super::*;
use crate::model::Agent;
use crate::usage::{ClaudeUsageStatus, PlanUsage, UsageWindow};

const NOW: u64 = 10_000_000;
const MIN: u64 = 60_000;
const WORD: &str = "Observador conectado";
const HEAD: &str = "AETHER — Observador conectado";

fn window(label: &str, mins: Option<u64>, used: f64, resets_in_ms: Option<u64>) -> UsageWindow {
    UsageWindow { label: label.into(), used_percent: used, window_mins: mins, resets_at: resets_in_ms.map(|d| NOW + d) }
}

fn plan(agent: Agent, windows: Vec<UsageWindow>) -> PlanUsage {
    PlanUsage { agent, plan: None, windows, updated_ms: NOW, source: "test".into() }
}

#[test]
fn the_hud_is_the_single_status_row_and_carries_no_usage_text() {
    // S23: the usage strip left the HUD for the quota panel.
    let usage = [plan(Agent::Claude, vec![window("5 hours", Some(300), 42.0, Some(125 * MIN))])];
    for (usage, claude) in [(&[][..], None), (&usage[..], Some(&ClaudeUsageStatus::default()))] {
        assert_eq!(hud_model(WORD, usage, claude, NOW).line(), HEAD);
    }
}

#[test]
fn the_status_row_is_the_unfitted_observer_word() {
    assert_eq!(hud_model("Sin observador · Motivo: desconocido", &[], None, NOW).line(), "AETHER — Sin observador · Motivo: desconocido");
}

#[test]
fn the_model_carries_the_quota_panel_data_and_changes_only_when_what_it_shows_changes() {
    let a = [plan(Agent::Claude, vec![window("5 hours", Some(300), 42.0, Some(125 * MIN)), window("Weekly", Some(10_080), 12.0, None)])];
    let same_text = [plan(Agent::Claude, vec![window("5 hours", Some(300), 42.2, Some(125 * MIN + 5_000)), window("Weekly", Some(10_080), 12.0, None)])];
    let other = [plan(Agent::Claude, vec![window("5 hours", Some(300), 43.0, Some(125 * MIN)), window("Weekly", Some(10_080), 12.0, None)])];
    assert_eq!(hud_model(WORD, &a, None, NOW), hud_model(WORD, &same_text, None, NOW));
    assert_ne!(hud_model(WORD, &a, None, NOW), hud_model(WORD, &other, None, NOW));
    assert_ne!(hud_model(WORD, &a, None, NOW), hud_model("Sin observador", &a, None, NOW));
    assert_ne!(hud_model(WORD, &a, None, NOW), hud_model(WORD, &a, None, NOW + 2 * MIN));
    assert_eq!(hud_model(WORD, &a, None, NOW).quota, crate::tui::quota::quota_model(&a, None, NOW));
}

fn facts(build: Option<&str>) -> crate::observer::status_view::ObserverFacts {
    crate::observer::status_view::ObserverFacts { capture_enabled: true, write_failures: None, build: build.map(str::to_owned) }
}

fn checked(observer: Option<crate::observer::status_view::ObserverFacts>, own: &str) -> HudModel {
    hud_model(WORD, &[], None, NOW).with_build(observer.as_ref(), own)
}

#[test]
fn a_matching_build_leaves_the_hud_byte_identical() {
    let plain = hud_model(WORD, &[], None, NOW);
    let same = checked(Some(facts(Some("b1"))), "b1");
    assert_eq!(same, plain);
    assert_eq!(same.line(), plain.line());
    assert_eq!(same.line(), HEAD);
    assert!(!same.warns());
}

#[test]
fn a_different_build_warns_on_the_status_row() {
    let stale = checked(Some(facts(Some("old"))), "new");
    assert_eq!(stale.line(), format!("{HEAD} · observador de otra versión · reinícialo con: aether-tui --observer-stop"));
    assert!(stale.warns());
}

#[test]
fn a_missing_build_is_an_older_observer_and_warns_the_same() {
    let stale = checked(Some(facts(None)), "new");
    assert_eq!(stale.line(), format!("{HEAD} · {STALE_BUILD}"));
    assert!(stale.warns());
}

#[test]
fn without_observer_facts_there_is_nothing_to_compare_and_no_warning() {
    let model = checked(None, "new");
    assert_eq!(model.line(), HEAD);
    assert!(!model.warns());
}

#[test]
fn the_test_segments_are_one_plain_summary_per_provider() {
    let usage = [plan(Agent::Claude, vec![window("5 hours", Some(300), 42.0, None), window("Weekly", Some(10_080), 12.0, None)])];
    let model = hud_model(WORD, &usage, None, NOW);
    assert_eq!(model.segments, ["Claude 5h 58% restante · Sem 88% restante", "Codex sin lectura", "Antigravity sin lectura"]);
    assert_eq!(hud_model(WORD, &[], None, NOW).segments[0], "Claude sin lectura (Esperando la línea de estado)");
}

// ---------- the telemetry bar (S26) ----------

fn text(line: &Line) -> String {
    line.spans.iter().map(|s| s.content.as_ref()).collect()
}

#[test]
fn only_the_known_connected_word_is_live_and_an_unknown_word_is_never_painted_as_a_state() {
    // The words are the fixed tables of `observer` (the desktop badge's); a detail after ` · ` does not change the signal.
    let table = [
        ("Observador conectado", Signal::Live, "● conectado", theme::EMERALD),
        ("Historial incompleto · pérdida de retención", Signal::Partial, "◐ parcial", theme::AMBER),
        ("Observador ocupado", Signal::Busy, "◐ ocupado", theme::AMBER),
        ("Conectando…", Signal::Connecting, "◌ conectando", theme::CYAN),
        ("Captura local (sin observador) · Motivo: desconocido", Signal::Local, "◆ local", theme::AMBER),
        ("Sin observador", Signal::Offline, "✕ desconectado", theme::RUBY),
        ("Conexión rechazada", Signal::Offline, "✕ desconectado", theme::RUBY),
        ("Conexión perdida", Signal::Offline, "✕ desconectado", theme::RUBY),
        ("Error del observador", Signal::Offline, "✕ desconectado", theme::RUBY),
        ("Observación detenida", Signal::Offline, "✕ desconectado", theme::RUBY),
        ("Observación caída", Signal::Offline, "✕ desconectado", theme::RUBY),
        ("Estado desconocido", Signal::Other, "◇ estado", theme::NEUTRAL),
        ("observador conectado", Signal::Other, "◇ estado", theme::NEUTRAL),
        ("Observador conectado a medias", Signal::Other, "◇ estado", theme::NEUTRAL),
        ("", Signal::Other, "◇ estado", theme::NEUTRAL),
    ];
    for (word, signal, label, accent) in table {
        assert_eq!(Signal::of(word), signal, "{word:?}");
        assert_eq!(signal.reading(), (label, accent), "{word:?}");
    }
    assert_eq!(Signal::None.reading(), ("○ sin señal", theme::NEUTRAL));
}

#[test]
fn the_observer_is_a_status_chip_and_its_own_word_follows_only_when_it_says_more() {
    // Connected: the chip says it all, so «Observador conectado» is not written a second time beside it.
    let live = bar(Some(&hud_model(WORD, &[], None, NOW)), Stats::default(), None, 200);
    assert_eq!(text(&live).trim_end().strip_suffix(concat!("v", env!("CARGO_PKG_VERSION"))).unwrap().trim_end(), " ✦ AETHER │  Observador  ● conectado");
    let [label, reading] = [2, 3].map(|at| &live.spans[at]);
    assert_eq!((label.content.as_ref(), label.style), (" Observador ", Style::new().fg(theme::NEUTRAL).bg(theme::PILL_BG)));
    assert_eq!((reading.content.as_ref(), reading.style), (" ● conectado ", Style::new().fg(theme::EMERALD).bg(theme::tint(theme::EMERALD)).add_modifier(Modifier::BOLD)));
    for (word, chip) in [("Observador ocupado", "◐ ocupado"), ("Conectando…", "◌ conectando")] {
        let line = text(&bar(Some(&hud_model(word, &[], None, NOW)), Stats::default(), None, 200));
        assert!(line.starts_with(&format!(" ✦ AETHER │  Observador  {chip}  ")) && !line.contains(word), "{line:?}");
    }
    // A detail, or a state the chip only classifies, is the observer's own word: always shown, never rewritten.
    for (word, chip) in [
        ("Sin observador · Motivo: desconocido", "✕ desconectado"),
        ("Conexión perdida", "✕ desconectado"),
        ("Historial incompleto · pérdida de retención", "◐ parcial"),
        ("Observador conectado · con detalle", "● conectado"),
        ("Estado desconocido", "◇ estado"),
    ] {
        let line = text(&bar(Some(&hud_model(word, &[], None, NOW)), Stats::default(), None, 200));
        assert!(line.starts_with(&format!(" ✦ AETHER │  Observador  {chip}  {word}")), "{line:?}");
    }
    let none = bar(None, Stats::default(), None, 200);
    assert!(text(&none).starts_with(" ✦ AETHER │  Observador  ○ sin señal  sin lectura"), "{:?}", text(&none));
}

#[test]
fn engram_is_a_second_chip_of_the_same_family_with_its_address_beside_it() {
    let model = hud_model(WORD, &[], None, NOW);
    let table = [
        ("available", "● disponible", theme::EMERALD),
        ("offline", "✕ sin conexión", theme::RUBY),
        ("unknown", "◌ comprobando", theme::CYAN),
        ("unavailable", "○ no disponible", theme::NEUTRAL),
        ("a state nobody defined", "○ no disponible", theme::NEUTRAL),
    ];
    for (state, reading, accent) in table {
        assert_eq!(memory_reading(state), (reading, accent), "{state}");
        let line = bar(Some(&model), Stats::default(), Some(state), 200);
        assert!(text(&line).starts_with(&format!(" ✦ AETHER │  Observador  ● conectado  │  Engram  {reading}  127.0.0.1:7437")), "{:?}", text(&line));
        let at = line.spans.iter().position(|s| s.content == " Engram ").expect("the label");
        assert_eq!(line.spans[at].style, line.spans[2].style, "both labels look alike");
        assert_eq!(line.spans[at + 1].style, Style::new().fg(accent).bg(theme::tint(accent)).add_modifier(Modifier::BOLD));
        assert_eq!(line.spans[at + 2].style.fg, Some(theme::MUTED), "the address is a quiet detail");
    }
    // Without a chat there is no Engram reading, so no chip is invented.
    assert!(!text(&bar(Some(&model), Stats::default(), None, 200)).contains("Engram"));
}

#[test]
fn what_does_not_fit_gives_way_in_order_version_address_counters_engram() {
    let model = hud_model(WORD, &[], None, NOW);
    let stats = Stats { active: 3, resting: 2 };
    let version = concat!("v", env!("CARGO_PKG_VERSION"));
    let at = |width: usize| text(&bar(Some(&model), stats, Some("available"), width));
    let full = at(200).split("   ").next().unwrap().chars().count();
    let has = |line: &str| [version, "127.0.0.1:7437", "3 activos", "Engram"].map(|part| line.contains(part));
    assert_eq!(has(&at(full + 3 + version.len())), [true, true, true, true]);
    assert_eq!(has(&at(full)), [false, true, true, true]);
    assert_eq!(has(&at(full - 1)), [false, false, true, true]);
    let no_address = full - " 127.0.0.1:7437".len();
    assert_eq!(has(&at(no_address)), [false, false, true, true]);
    assert_eq!(has(&at(no_address - 1)), [false, false, false, true]);
    assert_eq!(has(&at(40)), [false, false, false, false]);
    for width in 0..220 {
        let line = bar(Some(&model), stats, Some("available"), width);
        assert!(text(&line).contains("● conectado"), "the observer's chip always stays: {width}");
        assert!(width < 37 || line.width() <= width, "nothing optional overflows the row: {width}");
    }
}

#[test]
fn the_counters_are_the_radars_and_are_absent_without_sessions() {
    let model = hud_model(WORD, &[], None, NOW);
    let none = text(&bar(Some(&model), Stats::default(), None, 200));
    assert!(!none.contains("activo") && !none.contains("reposo"), "{none:?}");
    let one = text(&bar(Some(&model), Stats { active: 1, resting: 0 }, None, 200));
    assert!(one.contains("● 1 activo  ○ 0 en reposo"), "{one:?}");
    let many = bar(Some(&model), Stats { active: 3, resting: 2 }, None, 200);
    assert!(text(&many).contains("● 3 activos  ○ 2 en reposo"), "{:?}", text(&many));
    let active = many.spans.iter().find(|s| s.content.contains("activos")).unwrap();
    assert_eq!(active.style.fg, Some(theme::EMERALD));
    // Nothing active: the counter is quiet, not emerald.
    let idle = bar(Some(&model), Stats { active: 0, resting: 2 }, None, 200);
    assert_eq!(idle.spans.iter().find(|s| s.content.contains("activos")).unwrap().style.fg, Some(theme::MUTED));
}

#[test]
fn the_version_sits_at_the_right_edge_and_what_does_not_fit_goes_version_first_then_the_counters() {
    let model = hud_model(WORD, &[], None, NOW);
    let stats = Stats { active: 3, resting: 2 };
    let version = concat!("v", env!("CARGO_PKG_VERSION"));
    let full = bar(Some(&model), stats, None, 120);
    assert_eq!(full.width(), 120, "the version is pushed to the right edge");
    assert!(text(&full).ends_with(&format!("{version} ")), "{:?}", text(&full));
    // The left part alone, with the counters: no room for the version beside it.
    let left = text(&bar(Some(&model), stats, None, 200)).split("   ").next().unwrap().chars().count();
    let tight = text(&bar(Some(&model), stats, None, left + 3));
    assert!(tight.contains("3 activos") && !tight.contains(version), "{tight:?}");
    // Narrower still: the counters go, the status stays.
    let narrow = text(&bar(Some(&model), stats, None, 50));
    assert!(narrow.contains("Observador  ● conectado") && !narrow.contains("activos"), "{narrow:?}");
    // Any width is safe; the status itself is never dropped (the terminal cuts what does not fit).
    for width in 0..160 {
        assert!(text(&bar(Some(&model), stats, None, width)).contains("● conectado"), "{width}");
    }
}

#[test]
fn a_stale_build_adds_its_restart_hint_in_bold_amber_after_the_word() {
    let stale = hud_model(WORD, &[], None, NOW).with_build(Some(&facts(Some("old"))), "own");
    let line = bar(Some(&stale), Stats::default(), None, 200);
    let hint = line.spans.iter().find(|s| s.content.contains(STALE_BUILD)).expect("the hint");
    assert_eq!(hint.style, Style::new().fg(theme::AMBER).add_modifier(Modifier::BOLD));
    assert!(text(&line).contains(&format!("● conectado  │ ⚠ {STALE_BUILD}")), "{:?}", text(&line));
    let same = hud_model(WORD, &[], None, NOW).with_build(Some(&facts(Some("own"))), "own");
    assert!(!text(&bar(Some(&same), Stats::default(), None, 200)).contains('⚠'));
}

// ---------- T20f (S27): what is left in DeepSeek is part of the model the tick compares ----------

#[test]
fn a_balance_reading_changes_the_model_only_when_what_it_shows_changes() {
    use crate::deepseek_balance::Report;
    let left = |total: f64, updated_ms: u64| Report::Ok { available: true, currency: "USD".into(), total, granted: 0.0, topped_up: total, updated_ms };
    let plain = hud_model(WORD, &[], None, NOW);
    let with = |report: Option<&Report>| hud_model(WORD, &[], None, NOW).with_balance(report);
    assert_eq!(with(None), plain, "no reading: the model is the one without DeepSeek");
    assert_eq!(with(Some(&Report::NoKey)), plain, "no key: nothing to show");
    assert_ne!(with(Some(&left(5.0, 1))), plain);
    // The same amount read again later draws the same thing: no redraw. A cent less is a change.
    assert_eq!(with(Some(&left(5.0, 1))), with(Some(&left(5.0, 99))));
    assert_eq!(with(Some(&left(5.001, 1))), with(Some(&left(5.0, 1))), "both read $5.00");
    assert_ne!(with(Some(&left(4.99, 1))), with(Some(&left(5.0, 1))));
    assert_eq!(with(Some(&left(5.0, 1))).segments.last().map(String::as_str), Some("DeepSeek Saldo $5.00"));
    assert_eq!(with(Some(&left(5.0, 1))).line(), HEAD, "the status row says nothing of money");
}
