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
fn a_live_process_keeps_a_compact_indicator_on_narrow_hud_rows() {
    let narrow = status_bar_with_edits(None, Stats::default(), None, &Chat::default(), false, Some("p1 servidor · /processes"), 28);
    let visible: String = text(&narrow).chars().take(28).collect();
    assert!(visible.contains("● proc"), "{narrow:?}");
    let wide = status_bar_with_edits(None, Stats::default(), None, &Chat::default(), false, Some("p1 servidor · /processes"), 120);
    assert!(text(&wide).contains("p1 servidor · /processes"), "{wide:?}");
}

#[test]
fn the_hud_emphasizes_counts_without_changing_their_words_or_width() {
    let stats = Stats { sessions: 6, working: 2, ..Stats::default() };
    let line = status_bar_with_edits(None, stats, None, &Chat::default(), false, None, 120);
    assert!(text(&line).contains("6 sesiones · 2 trabajando"), "{:?}", text(&line));
    let sessions = line.spans.iter().find(|span| span.content == "6 sesiones").unwrap();
    let working = line.spans.iter().find(|span| span.content == " 2 ").unwrap();
    assert_eq!(sessions.style, Style::new().fg(theme::NEUTRAL).add_modifier(Modifier::BOLD));
    assert_eq!(working.style, theme::pill("2", theme::EMERALD).style);
    for name in theme::theme_names() {
        assert!(theme::contrast_under(name, working.style.fg.unwrap(), working.style.bg.unwrap()) >= 4.5, "{name}");
    }
}

#[test]
fn the_model_carries_the_quota_panel_data_and_changes_only_when_what_it_shows_changes() {
    let a = [plan(Agent::Claude, vec![window("5 hours", Some(300), 42.0, Some(125 * MIN)), window("Weekly", Some(10_080), 12.0, None)])];
    let same_text = [plan(Agent::Claude, vec![window("5 hours", Some(300), 42.2, Some(125 * MIN + 1)), window("Weekly", Some(10_080), 12.0, None)])];
    let other = [plan(Agent::Claude, vec![window("5 hours", Some(300), 43.0, Some(125 * MIN)), window("Weekly", Some(10_080), 12.0, None)])];
    assert_eq!(hud_model(WORD, &a, None, NOW), hud_model(WORD, &same_text, None, NOW));
    assert_ne!(hud_model(WORD, &a, None, NOW), hud_model(WORD, &other, None, NOW));
    assert_ne!(hud_model(WORD, &a, None, NOW), hud_model("Sin observador", &a, None, NOW));
    // A fixed reset clock doesn't tick down. The model changes when the reported window expires.
    assert_eq!(hud_model(WORD, &a, None, NOW), hud_model(WORD, &a, None, NOW + 1));
    assert_ne!(hud_model(WORD, &a, None, NOW), hud_model(WORD, &a, None, NOW + 125 * MIN));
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
    // The words are the fixed tables of `observer` (`badge`); a detail after ` · ` does not change the signal.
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

use crate::version::VERSION;

fn well() -> HudModel {
    hud_model(WORD, &[], None, NOW)
}

/// Six sessions, three of them working, two that need the user.
fn fleet() -> Stats {
    Stats { sessions: 6, working: 3, alerts: 2, unread: 0 }
}

/// The row with every run of spaces as one.
fn words(line: &Line) -> String {
    text(line).split_whitespace().collect::<Vec<_>>().join(" ")
}

const ACCENTS: [Color; 4] = [theme::EMERALD, theme::AMBER, theme::RUBY, theme::CYAN];

#[test]
fn a_bar_with_nothing_wrong_is_the_brand_one_sentence_and_en_linea() {
    // tui-constelacion S2: seven pieces of state became one sentence and one reading.
    let line = bar(Some(&well()), Stats { sessions: 6, working: 3, alerts: 0, unread: 0 }, Some("available"), 120);
    assert_eq!(words(&line), format!("✦ AETHER │ 6 sesiones · 3 trabajando ● en línea {VERSION}"));
    assert_eq!(line.width(), 120, "the reading and the version end at the right edge");
    assert!(text(&line).ends_with(&format!("● en línea  {VERSION} ")), "{:?}", text(&line));
    // No service is named while it is well; the working count is the only pill.
    assert!(!text(&line).contains("Observador") && !text(&line).contains("Engram") && !text(&line).contains("7437"), "{:?}", text(&line));
    assert_eq!(line.spans.iter().filter(|s| s.style.bg.is_some()).collect::<Vec<_>>(), [&theme::pill("3", theme::EMERALD)]);
    // The active count echoes the connection dot.
    let accents: Vec<&str> = line.spans.iter().filter(|s| s.style.fg.is_some_and(|fg| ACCENTS.contains(&fg))).map(|s| s.content.as_ref()).collect();
    assert_eq!(accents, [" 3 ", "●"]);
    assert_eq!(line.spans.iter().find(|s| s.content == "●").unwrap().style.fg, Some(theme::EMERALD));
    let style = |part: &str| line.spans.iter().find(|s| s.content.contains(part)).unwrap_or_else(|| panic!("{part}")).style.fg;
    assert_eq!([style("6 sesiones"), style("trabajando"), style("en línea"), style(VERSION)], [Some(theme::NEUTRAL), Some(theme::MUTED), Some(theme::MUTED), Some(theme::MUTED)]);
    // Without a chat there is no Engram reading: the observer alone decides.
    assert!(text(&bar(Some(&well()), Stats::default(), None, 120)).contains("● en línea"));
}

#[test]
fn the_sentence_counts_the_sessions_and_the_ones_that_work() {
    let sentence = |stats: Stats| words(&bar(Some(&well()), stats, None, 200));
    assert_eq!(sentence(Stats { sessions: 1, working: 1, alerts: 0, unread: 0 }), format!("✦ AETHER │ 1 sesión · 1 trabajando ● en línea {VERSION}"));
    // Nothing works: the count alone, no «0 trabajando».
    assert_eq!(sentence(Stats { sessions: 4, working: 0, alerts: 0, unread: 0 }), format!("✦ AETHER │ 4 sesiones ● en línea {VERSION}"));
    // No session on the radar: no sentence and no divider waiting for one.
    assert_eq!(sentence(Stats::default()), format!("✦ AETHER ● en línea {VERSION}"));
}

#[test]
fn what_needs_the_user_is_one_amber_pill_and_it_is_absent_at_zero() {
    let line = bar(Some(&well()), fleet(), None, 200);
    assert_eq!(words(&line), format!("✦ AETHER │ 6 sesiones · 3 trabajando 2 avisos ● en línea {VERSION}"));
    let pill = line.spans.iter().find(|s| s.content.contains("avisos")).unwrap();
    assert_eq!((pill.content.as_ref(), pill.style), (" 2 avisos ", theme::pill("x", theme::AMBER).style));
    let one = bar(Some(&well()), Stats { sessions: 2, working: 0, alerts: 1, unread: 0 }, None, 200);
    assert!(text(&one).contains("2 sesiones   1 aviso "), "{:?}", text(&one));
    assert!(!text(&bar(Some(&well()), Stats { sessions: 2, working: 1, alerts: 0, unread: 0 }, None, 200)).contains("aviso"));
    // The active count precedes the amber alert count.
    let tinted: Vec<&str> = line.spans.iter().filter(|s| s.style.bg.is_some()).map(|s| s.content.as_ref()).collect();
    assert_eq!(tinted, [" 3 ", " 2 avisos "]);
}

#[test]
fn an_observer_that_is_not_well_is_named_with_its_chip_in_place_of_en_linea() {
    // Its chip and its word are the ones the bar always had; they only stay out of the way while it is connected.
    for (word, chip) in [("Observador ocupado", "◐ ocupado"), ("Conectando…", "◌ conectando")] {
        let line = text(&bar(Some(&hud_model(word, &[], None, NOW)), Stats::default(), None, 200));
        assert!(line.starts_with(&format!(" ✦ AETHER │  Observador  {chip}  ")) && !line.contains(word) && !line.contains("en línea"), "{line:?}");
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
        assert!(line.starts_with(&format!(" ✦ AETHER │  Observador  {chip}  {word}")) && !line.contains("en línea"), "{line:?}");
    }
    let none = bar(None, Stats::default(), None, 200);
    assert!(text(&none).starts_with(" ✦ AETHER │  Observador  ○ sin señal  sin lectura") && !text(&none).contains("en línea"), "{:?}", text(&none));
    // The chip is the family's: a quiet label joined to its reading as a pill.
    let lost = bar(Some(&hud_model("Conexión perdida", &[], None, NOW)), Stats::default(), None, 200);
    let [label, reading] = [2, 3].map(|at| &lost.spans[at]);
    assert_eq!((label.content.as_ref(), label.style), (" Observador ", Style::new().fg(theme::NEUTRAL).bg(theme::PILL_BG)));
    assert_eq!((reading.content.as_ref(), reading.style), (" ✕ desconectado ", Style::new().fg(theme::RUBY).bg(theme::tint(theme::RUBY)).add_modifier(Modifier::BOLD)));
    // The sessions follow the service that fails, so what is wrong is read first.
    let with_fleet = words(&bar(Some(&hud_model("Conexión perdida", &[], None, NOW)), fleet(), None, 200));
    assert_eq!(with_fleet, format!("✦ AETHER │ Observador ✕ desconectado Conexión perdida │ 6 sesiones · 3 trabajando 2 avisos {VERSION}"));
}

#[test]
fn engram_is_named_with_its_chip_and_its_address_only_while_it_is_not_available() {
    let table = [
        ("available", "● disponible", theme::EMERALD),
        ("offline", "✕ sin conexión", theme::RUBY),
        ("unknown", "◌ comprobando", theme::CYAN),
        ("unavailable", "○ no disponible", theme::NEUTRAL),
        ("a state nobody defined", "○ no disponible", theme::NEUTRAL),
    ];
    for (state, reading, accent) in table {
        assert_eq!(memory_reading(state), (reading, accent), "{state}");
        let line = bar(Some(&well()), Stats::default(), Some(state), 200);
        if state == "available" {
            assert!(text(&line).contains("● en línea") && !text(&line).contains("Engram") && !text(&line).contains("7437"), "{:?}", text(&line));
            continue;
        }
        // The observer is well and is not named; Engram is, with where it listens.
        assert!(text(&line).starts_with(&format!(" ✦ AETHER │  Engram  {reading}  127.0.0.1:7437")), "{:?}", text(&line));
        assert!(!text(&line).contains("Observador") && !text(&line).contains("en línea"), "{:?}", text(&line));
        let at = line.spans.iter().position(|s| s.content == " Engram ").expect("the label");
        assert_eq!(line.spans[at].style, Style::new().fg(theme::NEUTRAL).bg(theme::PILL_BG));
        assert_eq!(line.spans[at + 1].style, Style::new().fg(accent).bg(theme::tint(accent)).add_modifier(Modifier::BOLD));
        assert_eq!(line.spans[at + 2].style.fg, Some(theme::MUTED), "the address is a quiet detail");
    }
    // Both fail: the observer first, then Engram.
    let both = text(&bar(Some(&hud_model("Conexión perdida", &[], None, NOW)), Stats::default(), Some("offline"), 200));
    assert!(both.starts_with(" ✦ AETHER │  Observador  ✕ desconectado  Conexión perdida │  Engram  ✕ sin conexión  127.0.0.1:7437"), "{both:?}");
}

#[test]
fn what_does_not_fit_gives_way_in_order_version_sentence_en_linea_and_the_pill_stays() {
    let at = |width: usize| text(&bar(Some(&well()), fleet(), Some("available"), width));
    let has = |line: &str| [VERSION, "6 sesiones", "en línea", "2 avisos"].map(|part| line.contains(part));
    // ` ✦ AETHER` 9, ` │ ` 3, the sentence 25, two spaces and the pill 12; then two spaces before the right part.
    let left = 9 + 3 + 25 + 12;
    let all = left + 2 + "● en línea".chars().count() + 2 + VERSION.len() + 1;
    assert_eq!(has(&at(all)), [true, true, true, true]);
    assert_eq!(has(&at(all - 1)), [false, true, true, true]);
    let no_version = left + 2 + "● en línea ".chars().count();
    assert_eq!(has(&at(no_version)), [false, true, true, true]);
    assert_eq!(has(&at(no_version - 1)), [false, false, true, true]);
    let no_sentence = 9 + 3 + 10 + 2 + "● en línea ".chars().count();
    assert_eq!(has(&at(no_sentence)), [false, false, true, true]);
    assert_eq!(has(&at(no_sentence - 1)), [false, false, false, true]);
    assert_eq!(has(&at(0)), [false, false, false, true], "the pill is never dropped (the terminal cuts what does not fit)");
    for width in 0..220 {
        let line = bar(Some(&well()), fleet(), Some("available"), width);
        assert!(width < 22 || line.width() <= width, "nothing optional overflows the row: {width}");
    }
}

#[test]
fn a_failing_service_keeps_its_chip_while_the_version_the_address_and_the_sentence_give_way() {
    let at = |width: usize| text(&bar(Some(&well()), fleet(), Some("offline"), width));
    let has = |line: &str| [VERSION, "127.0.0.1:7437", "6 sesiones", "Engram", "2 avisos"].map(|part| line.contains(part));
    // The brand 9, a divider 3, the chip 24 and its address 15, a divider 3, the sentence 25, two spaces and the pill 12.
    let full = 9 + 3 + 24 + 15 + 3 + 25 + 12;
    assert_eq!(has(&at(full + 2 + VERSION.len() + 1)), [true, true, true, true, true]);
    assert_eq!(has(&at(full)), [false, true, true, true, true]);
    assert_eq!(has(&at(full - 1)), [false, false, true, true, true]);
    assert_eq!(has(&at(full - 15)), [false, false, true, true, true]);
    assert_eq!(has(&at(full - 16)), [false, false, false, true, true]);
    assert_eq!(has(&at(20)), [false, false, false, true, true]);
    for width in 0..220 {
        let line = bar(Some(&well()), fleet(), Some("offline"), width);
        assert!(text(&line).contains("✕ sin conexión"), "the failing chip always stays: {width}");
        assert!(width < 49 || line.width() <= width, "nothing optional overflows the row: {width}");
    }
}

#[test]
fn a_stale_build_names_the_observer_and_adds_its_restart_hint_in_bold_amber() {
    let stale = hud_model(WORD, &[], None, NOW).with_build(Some(&facts(Some("old"))), "own");
    let line = bar(Some(&stale), Stats::default(), None, 200);
    let hint = line.spans.iter().find(|s| s.content.contains(STALE_BUILD)).expect("the hint");
    assert_eq!(hint.style, Style::new().fg(theme::AMBER).add_modifier(Modifier::BOLD));
    assert!(text(&line).starts_with(&format!(" ✦ AETHER │  Observador  ● conectado  │ ⚠ {STALE_BUILD}")), "{:?}", text(&line));
    assert!(!text(&line).contains("en línea"), "an observer of another build is not «en línea»");
    let same = hud_model(WORD, &[], None, NOW).with_build(Some(&facts(Some("own"))), "own");
    let line = text(&bar(Some(&same), Stats::default(), None, 200));
    assert!(!line.contains('⚠') && line.contains("● en línea"), "{line:?}");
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

#[test]
fn what_changed_unseen_is_a_cyan_pill_after_the_avisos_and_it_stays_at_every_width() {
    // terminal-manager S8: «the HUD shows the count of rows needing attention and of unread rows». The amber pill keeps
    // counting what needs the user (the radar's alert glyphs); the cyan one counts its «unread» dots.
    let stats = Stats { unread: 3, ..fleet() };
    let line = bar(Some(&well()), stats, None, 200);
    assert_eq!(words(&line), format!("✦ AETHER │ 6 sesiones · 3 trabajando 2 avisos • 3 sin leer ● en línea {VERSION}"));
    let pill = line.spans.iter().find(|s| s.content.contains(UNREAD_WORDS)).unwrap();
    assert_eq!((pill.content.as_ref(), pill.style), (" • 3 sin leer ", theme::pill("x", theme::CYAN).style));
    assert!(text(&line).contains(" 2 avisos    • 3 sin leer "), "two cells between the pills: {:?}", text(&line));
    // Alone, it follows the sentence as the amber one would.
    let alone = bar(Some(&well()), Stats { unread: 1, ..Stats { sessions: 2, working: 0, alerts: 0, unread: 0 } }, None, 200);
    assert!(text(&alone).contains("2 sesiones   • 1 sin leer "), "{:?}", text(&alone));
    // At zero there is none, and the amber pill is as it was.
    assert!(!text(&bar(Some(&well()), fleet(), None, 200)).contains(UNREAD_WORDS));
    // Like the amber pill it never gives way: the optional parts go first.
    for width in [0, 30, 60, 90] {
        let line = text(&bar(Some(&well()), stats, Some("available"), width));
        assert!(line.contains("2 avisos") && line.contains("• 3 sin leer"), "{width}: {line:?}");
    }
}

// ---------- terminal-manager S14, tui-remodel S2: the status bar says what no other panel says ----------

fn with_quota() -> HudModel {
    use crate::deepseek_balance::Report;
    let usage = [
        plan(Agent::Claude, vec![window("5 hours", Some(300), 42.0, Some(125 * MIN)), window("Weekly", Some(10_080), 75.4, None)]),
        plan(Agent::Codex, vec![window("5 hours", Some(300), 95.0, None)]),
        plan(Agent::Agy, vec![window("5 hours", Some(300), 0.0, None)]),
    ];
    hud_model(WORD, &usage, None, NOW).with_balance(Some(&Report::Ok { available: true, currency: "USD".into(), total: 5.0, granted: 0.0, topped_up: 5.0, updated_ms: 1 }))
}

fn chat(plan: bool) -> Chat {
    Chat { plan, auto: None }
}

#[test]
fn the_status_bar_names_a_quota_only_while_it_runs_low_and_nothing_another_panel_says() {
    // S2: «esto se ve con demasiada info: AETHER │ agy · gemini-4-hydrogen-high │ 3 sesiones · 1 agente alojado   • 1 sin
    // leer  │ Claude 28% · Codex 66% · Antigravity 100% · DeepSeek $2.55.» Claude has 25 % left and Codex 5 %:
    // they run low and are named. Antigravity is whole and DeepSeek has money: the quota panel says so, the bar does not.
    let line = status_bar(Some(&with_quota()), fleet(), Some("available"), &chat(false), 220);
    assert_eq!(words(&line), format!("✦ AETHER │ 6 sesiones · 3 trabajando 2 avisos │ cuota baja: Claude 25% · Codex 5% ● en línea {VERSION}"));
    // Each share in its level's colour: amber from 30 % down, ruby under 10 %.
    let fg = |part: &str| line.spans.iter().find(|s| s.content == part).unwrap_or_else(|| panic!("{part}")).style.fg;
    assert_eq!([fg("25%"), fg("5%")], [Some(theme::AMBER), Some(theme::RUBY)]);
    for gone in ["Antigravity", "DeepSeek", "$", "alojado", "deepseek-chat"] {
        assert!(!text(&line).contains(gone), "{gone}: {:?}", text(&line));
    }
    // The marks: 30 % is low, 31 % is not; 10 % is amber, 9 % ruby. A provider with no reading is absent, never 0 %.
    let left = |used: f64| status_bar(Some(&hud_model(WORD, &[plan(Agent::Codex, vec![window("5 hours", Some(300), used, None)])], None, NOW)), Stats::default(), None, &Chat::default(), 200);
    assert_eq!(words(&left(69.0)), format!("✦ AETHER ● en línea {VERSION}"), "31 % left says nothing");
    assert_eq!(words(&left(70.0)), format!("✦ AETHER │ cuota baja: Codex 30% ● en línea {VERSION}"));
    let colour = |line: &Line, part: &str| line.spans.iter().find(|s| s.content == part).unwrap_or_else(|| panic!("{part}")).style.fg;
    assert_eq!([colour(&left(90.0), "10%"), colour(&left(91.0), "9%")], [Some(theme::AMBER), Some(theme::RUBY)]);
    assert!(!text(&left(70.0)).contains("Claude") && !text(&left(70.0)).contains(" 0%"));
    // A quota that is back to whole after its reset is not low.
    let reset = hud_model(WORD, &[plan(Agent::Codex, vec![window("5 hours", Some(300), 99.0, Some(0))])], None, NOW + 1);
    assert!(!text(&status_bar(Some(&reset), Stats::default(), None, &Chat::default(), 200)).contains("cuota"));
}

#[test]
fn a_spent_deepseek_balance_is_named_in_ruby_and_one_with_money_is_not() {
    use crate::deepseek_balance::Report;
    let with = |total: f64| hud_model(WORD, &[], None, NOW).with_balance(Some(&Report::Ok { available: total > 0.0, currency: "USD".into(), total, granted: 0.0, topped_up: total, updated_ms: 1 }));
    let funded = status_bar(Some(&with(2.55)), Stats::default(), None, &Chat::default(), 200);
    assert_eq!(words(&funded), format!("✦ AETHER ● en línea {VERSION}"));
    // The quota panel reads a valid balance that is not available as «sin saldo»: that one needs the user.
    let spent = status_bar(Some(&with(0.0)), Stats::default(), None, &Chat::default(), 200);
    assert_eq!(words(&spent), format!("✦ AETHER │ DeepSeek sin saldo ● en línea {VERSION}"));
    assert_eq!(spent.spans.iter().find(|s| s.content.contains("sin saldo")).unwrap().style.fg, Some(theme::RUBY));
    // After a quota that runs low, it follows it.
    let both = hud_model(WORD, &[plan(Agent::Codex, vec![window("5 hours", Some(300), 95.0, None)])], None, NOW)
        .with_balance(Some(&Report::Ok { available: false, currency: "USD".into(), total: 0.0, granted: 0.0, topped_up: 0.0, updated_ms: 1 }));
    assert!(words(&status_bar(Some(&both), Stats::default(), None, &Chat::default(), 200)).contains("│ cuota baja: Codex 5% · DeepSeek sin saldo ●"));
}

#[test]
fn plan_mode_is_a_pill_after_the_brand_that_never_gives_way() {
    let line = status_bar(Some(&with_quota()), fleet(), Some("available"), &chat(true), 240);
    assert!(words(&line).starts_with("✦ AETHER PLAN │ 6 sesiones"), "{:?}", words(&line));
    let pill = line.spans.iter().find(|s| s.content.contains(PLAN)).unwrap();
    assert_eq!((pill.content.as_ref(), pill.style), (" PLAN ", theme::pill("x", theme::LAVENDER).style));
    for width in 0..240 {
        let line = text(&status_bar(Some(&with_quota()), fleet(), Some("available"), &chat(true), width));
        assert!(line.contains(" PLAN ") && line.contains("2 avisos"), "{width}: {line:?}");
        assert!(!text(&status_bar(Some(&with_quota()), fleet(), Some("available"), &chat(false), width)).contains("PLAN"));
    }
}

#[test]
fn the_status_bar_gives_way_the_low_quotas_first_then_the_sentence_and_never_overflows() {
    let at = |width: usize| text(&status_bar(Some(&with_quota()), fleet(), Some("available"), &chat(false), width));
    let mut seen = [false; 2];
    for width in 0..240 {
        let line = at(width);
        let (quota, sentence) = (line.contains("cuota baja: Claude 25% · Codex 5%"), line.contains("6 sesiones"));
        assert!(!quota || sentence, "{width}: the quotas go first, then the sentence: {line:?}");
        seen = [seen[0] || quota, seen[1] || sentence];
        assert!(width < 30 || status_bar(Some(&with_quota()), fleet(), Some("available"), &chat(false), width).width() <= width, "{width}: {line:?}");
    }
    assert_eq!(seen, [true; 2], "each part is shown when it fits");
    assert!(!at(30).contains("cuota") && at(30).contains("2 avisos"), "{:?}", at(30));
}

#[test]
fn without_plan_mode_or_a_low_quota_the_status_bar_is_the_quiet_bar_it_always_was() {
    assert_eq!(words(&status_bar(Some(&well()), fleet(), None, &Chat::default(), 200)), format!("✦ AETHER │ 6 sesiones · 3 trabajando 2 avisos ● en línea {VERSION}"));
    let failing = text(&status_bar(Some(&well()), Stats::default(), Some("offline"), &Chat::default(), 200));
    assert!(failing.starts_with(" ✦ AETHER │  Engram  ✕ sin conexión  127.0.0.1:7437") && !failing.contains("PLAN") && !failing.contains('%'), "{failing:?}");
}
