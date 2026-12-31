use super::*;
use crate::model::Agent;
use crate::usage::{ClaudeUsageState, ClaudeUsageStatus, OauthState, OauthStatus, PlanUsage, UsageWindow};
use ratatui::style::{Color, Modifier, Style};

const NOW: u64 = 10_000_000;
const MIN: u64 = 60_000;

fn window(label: &str, mins: Option<u64>, used: f64, resets_in_ms: Option<u64>) -> UsageWindow {
    UsageWindow { label: label.into(), used_percent: used, window_mins: mins, resets_at: resets_in_ms.map(|d| NOW + d) }
}

fn plan(agent: Agent, windows: Vec<UsageWindow>) -> PlanUsage {
    PlanUsage { agent, plan: None, windows, updated_ms: NOW, source: "test".into() }
}

fn status(state: ClaudeUsageState, oauth: Option<(OauthState, Option<u64>)>) -> ClaudeUsageStatus {
    ClaudeUsageStatus { state, last_received_ms: None, oauth: oauth.map(|(state, retry_in_mins)| OauthStatus { state, retry_in_mins }) }
}

fn model(usage: &[PlanUsage], claude: Option<&ClaudeUsageStatus>) -> Quota {
    quota_model(usage, claude, NOW)
}

/// The panel as text, one string per drawn row.
fn text(q: &Quota, width: usize, height: usize) -> Vec<String> {
    q.lines(width, height).iter().map(|l| l.to_string()).collect()
}

fn batteries<'a>(q: &'a Quota, id: &str) -> &'a [Battery] {
    let entry = q.entries.iter().find(|e| e.id == id).unwrap();
    let Body::Windows(batteries) = &entry.body else { panic!("{id} has no windows") };
    batteries
}

/// The batteries of a provider as plain rows with a 10-cell bar and every word, at a generous width.
fn rows_of(q: &Quota, id: &str) -> Vec<String> {
    let b = batteries(q, id);
    let lw = b.iter().map(|b| b.label.chars().count()).max().unwrap();
    let columns = Columns { label: lw, bar: 10, text: 0, words: true, reset: Reset::Words };
    b.iter().map(|b| b.row(columns, 200).plain()).collect()
}

const WAITING: &str = "Esperando la línea de estado";

/// Expected clock from the OS's calendar fields, independent of the panel's wording and width logic.
fn clock_at(at: u64, now: u64) -> (bool, String) {
    let (date, h, m) = local_clock(at).unwrap();
    let same_day = date == local_clock(now).unwrap().0;
    let (_, month, day) = date;
    let date_prefix = if same_day { String::new() } else { format!("{day:02}/{month:02} ") };
    (same_day, format!("{date_prefix}{h:02}:{m:02}"))
}

fn short_reset(delta: u64) -> String {
    format!("↻ {}", clock_at(NOW + delta, NOW).1)
}

fn word_reset(delta: u64) -> String {
    let (same_day, clock) = clock_at(NOW + delta, NOW);
    let prefix = if same_day { "reinicia a las" } else { "reinicia el" };
    format!("{prefix} {clock}")
}

// ---------- providers and S13 ----------

#[test]
fn one_entry_per_quota_provider_in_the_hud_order() {
    let q = model(&[], None);
    let ids: Vec<_> = q.entries.iter().map(|e| (e.id, e.name)).collect();
    assert_eq!(ids, [("claude", "Claude"), ("codex", "Codex"), ("agy", "Antigravity")]);
}

#[test]
fn agents_outside_the_quota_agents_are_never_shown() {
    let usage = [plan(Agent::Deepseek, vec![window("x", Some(300), 50.0, None)]), plan(Agent::Opencode, vec![window("x", Some(300), 60.0, None)])];
    assert_eq!(model(&usage, None), model(&[], None));
}

#[test]
fn no_usage_reads_sin_lectura_for_every_provider_and_claude_gives_its_reason() {
    let rows = text(&model(&[], None), 60, 20);
    // Claude says why, in its own block; the providers with nothing to add share one quiet line (tui-constelacion S4),
    // their names at the left and «sin lectura» at the right edge.
    let quiet_row = format!("Codex · Antigravity{}sin lectura", " ".repeat(60 - 19 - 11));
    assert_eq!(rows, ["✻ Claude", " sin lectura", " (Esperando la línea de estado)", "", quiet_row.as_str()]);
    let lines = model(&[], None).lines(60, 20);
    let quiet = lines.last().unwrap();
    assert_eq!(quiet.width(), 60);
    assert!(quiet.spans.iter().all(|s| matches!(s.style.fg, None | Some(theme::NEUTRAL) | Some(theme::MUTED))), "no brand colour, no accent: {quiet:?}");
    // Too narrow for the gap: the reading follows the names and the row is cut, never wrapped.
    assert_eq!(text(&model(&[], None), 24, 20).last().unwrap(), "Codex · Antigravity sin…");
    // The default status is the initial one: waiting for the status line.
    let waiting = ClaudeUsageStatus::default();
    assert_eq!(model(&[], Some(&waiting)), model(&[], None));
}

#[test]
fn a_provider_with_an_empty_window_list_is_absent() {
    let usage = [plan(Agent::Codex, vec![])];
    assert_eq!(model(&usage, None), model(&[], None));
}

#[test]
fn claude_status_copy_is_fixed_for_each_state() {
    // The fixed words per state (`claude_copy`).
    let cases = [
        (status(ClaudeUsageState::WaitingForStatusline, None), "Esperando la línea de estado"),
        (status(ClaudeUsageState::ConnectedWithoutLimits, None), "No se informaron límites de cuota"),
        (status(ClaudeUsageState::Available, None), "Esperando a Claude…"),
    ];
    for (st, copy) in cases {
        let q = model(&[], Some(&st));
        assert_eq!(q.entries[0].body, Body::Missing { reason: Some(copy.to_string()) });
        assert_eq!(q.entries[1].body, Body::Missing { reason: None });
    }
}

#[test]
fn claude_oauth_hints_match_claudeoauthhint_and_only_apply_while_waiting() {
    // The OAuth hints (`oauth_hint`).
    let hints = [
        (OauthState::TokenExpired, None, "Token caducado: abre Claude Code para renovarlo"),
        (OauthState::NoCredentials, None, "Sin acceso OAuth: no hay credenciales de Claude Code"),
        (OauthState::NoOauthToken, None, "Sin acceso OAuth: la cuenta no usa token OAuth"),
        (OauthState::CredentialsInvalid, None, "Sin acceso OAuth: credenciales de Claude Code ilegibles"),
        (OauthState::Unauthorized, None, "Sin acceso OAuth: Anthropic rechazó el token; abre Claude Code"),
        (OauthState::RateLimited, Some(7), "Límite de consultas, reintento en 7 min"),
        (OauthState::RateLimited, Some(0), "Límite de consultas, se reintentará"),
        (OauthState::RateLimited, None, "Límite de consultas, se reintentará"),
        (OauthState::Network, None, "Sin conexión con el endpoint de uso; se reintenta"),
        (OauthState::ParseError, None, "Respuesta de uso ilegible; se reintenta"),
    ];
    let reason = |q: &Quota| match &q.entries[0].body {
        Body::Missing { reason } => reason.clone().unwrap(),
        other => panic!("{other:?}"),
    };
    for (state, retry, hint) in hints {
        let waiting = status(ClaudeUsageState::WaitingForStatusline, Some((state, retry)));
        assert_eq!(reason(&model(&[], Some(&waiting))), hint, "{state:?}");
        let connected = status(ClaudeUsageState::ConnectedWithoutLimits, Some((state, retry)));
        assert_eq!(reason(&model(&[], Some(&connected))), "No se informaron límites de cuota", "{state:?}");
    }
    let ok = status(ClaudeUsageState::WaitingForStatusline, Some((OauthState::Ok, None)));
    assert_eq!(reason(&model(&[], Some(&ok))), WAITING);
}

#[test]
fn claude_with_windows_shows_no_status_copy() {
    let usage = [plan(Agent::Claude, vec![window("5 hours", Some(300), 3.0, None)])];
    for (i, state) in [ClaudeUsageState::WaitingForStatusline, ClaudeUsageState::ConnectedWithoutLimits, ClaudeUsageState::Available].into_iter().enumerate() {
        let q = model(&usage, Some(&status(state, Some((OauthState::TokenExpired, None)))));
        assert!(matches!(q.entries[0].body, Body::Windows(_)), "{i}");
    }
}

// ---------- the battery ----------

#[test]
fn provider_resets_are_clocks_in_full_and_compact_layouts() {
    let now = 1_736_942_400_000; // A fixed start, not the wall clock of the test runner.
    let mut short = window("5 hours", Some(300), 42.0, None);
    short.resets_at = Some(now + 1);
    let mut weekly = window("Weekly", Some(10_080), 12.0, None);
    weekly.resets_at = Some(now + 3 * 24 * 60 * MIN);
    let usage = [plan(Agent::Claude, vec![short, weekly]), plan(Agent::Codex, vec![window("5 hours", Some(300), 80.0, None)])];
    let q = quota_model(&usage, None, now);
    let is_clock = |time: &str| time.len() == 5 && time.as_bytes()[2] == b':' && digit_runs(time).iter().map(String::len).eq([2, 2]);
    let full = text(&q, 70, 20);
    let short = full[1].split_once("reinicia a las ").expect("clock next to the short window").1;
    let weekly = full[2].split_once("reinicia el ").expect("date next to the weekly window").1;
    assert!(is_clock(short), "{short}");
    assert_eq!(short, clock_at(now + 1, now).1);
    assert_eq!(weekly, clock_at(now + 3 * 24 * 60 * MIN, now).1);
    let (date, clock) = weekly.split_once(' ').unwrap();
    assert!(date.len() == 5 && date.as_bytes()[2] == b'/' && is_clock(clock), "{weekly}");
    let compact = text(&q, 70, 3);
    assert!(compact[0].contains(&format!("58% ↻ {short}")) && compact[0].ends_with(&format!("88% ↻ {weekly}")), "{compact:?}");
    assert_eq!(compact[1], "⬡ Codex 5h ██         20%");
    let narrow = text(&q, 38, 3);
    assert!(narrow[0].contains("58%") && narrow[0].contains("88%") && !narrow[0].contains('↻'), "{narrow:?}");
    let rail = q.rail_lines(22);
    assert!(rail[1].to_string().ends_with(&format!("58% ↻ {short}")));
    assert!(rail[2].to_string().ends_with(&format!("88% ↻ {weekly}")));
    assert!(rail[1..=2].iter().all(|line| line.width() == 22));
    assert!(q.rail_line(70).to_string().contains(&format!("58% ↻ {short} · 88% ↻ {weekly}")));
}


#[test]
fn claude_windows_are_batteries_with_remaining_percent_and_the_reset_clock() {
    let usage = [plan(
        Agent::Claude,
        vec![
            window("5 hours", Some(300), 42.4, Some(125 * MIN)),
            window("Weekly", Some(10_080), 12.5, Some((3 * 24 * 60 + 4 * 60) * MIN)),
        ],
    )];
    // The bar fills with what is LEFT, the same share the text names (tui-constelacion S4), never with what is used
    // beside «N% restante».
    assert_eq!(
        rows_of(&model(&usage, None), "claude"),
        [format!("5h  ▕█████▊░░░░▏ 58% restante · {}", word_reset(125 * MIN)), format!("Sem ▕████████▊░▏ 87% restante · {}", word_reset((3 * 24 * 60 + 4 * 60) * MIN))]
    );
}

#[test]
fn the_panel_draws_the_icon_name_and_one_row_per_window() {
    let usage = [plan(Agent::Claude, vec![window("5 hours", Some(300), 50.0, None)]), plan(Agent::Codex, vec![window("5 hours", Some(300), 10.0, None)])];
    let rows = text(&model(&usage, None), 60, 20);
    assert_eq!(rows[0], "✻ Claude");
    // A 16-cell bar over its track (the track is background only), then the text.
    assert_eq!(rows[1], format!(" 5h ████████{} 50% restante", " ".repeat(8)));
    assert_eq!(rows[2], "");
    assert_eq!(rows[3], "⬡ Codex");
    assert_eq!(rows[4], " 5h ██████████████▍  90% restante");
}

#[test]
fn the_plan_name_follows_the_provider_name() {
    let mut u = plan(Agent::Claude, vec![window("5 hours", Some(300), 50.0, None)]);
    u.plan = Some("Max".into());
    let lines = model(&[u], None).lines(40, 20);
    assert_eq!(lines[0].to_string(), "✻ Claude  Max ");
    // The plan is a neutral pill beside the name.
    let pill = lines[0].spans.last().unwrap();
    assert_eq!((pill.content.as_ref(), pill.style.bg), (" Max ", Some(theme::PILL_BG)));
}

#[test]
fn percent_is_clamped_and_the_fill_moves_in_eighths_of_a_cell() {
    // The percent is clamped to 0..100 and rounded like Math.round (halves up); the bar shows that rounded percent
    // in eighths of a cell (S26), so a 10-cell bar has 80 steps and anything left at all lights at least one eighth.
    let one = |used: f64| {
        let usage = [plan(Agent::Codex, vec![window("5 hours", Some(300), used, None)])];
        rows_of(&model(&usage, None), "codex").remove(0)
    };
    assert_eq!(one(130.0), "5h ▕░░░░░░░░░░▏ 0% restante");
    assert_eq!(one(-5.0), "5h ▕██████████▏ 100% restante");
    assert_eq!(one(100.0), "5h ▕░░░░░░░░░░▏ 0% restante");
    assert_eq!(one(0.0), "5h ▕██████████▏ 100% restante");
    assert_eq!(one(1.0), "5h ▕█████████▉▏ 99% restante");
    assert_eq!(one(4.0), "5h ▕█████████▋▏ 96% restante");
    assert_eq!(one(5.0), "5h ▕█████████▌▏ 95% restante");
    assert_eq!(one(50.0), "5h ▕█████░░░░░▏ 50% restante");
    assert_eq!(one(94.0), "5h ▕▋░░░░░░░░░▏ 6% restante");
    assert_eq!(one(95.0), "5h ▕▌░░░░░░░░░▏ 5% restante");
    assert_eq!(one(99.0), "5h ▕▏░░░░░░░░░▏ 1% restante");
    assert_eq!(one(12.5), "5h ▕████████▊░▏ 87% restante");
}

#[test]
fn the_level_follows_what_is_left_above_30_down_to_10_and_below() {
    // S26: emerald above 30 % left, amber from 30 % down to 10 %, ruby below 10 %. These are 70/90 % used
    // except at exactly 10 % left, which is still amber here.
    let level = |used: f64| {
        let usage = [plan(Agent::Codex, vec![window("5 hours", Some(300), used, None)])];
        batteries(&model(&usage, None), "codex")[0].level()
    };
    assert_eq!(level(0.0), Level::Ok);
    assert_eq!(level(69.9), Level::Ok);
    assert_eq!(level(70.0), Level::Mid);
    assert_eq!(level(89.9), Level::Mid);
    assert_eq!(level(90.0), Level::Mid);
    assert_eq!(level(90.1), Level::High);
    assert_eq!(level(250.0), Level::High);
    // A healthy window is quiet (tui-constelacion S4): only a low one takes a state colour.
    assert_eq!([Level::Ok.color(), Level::Mid.color(), Level::High.color()], [theme::CALM, theme::AMBER, theme::RUBY]);
}

/// The colours of the lit cells of the bar on `row`, start to tip.
fn fill_colours(q: &Quota, row: usize) -> Vec<Color> {
    let lines = q.lines(60, 20);
    lines[row].spans.iter().filter(|s| s.style.bg == Some(theme::TRACK) && !s.content.trim().is_empty()).map(|s| s.style.fg.unwrap()).collect()
}

#[test]
fn the_fill_is_quiet_then_amber_then_ruby_and_deepens_towards_its_start() {
    let at = |used: f64| model(&[plan(Agent::Claude, vec![window("5 hours", Some(300), used, None)])], None);
    for (used, colour) in [(20.0, theme::CALM), (75.0, theme::AMBER), (91.0, theme::RUBY)] {
        let cells = fill_colours(&at(used), 1);
        assert_eq!(cells.last(), Some(&colour), "the tip of the fill at {used} % used");
        assert!(cells.len() > 1 && cells[0] != colour, "the start is a deeper tone at {used} % used: {cells:?}");
    }
    // A low percent wears the same hue as its bar, bold; a healthy one is plain bold text.
    let percent = |used: f64, text: &str| at(used).lines(60, 20)[1].spans.iter().find(|s| s.content.as_ref() == text).unwrap().style;
    assert_eq!(percent(91.0, "9%"), Style::new().fg(theme::RUBY).add_modifier(Modifier::BOLD));
    assert_eq!(percent(75.0, "25%"), Style::new().fg(theme::AMBER).add_modifier(Modifier::BOLD));
    assert_eq!(percent(20.0, "80%"), Style::new().fg(theme::TEXT).add_modifier(Modifier::BOLD));
    // The title wears the brand colour of its provider.
    assert_eq!(at(20.0).lines(60, 20)[0].spans[0].style.fg, Some(theme::identity("claude").color));
}

#[test]
fn an_expired_window_reads_reiniciado_with_a_full_bar_and_no_reset() {
    // Expired = resetsAt <= now → 0 % used and «reiniciado»: everything is left.
    for resets in [NOW, NOW - 1, 0] {
        let mut w = window("5 hours", Some(300), 88.0, None);
        w.resets_at = Some(resets);
        let row = rows_of(&model(&[plan(Agent::Claude, vec![w])], None), "claude").remove(0);
        assert_eq!(row, "5h ▕██████████▏ reiniciado", "{resets}");
    }
}

#[test]
fn missing_or_invalid_reset_times_show_no_reset_text() {
    for at in [None, Some(u64::MAX)] {
        let mut w = window("5 hours", Some(300), 7.0, None);
        w.resets_at = at;
        let q = model(&[plan(Agent::Claude, vec![w])], None);
        assert_eq!(rows_of(&q, "claude")[0], "5h ▕█████████▎▏ 93% restante");
        assert!(!text(&q, 70, 1)[0].contains('↻'));
        assert!(!q.rail_line(70).to_string().contains('↻'));
    }
}

#[test]
fn a_window_without_a_finite_percent_reads_sin_lectura_and_has_no_bar() {
    let usage = [plan(Agent::Claude, vec![window("5 hours", Some(300), f64::NAN, Some(MIN))])];
    assert_eq!(rows_of(&model(&usage, None), "claude")[0], "5h sin lectura");
}

#[test]
fn inbox_countdown_keeps_the_fmt_in_steps() {
    // Minutes under an hour, `Hh MMm` under 48 h, otherwise `Dd Hh`.
    for (ms, expected) in [
        (30 * MIN, "30m"),
        (59 * MIN + 29_000, "59m"),
        (60 * MIN, "1h 00m"),
        (47 * 60 * MIN + 59 * MIN, "47h 59m"),
        (48 * 60 * MIN, "2d 0h"),
        (50 * 60 * MIN, "2d 2h"),
    ] {
        assert_eq!(fmt_in(ms), expected);
    }
}

#[test]
fn window_labels_are_short_and_the_week_reads_sem() {
    // `window_label`: the time after the cleaned group, «Sem» for the week.
    let cases = [
        (Some(10_080), "x", "Sem"),
        (Some(300), "5 hours", "5h"),
        (Some(1440), "x", "1d"),
        (Some(4320), "x", "3d"),
        (Some(45), "x", "45m"),
        (None, "Limit", "Limit"),
        (Some(0), "Mystery", "Mystery"),
        (Some(10_081), "x", "10081m"),
        (Some(300), "Gemini 3 Pro models · 5h", "Pro 5h"),
        (Some(10_000), "Claude and Gemini models · x", "Claude+Gemini 10000m"),
    ];
    for (mins, label, expected) in cases {
        let usage = [plan(Agent::Agy, vec![window(label, mins, 10.0, None)])];
        assert_eq!(batteries(&model(&usage, None), "agy")[0].label, expected, "{label}");
    }
}

#[test]
fn the_model_changes_only_when_what_it_shows_changes() {
    let a = [plan(Agent::Claude, vec![window("5 hours", Some(300), 42.0, Some(125 * MIN)), window("Weekly", Some(10_080), 12.0, None)])];
    let same_text = [plan(Agent::Claude, vec![window("5 hours", Some(300), 42.2, Some(125 * MIN + 1)), window("Weekly", Some(10_080), 12.0, None)])];
    let other = [plan(Agent::Claude, vec![window("5 hours", Some(300), 43.0, Some(125 * MIN)), window("Weekly", Some(10_080), 12.0, None)])];
    assert_eq!(model(&a, None), model(&same_text, None));
    assert_ne!(model(&a, None), model(&other, None));
    assert_eq!(model(&a, None), quota_model(&a, None, NOW + 1));
    assert_ne!(model(&a, None), quota_model(&a, None, NOW + 125 * MIN));
}

// ---------- narrow panels ----------

#[test]
fn a_battery_keeps_a_good_bar_by_shortening_its_words_and_never_wraps() {
    let usage = [plan(Agent::Claude, vec![window("5 hours", Some(300), 42.4, Some(1))])];
    let q = model(&usage, None);
    let b = &batteries(&q, "claude")[0];
    let at = |w: usize| b.row(q.columns(w), w).plain();
    let (words, short) = (word_reset(1), short_reset(1));
    // Every word and a bar of up to 16 cells, down to 8.
    assert_eq!(at(54), format!("5h ▕█████████▎░░░░░░▏ 58% restante · {words}"));
    assert_eq!(at(46), format!("5h ▕████▋░░░▏ 58% restante · {words}"));
    // Then the reset time shortens and the bar grows back.
    assert_eq!(at(45), format!("5h ▕█████████▎░░░░░░▏ 58% restante · {short}"));
    assert_eq!(at(33), format!("5h ▕████▋░░░▏ 58% restante · {short}"));
    // Then «restante» goes, then the reset time.
    assert_eq!(at(32), format!("5h ▕█████████▎░░░░░░▏ 58% · {short}"));
    assert_eq!(at(24), format!("5h ▕████▋░░░▏ 58% · {short}"));
    assert_eq!(at(23), "5h ▕█████████▎░░░░░░▏ 58%");
    assert_eq!(at(15), "5h ▕████▋░░░▏ 58%");
    // Under 8 cells the bar shrinks down to 4.
    assert_eq!(at(14), "5h ▕████░░░▏ 58%");
    assert_eq!(at(11), "5h ▕██▍░▏ 58%");
    // Without room for a bar only the label and the percent stay; then the percent is cut.
    assert_eq!(at(10), "5h 58%");
    assert_eq!(at(6), "5h 58%");
    assert_eq!(at(5), "5h 5…");
}

/// The column where the text `needle` ends in `line`.
fn end_of(line: &Line, needle: &str) -> usize {
    let text = line.to_string();
    let at = text.find(needle).unwrap_or_else(|| panic!("{needle:?} not in {text:?}"));
    Line::from(&text[..at]).width() + Line::from(needle).width()
}

#[test]
fn every_battery_shares_its_columns_and_the_reset_time_ends_at_the_right_edge() {
    // S26: «Tabular numbers y etiquetas con alineaciones perfectas», «tiempo restante … alineada en columna derecha».
    let usage = [
        plan(Agent::Claude, vec![window("5 hours", Some(300), 42.4, Some(125 * MIN)), window("Weekly", Some(10_080), 95.0, Some(5_000 * MIN))]),
        plan(Agent::Codex, vec![window("5 hours", Some(300), 0.0, Some(42 * MIN))]),
    ];
    let lines = model(&usage, None).lines(60, 20);
    let rows: Vec<&Line> = lines.iter().filter(|l| l.to_string().contains('%')).collect();
    assert_eq!(rows.len(), 3);
    // The bars start in one column and have one width.
    let bars: Vec<(usize, usize)> = rows
        .iter()
        .map(|l| {
            let before: usize = l.spans.iter().take_while(|s| s.style.bg != Some(theme::TRACK)).map(Span::width).sum();
            (before, l.spans.iter().filter(|s| s.style.bg == Some(theme::TRACK)).map(Span::width).sum())
        })
        .collect();
    assert!(bars.iter().all(|b| *b == bars[0]) && bars[0].1 >= 8, "{bars:?}");
    // The percents end in one column: 58%, 5% and 100% are right-aligned.
    let ends: Vec<usize> = [("58%", 0), (" 5%", 1), ("100%", 2)].iter().map(|(n, i)| end_of(rows[*i], n)).collect();
    assert!(ends.iter().all(|e| *e == ends[0]), "{ends:?}");
    // Every reset time ends at the right edge of the panel.
    for (row, reset) in rows.iter().zip([125 * MIN, 5_000 * MIN, 42 * MIN].map(word_reset)) {
        assert_eq!(end_of(row, &reset), 60, "{row}");
        assert_eq!(row.width(), 60);
    }
}

#[test]
fn no_row_is_ever_wider_than_the_panel_for_any_width() {
    let usage = [
        plan(Agent::Claude, vec![window("5 hours", Some(300), 42.4, Some(125 * MIN)), window("Weekly", Some(10_080), 99.0, Some(5_000 * MIN))]),
        plan(Agent::Agy, vec![window("Claude and Gemini models · x", Some(10_000), 12.0, Some(1_000 * MIN)), window("x", None, f64::NAN, None)]),
    ];
    let q = model(&usage, Some(&status(ClaudeUsageState::WaitingForStatusline, Some((OauthState::Unauthorized, None)))));
    for width in 1..120 {
        for height in [1, 3, 6, 12, 30] {
            let lines = q.lines(width, height);
            assert!(lines.len() <= height.max(3), "{width}x{height}: {} rows", lines.len());
            for line in &lines {
                assert!(line.width() <= width, "{width}x{height}: {line}");
            }
        }
    }
}

// ---------- compact (short bands) ----------

#[test]
fn a_forty_cell_classic_row_keeps_one_whole_reset_and_both_percentages() {
    let usage = [plan(Agent::Claude, vec![window("5 hours", Some(300), 42.0, Some(1)), window("Weekly", Some(10_080), 12.0, Some(4_320 * MIN))])];
    let q = model(&usage, None);
    assert_eq!(text(&q, 40, 3)[0], format!("✻ Claude 5h █▊  58% {}  Sem ██▋ 88%", short_reset(1)));
}

#[test]
fn a_seventy_one_cell_rail_summary_keeps_three_of_four_whole_resets() {
    let windows = |a, b| vec![window("5 hours", Some(300), 42.0, Some(a * MIN)), window("Weekly", Some(10_080), 12.0, Some(b * MIN))];
    let usage = [plan(Agent::Claude, windows(2_880_u64, 4_320)), plan(Agent::Codex, windows(5_760_u64, 7_200))];
    let line = model(&usage, None).rail_line(71);
    assert_eq!(line.to_string(), format!("✻ 58% {} · 88% {}    ⬡ 58% {} · 88%", short_reset(2_880 * MIN), short_reset(4_320 * MIN), short_reset(5_760 * MIN)));
    assert!(line.width() <= 71);
}

#[test]
fn a_short_band_gets_one_row_per_provider_with_every_window() {
    let usage = [
        plan(Agent::Claude, vec![window("5 hours", Some(300), 42.0, Some(125 * MIN)), window("Weekly", Some(10_080), 12.0, None)]),
        plan(Agent::Codex, vec![window("5 hours", Some(300), 80.0, None)]),
    ];
    let rows = text(&model(&usage, None), 70, 3);
    assert_eq!(
        rows,
        [
            format!("✻ Claude 5h █████▊     58% {}  Sem ████████▊  88%", short_reset(125 * MIN)),
            "⬡ Codex 5h ██         20%".to_string(),
            format!("Antigravity{}sin lectura", " ".repeat(70 - 11 - 11)),
        ]
    );
}

#[test]
fn a_compact_row_shrinks_its_bars_then_drops_whole_windows_with_an_ellipsis() {
    let usage = [plan(Agent::Claude, vec![window("5 hours", Some(300), 42.0, None), window("Weekly", Some(10_080), 12.0, None)])];
    let q = model(&usage, None);
    let row = |w: usize| text(&q, w, 3)[0].clone();
    assert_eq!(row(46), "✻ Claude 5h █████▊     58%  Sem ████████▊  88%");
    assert_eq!(row(37), "✻ Claude 5h ██▉   58%  Sem ████▍ 88%");
    assert_eq!(row(32), "✻ Claude 5h █▊  58%  Sem ██▋ 88%");
    assert_eq!(row(31), "✻ Claude 5h █████▊     58% …");
}

// ---------- properties (S13) ----------

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 { self.next() % n }
}

fn random_usage(rng: &mut Rng) -> (Vec<PlanUsage>, ClaudeUsageStatus) {
    let agents = [Agent::Claude, Agent::Codex, Agent::Agy, Agent::Opencode, Agent::Deepseek];
    let mut usage = Vec::new();
    for agent in agents {
        if rng.below(3) == 0 { continue }
        let mut windows = Vec::new();
        for _ in 0..rng.below(4) {
            let mins = [None, Some(0), Some(45), Some(300), Some(1440), Some(10_080), Some(4321)][rng.below(7) as usize];
            let used = (rng.below(2000) as f64) / 10.0 - 20.0;
            let resets = match rng.below(3) {
                0 => None,
                1 => Some(NOW.saturating_sub(rng.below(5_000_000))),
                _ => Some(NOW + rng.below(900_000_000)),
            };
            windows.push(UsageWindow { label: format!("w{}", rng.below(99)), used_percent: used, window_mins: mins, resets_at: resets });
        }
        usage.push(plan(agent, windows));
    }
    let state = [ClaudeUsageState::WaitingForStatusline, ClaudeUsageState::ConnectedWithoutLimits, ClaudeUsageState::Available].into_iter().nth(rng.below(3) as usize).unwrap();
    (usage, ClaudeUsageStatus { state, last_received_ms: None, oauth: None })
}

fn digit_runs(text: &str) -> Vec<String> {
    let mut runs = Vec::new();
    let mut cur = String::new();
    for c in text.chars() {
        if c.is_ascii_digit() {
            cur.push(c);
        } else if !cur.is_empty() {
            runs.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() { runs.push(cur) }
    runs
}

fn allowed_runs(usage: &[PlanUsage]) -> Vec<String> {
    let mut ok: Vec<String> = Vec::new();
    for u in usage {
        for w in &u.windows {
            let used = w.used_percent.clamp(0.0, 100.0);
            ok.push((100 - ((used + 0.5).floor() as i64)).to_string());
            if let Some(m) = w.window_mins.filter(|m| *m != 0) {
                ok.extend([m, m / 60, m / 1440].iter().map(u64::to_string));
            }
            if let Some(r) = w.resets_at.filter(|r| *r > NOW) {
                ok.extend(digit_runs(&clock_at(r, NOW).1));
            }
            ok.extend(digit_runs(&w.label));
        }
    }
    ok
}

#[test]
fn a_provider_without_windows_never_gets_a_bar_and_every_number_comes_from_the_inputs() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for _ in 0..1500 {
        let (usage, claude) = random_usage(&mut rng);
        let allowed = allowed_runs(&usage);
        let q = model(&usage, Some(&claude));
        for (width, height) in [(60, 30), (34, 30), (70, 3)] {
            for row in text(&q, width, height) {
                for run in digit_runs(&row) {
                    assert!(allowed.contains(&run), "{run:?} in {row:?} is not derived from {usage:?}");
                }
            }
        }
        for entry in &q.entries {
            if let Body::Missing { .. } = entry.body {
                let lines = Quota { entries: vec![entry.clone()], machines: None }.lines(60, 10);
                let rows = lines.iter().map(Line::to_string).collect::<Vec<_>>().join("\n");
                let bar = lines.iter().flat_map(|l| &l.spans).any(|s| s.style.bg == Some(theme::TRACK));
                assert!(rows.contains("sin lectura") && !bar && !rows.contains('█'), "{rows}");
            }
        }
    }
}

#[test]
fn without_a_balance_reading_nothing_is_shown_for_deepseek_or_any_money() {
    // The plan usage never becomes money: DeepSeek and an amount appear only through `with_balance` (T20f).
    let mut rng = Rng(42);
    for _ in 0..300 {
        let (usage, claude) = random_usage(&mut rng);
        let all = text(&model(&usage, Some(&claude)), 80, 30).join("\n");
        assert!(!all.contains("DeepSeek") && !all.contains("Saldo") && !all.contains('$'), "{all}");
    }
}

// ---------- T20f (S27): what is left in DeepSeek ----------

use crate::deepseek_balance::Report;

fn left(total: f64, currency: &str) -> Report {
    Report::Ok { available: true, currency: currency.into(), total, granted: 1.0, topped_up: 2.0, updated_ms: NOW }
}

fn failed(reason: &str) -> Report {
    Report::Error { reason: reason.into() }
}

/// The DeepSeek entry of a panel that has `report`, as its plain summary (`None`: DeepSeek is not listed).
fn deepseek(report: Option<&Report>) -> Option<String> {
    let q = model(&[], None).with_balance(report);
    let at = q.entries.iter().position(|e| e.id == "deepseek")?;
    assert_eq!(at, q.entries.len() - 1, "DeepSeek comes after the quota providers");
    Some(q.segments()[at].clone())
}

#[test]
fn deepseek_shows_what_is_left_in_fixed_words() {
    // `money`: dollars with two decimals, four under a cent, zero as $0.00; any other currency after its amount.
    assert_eq!(deepseek(Some(&left(12.345, "USD"))).as_deref(), Some("DeepSeek Saldo $12.35"));
    assert_eq!(deepseek(Some(&left(0.0042, "USD"))).as_deref(), Some("DeepSeek Saldo $0.0042"));
    assert_eq!(deepseek(Some(&left(0.0, "USD"))).as_deref(), Some("DeepSeek Saldo $0.00"));
    assert_eq!(deepseek(Some(&left(85.2, "CNY"))).as_deref(), Some("DeepSeek Saldo 85.20 CNY"));
    // `balanceText`: an account with nothing available says so.
    let empty = Report::Ok { available: false, currency: "USD".into(), total: 0.0, granted: 0.0, topped_up: 0.0, updated_ms: NOW };
    assert_eq!(deepseek(Some(&empty)).as_deref(), Some("DeepSeek Saldo sin saldo"));
}

#[test]
fn a_failed_reading_gives_one_of_the_fixed_reasons_and_never_the_raw_word() {
    // `why`.
    for (reason, words) in [
        ("unauthorized", "clave rechazada"),
        ("network", "sin conexión"),
        ("rate_limited", "demasiadas consultas"),
        ("store", "credenciales no disponibles"),
        ("unexpected", "respuesta inesperada"),
        (concat!("sk-", "whatever-a-server-sent"), "respuesta inesperada"),
        ("", "respuesta inesperada"),
    ] {
        assert_eq!(deepseek(Some(&failed(reason))), Some(format!("DeepSeek Saldo {words}")), "{reason:?}");
    }
}

#[test]
fn an_answer_that_is_not_an_amount_and_a_currency_code_is_never_printed() {
    // A valid balance: a finite total and a currency of capital letters. Anything else is unexpected.
    for report in [left(f64::NAN, "USD"), left(f64::INFINITY, "USD"), left(1.0, ""), left(1.0, "usd"), left(1.0, "US D"), left(1.0, "\u{1b}[31mUSD"), left(1.0, "TOOLONGCODE")] {
        assert_eq!(deepseek(Some(&report)).as_deref(), Some("DeepSeek Saldo respuesta inesperada"), "{report:?}");
    }
}

#[test]
fn without_a_key_or_before_the_first_reading_deepseek_is_not_listed() {
    // S13: nothing to say is not «$0.00». The card exists only with a balance to show.
    assert_eq!(deepseek(None), None);
    assert_eq!(deepseek(Some(&Report::NoKey)), None);
    assert_eq!(model(&[], None).with_balance(None), model(&[], None), "the panel is exactly the one without DeepSeek");
}

#[test]
fn a_new_reading_replaces_the_one_before_it() {
    let q = model(&[], None).with_balance(Some(&left(5.0, "USD"))).with_balance(Some(&left(4.5, "USD")));
    assert_eq!(q.entries.iter().filter(|e| e.id == "deepseek").count(), 1);
    assert_eq!(q.segments().last().map(String::as_str), Some("DeepSeek Saldo $4.50"));
    // The key was removed: the entry goes with it.
    assert_eq!(q.with_balance(Some(&Report::NoKey)), model(&[], None));
}

#[test]
fn the_balance_is_a_row_under_its_provider_with_a_number_and_never_a_bar() {
    let usage = [plan(Agent::Claude, vec![window("5 hours", Some(300), 50.0, None), window("Weekly", Some(10_080), 10.0, None)])];
    let lines = model(&usage, None).with_balance(Some(&left(12.34, "USD"))).lines(60, 30);
    let rows: Vec<String> = lines.iter().map(Line::to_string).collect();
    let head = rows.iter().position(|r| r == "◈ DeepSeek").unwrap_or_else(|| panic!("{rows:#?}"));
    // «Saldo» sits in the label column of the batteries («5h», «Sem»), one cell in.
    assert_eq!(rows[head + 1], " Saldo $12.34");
    assert_eq!(rows[head + 2..], ["".to_string(), format!("Codex · Antigravity{}sin lectura", " ".repeat(60 - 19 - 11))], "the last provider with something to say; the shared row closes the panel");
    let row = &lines[head + 1];
    assert!(row.spans.iter().all(|s| s.style.bg != Some(theme::TRACK)), "no bar: money is not a share of a window");
    let amount = row.spans.iter().find(|s| s.content == "$12.34").unwrap().style;
    assert_eq!(amount, Style::new().fg(theme::TEXT).add_modifier(Modifier::BOLD), "money left is plain bold text, not a state");
    assert_eq!(lines[head].spans[0].style.fg, Some(theme::identity("deepseek").color), "its name wears its brand");
    // Nothing left is ruby; a failed reading is amber.
    let hue = |report: &Report, words: &str| {
        let lines = model(&[], None).with_balance(Some(report)).lines(60, 30);
        lines.iter().flat_map(|l| &l.spans).find(|s| s.content == words).unwrap_or_else(|| panic!("{words}")).style.fg
    };
    let empty = Report::Ok { available: false, currency: "USD".into(), total: 0.0, granted: 0.0, topped_up: 0.0, updated_ms: NOW };
    assert_eq!(hue(&empty, "sin saldo"), Some(theme::RUBY));
    assert_eq!(hue(&failed("network"), "sin conexión"), Some(theme::AMBER));
}

#[test]
fn a_short_band_keeps_the_providers_with_a_reading_and_drops_sin_lectura_rows_first() {
    // Claude and DeepSeek have readings; Codex and Antigravity do not and share the last row. Three rows: all fit.
    let usage = [plan(Agent::Claude, vec![window("5 hours", Some(300), 42.0, None)])];
    let q = model(&usage, None).with_balance(Some(&left(3.5, "USD")));
    let quiet = format!("Codex · Antigravity{}sin lectura", " ".repeat(70 - 19 - 11));
    let rows = text(&q, 70, 3);
    assert_eq!(rows.len(), 3);
    assert!(rows[0].starts_with("✻ Claude 5h "), "{rows:#?}");
    assert_eq!(rows[1..], ["◈ DeepSeek Saldo $3.50".to_string(), quiet.clone()]);
    // Two rows: the «sin lectura» row gives way and DeepSeek stays.
    let rows = text(&q, 70, 2);
    assert_eq!(rows.len(), 2);
    assert!(rows[0].starts_with("✻ Claude") && rows[1] == "◈ DeepSeek Saldo $3.50", "{rows:#?}");
    // Without DeepSeek nothing gives way: Claude and the «sin lectura» row are the two rows whatever the height (the
    // panel shows the ones that fit). Three rows already fit the full layout: Claude's header, its window, the shared row.
    assert_eq!(text(&model(&usage, None), 70, 3).len(), 3);
    for height in [1, 2] {
        let rows = text(&model(&usage, None), 70, height);
        assert_eq!(rows.len(), 2, "height {height}");
        assert_eq!(rows[1], quiet);
    }
    let unread = text(&model(&[], None), 70, 1);
    assert!(unread.len() == 2 && unread[0].starts_with("✻ Claude sin lectura") && unread[1] == quiet, "{unread:#?}");
    for width in 1..80 {
        for height in [1, 2, 3, 5, 12] {
            for line in q.lines(width, height) {
                assert!(line.width() <= width, "{width}x{height}: {line}");
            }
        }
    }
}

// ---------- odd/tasks/chat-envelope-direct-apis-spend-prompt.md S3: what the direct API keys spent ----------

use crate::persistence::ApiSpend;

fn spent(provider: &str, today_micro_usd: u64, month_micro_usd: u64, month_unpriced: u64) -> ApiSpend {
    ApiSpend { provider: provider.into(), today_micro_usd, month_micro_usd, month_unpriced }
}

#[test]
fn a_direct_api_key_shows_what_it_spent_today_and_this_month_and_never_a_balance() {
    let q = model(&[], None).with_spend(&[spent("anthropic-api", 123_400, 3_400_000, 0), spent("openai-api", 0, 4_200, 0)]);
    assert_eq!(q.segments()[3..], ["Anthropic API Gasto hoy ≈$0.12 · mes ≈$3.40", "OpenAI API Gasto hoy ≈$0.00 · mes ≈$0.0042"],
        "after the quota providers, Anthropic first; dollars as the balance writes them");
    assert!(!q.segments().join(" ").contains("Saldo"), "money spent is never called money left");
    // Calls without a listed price are said, never counted as free.
    let unpriced = model(&[], None).with_spend(&[spent("anthropic-api", 100_000, 100_000, 2)]);
    assert_eq!(unpriced.segments()[3], "Anthropic API Gasto hoy ≈$0.10 · mes ≈$0.10 · 2 sin precio");
}

#[test]
fn a_key_that_was_never_charged_is_not_listed_and_a_new_reading_replaces_the_one_before() {
    assert_eq!(model(&[], None).with_spend(&[]), model(&[], None), "nothing spent: the panel is exactly the one without it");
    assert_eq!(model(&[], None).with_spend(&[spent("claude", 5, 5, 0), spent("deepseek", 5, 5, 0)]), model(&[], None), "only the two direct API engines have a spend row");
    let q = model(&[], None).with_spend(&[spent("openai-api", 10_000, 10_000, 0)]).with_spend(&[spent("openai-api", 30_000, 30_000, 0)]);
    assert_eq!(q.entries.iter().filter(|e| e.id == "openai-api").count(), 1);
    assert_eq!(q.segments().last().map(String::as_str), Some("OpenAI API Gasto hoy ≈$0.03 · mes ≈$0.03"));
    // DeepSeek's balance and the spend rows live side by side, whichever was read last.
    let both = q.with_balance(Some(&left(5.0, "USD"))).with_spend(&[spent("openai-api", 30_000, 30_000, 0)]);
    assert_eq!(both.segments()[3..], ["DeepSeek Saldo $5.00", "OpenAI API Gasto hoy ≈$0.03 · mes ≈$0.03"]);
}

#[test]
fn the_spend_is_a_row_under_its_provider_in_its_brand_and_one_row_when_the_panel_is_short() {
    let q = model(&[], None).with_spend(&[spent("anthropic-api", 123_400, 3_400_000, 0), spent("openai-api", 20_000, 50_000, 0)]);
    let lines = q.lines(60, 30);
    let rows: Vec<String> = lines.iter().map(Line::to_string).collect();
    let head = rows.iter().position(|r| r == "✻ Anthropic API").unwrap_or_else(|| panic!("{rows:#?}"));
    assert_eq!(rows[head + 1], " Gasto hoy ≈$0.12 · mes ≈$3.40");
    assert_eq!(lines[head].spans[0].style.fg, Some(theme::identity("claude").color), "Anthropic's key wears Claude's brand");
    assert!(rows.contains(&"⬡ OpenAI API".to_string()), "{rows:#?}");
    assert!(lines[head + 1].spans.iter().all(|s| s.style.bg != Some(theme::TRACK)), "no bar: money spent is not a share of a window");
    // One row per provider when that is what fits: Claude's window, then each key with its two sums.
    let usage = [plan(Agent::Claude, vec![window("5 hours", Some(300), 42.0, None)])];
    let q = model(&usage, None).with_spend(&[spent("anthropic-api", 123_400, 3_400_000, 0), spent("openai-api", 20_000, 50_000, 0)]);
    let rows = text(&q, 70, 4);
    assert!(rows[0].starts_with("✻ Claude 5h "), "{rows:#?}");
    assert_eq!(rows[1..3], ["✻ Anthropic API Gasto hoy ≈$0.12 · mes ≈$3.40".to_string(), "⬡ OpenAI API Gasto hoy ≈$0.02 · mes ≈$0.05".to_string()]);
    assert!(rows[3].starts_with("Codex · Antigravity") && rows[3].ends_with("sin lectura"), "{rows:#?}");
}

/// Claude and Codex with two windows each, DeepSeek's balance and both keys charged: what a user of everything sees.
fn everything() -> Quota {
    let windows = || vec![window("5 hours", Some(300), 42.0, Some(90 * MIN)), window("Weekly", Some(10_080), 10.0, Some(3 * 24 * 60 * MIN))];
    let usage = [plan(Agent::Claude, windows()), plan(Agent::Codex, windows())];
    model(&usage, None).with_balance(Some(&left(5.0, "USD"))).with_spend(&[spent("anthropic-api", 123_400, 3_400_000, 0), spent("openai-api", 20_000, 50_000, 0)])
}

/// What the designs show (`gauges`): of several windows the one that will stop the work, and the money after them.
#[test]
fn a_gauge_is_the_tightest_window_of_a_provider_and_money_and_missing_readings_go_last() {
    let gauges = everything().gauges();
    // The fixture's 90 minutes cross local midnight in some time zones. A compact gauge
    // shows only the day in that case, and the time otherwise, without the reset glyph.
    let (_, clock) = clock_at(NOW + 90 * MIN, NOW);
    let expected_reset = clock.split_whitespace().next();
    assert_eq!(gauges.iter().map(|gauge| gauge.name).take(2).collect::<Vec<_>>(), ["Claude", "Codex"]);
    for gauge in &gauges[..2] {
        let Said::Left { left, short, label, reset } = &gauge.said else { panic!("{gauge:?}") };
        assert_eq!((*left, *short, label.as_str()), (58, Short::Enough, "5h"));
        assert_eq!(reset.as_deref(), expected_reset);
    }
    assert!(gauges[2..gauges.len() - 1].iter().all(|gauge| matches!(&gauge.said, Said::Money(sum) if sum.contains('$'))), "{gauges:?}");
    assert_eq!(gauges.last().map(|gauge| (gauge.name, &gauge.said)), Some(("Antigravity", &Said::Nothing)));
}

#[test]
fn a_window_is_short_when_little_is_left_or_it_goes_much_faster_than_its_time() {
    let short = |used: f64, ahead_mins: u64| {
        let q = model(&[plan(Agent::Claude, vec![window("Weekly", Some(10_080), used, Some(ahead_mins * MIN))])], None);
        match q.gauges().into_iter().next().map(|gauge| gauge.said) { Some(Said::Left { short, .. }) => short, other => panic!("{other:?}") }
    };
    assert_eq!(short(50.0, 5_000), Short::Enough, "half left for half the week");
    assert_eq!(short(50.0, 9_360), Short::Low, "half left with almost the whole week ahead");
    assert_eq!(short(80.0, 60), Short::Low, "a fifth is little however soon it resets");
    assert_eq!(short(95.0, 60), Short::Critical);
}

#[test]
fn a_forty_cell_panel_keeps_the_windows_as_they_were_and_shows_both_sums_of_each_key_whole() {
    // The quota panel of a 100 to 130 column terminal: 40 cells by 10 rows.
    let rows = text(&everything(), 40, 10);
    assert!(rows.len() <= 10, "{rows:#?}");
    let all = rows.join("\n");
    // The money rows take one row each so the windows keep their own layout: a header, then one row per window.
    assert!(rows.contains(&"✻ Claude".to_string()) && rows.contains(&"⬡ Codex".to_string()), "{rows:#?}");
    assert_eq!(rows.iter().filter(|r| r.starts_with(" 5h ") || r.starts_with(" Sem ")).count(), 4, "{rows:#?}");
    for whole in ["hoy ≈$0.12 · mes ≈$3.40", "hoy ≈$0.02 · mes ≈$0.05", "$5.00"] {
        assert!(all.contains(whole), "{whole} in {rows:#?}");
    }
    assert!(!rows.iter().any(|r| r.contains("Gasto") && r.ends_with('…')), "no sum is cut: {rows:#?}");
    // Larger sums still fit: the label gives way, then the word «API», never an amount.
    let big = model(&[], None).with_spend(&[spent("anthropic-api", 12_340_000, 123_450_000, 0)]);
    let row = text(&big, 40, 1).into_iter().find(|r| r.contains("Anthropic")).unwrap();
    assert!(row.contains("hoy ≈$12.34 · mes ≈$123.45") && !row.ends_with('…'), "{row}");
}

#[test]
fn a_three_row_band_puts_every_money_reading_on_one_row_instead_of_dropping_them() {
    // The stacked layout of a terminal under 100 columns: three rows for the whole panel.
    let rows = text(&everything(), 78, 3);
    assert_eq!(rows.len(), 3, "{rows:#?}");
    assert!(rows[0].starts_with("✻ Claude 5h ") && rows[1].starts_with("⬡ Codex 5h "), "{rows:#?}");
    assert_eq!(rows[2], "◈ $5.00  ✻ hoy ≈$0.12 · mes ≈$3.40  ⬡ hoy ≈$0.02 · mes ≈$0.05", "DeepSeek's balance and both keys, each under its brand's mark");
    // Too narrow for the words: the amounts stay, today's before the month's.
    let narrow = text(&everything(), 52, 3);
    assert_eq!(narrow[2], "◈ $5.00  ✻ ≈$0.12 / ≈$3.40  ⬡ ≈$0.02 / ≈$0.05", "{narrow:#?}");
}

#[test]
fn a_spend_row_wears_its_providers_brand_without_changing_how_the_engine_itself_is_drawn() {
    // The engine picker draws `anthropic-api` and `openai-api` with `theme::identity`: they keep the look they had.
    for engine in ["anthropic-api", "openai-api"] {
        assert_eq!(theme::identity(engine).icon, theme::identity("an-unknown-agent").icon, "{engine}");
        assert_eq!(theme::identity(engine).color, theme::identity("an-unknown-agent").color, "{engine}");
    }
    let lines = model(&[], None).with_spend(&[spent("anthropic-api", 1, 1, 0), spent("openai-api", 1, 1, 0)]).lines(60, 30);
    let brand = |name: &str| lines.iter().find(|l| l.to_string() == name).unwrap_or_else(|| panic!("{name}")).spans[0].style.fg;
    assert_eq!(brand("✻ Anthropic API"), Some(theme::identity("claude").color));
    assert_eq!(brand("⬡ OpenAI API"), Some(theme::identity("codex").color));
}

fn line_text(line: &Line) -> String {
    line.spans.iter().map(|s| s.content.as_ref()).collect()
}

/// bandeja-riel-orbita S10: «cuotas como barras finas (ámbar < 25 %, rubí < 10 %)». Each window is a row of 22 cells:
/// its label, a hairline bar of what is left and the percent; a provider without a reading says so and draws no bar.
#[test]
fn the_rails_quotas_are_hairline_bars_of_what_is_left_amber_under_25_and_ruby_under_10() {
    let q = model(
        &[
            plan(Agent::Claude, vec![window("5h", Some(300), 42.0, Some(3_600_000)), window("sem", Some(10_080), 78.0, None)]),
            plan(Agent::Codex, vec![window("5h", Some(300), 95.0, None), window("sem", Some(10_080), 12.0, None)]),
        ],
        None,
    );
    let lines = q.rail_lines(22);
    let rows: Vec<String> = lines.iter().map(line_text).collect();
    assert!(rows.iter().all(|row| row.chars().count() <= 22), "{rows:#?}");
    let claude = rows.iter().position(|row| row.ends_with("Claude")).expect("Claude's name");
    let reset = short_reset(60 * MIN);
    let bar_cells = 22 - 3 - 4 - 1 - Line::from(reset.as_str()).width();
    let filled = (58 * bar_cells + 50) / 100;
    assert_eq!(rows[claude + 1], format!("5h {}{} 58% {reset}", "━".repeat(filled), "─".repeat(bar_cells - filled)), "{rows:#?}");
    let bar = |row: usize| lines[row].spans.iter().find(|s| s.content.starts_with('━')).map(|s| s.style.fg);
    let percent = |row: usize| lines[row].spans.iter().find(|s| s.content.ends_with('%')).map(|s| s.style);
    assert_eq!(bar(claude + 1), Some(Some(theme::CALM)));
    assert_eq!(bar(claude + 2), Some(Some(theme::AMBER)), "22 % left: amber");
    assert!(percent(claude + 2).unwrap().add_modifier.contains(Modifier::BOLD));
    let codex = rows.iter().position(|row| row.ends_with("Codex")).expect("Codex's name");
    assert_eq!(bar(codex + 1), Some(Some(theme::RUBY)), "5 % left: ruby");
    assert_eq!(bar(codex + 2), Some(Some(theme::CALM)), "88 % left: calm");
    assert!(rows[codex + 1].ends_with("   5%") && rows[codex + 1].contains("━─"), "anything left shows a cell: {:?}", rows[codex + 1]);
    let agy = rows.iter().position(|row| row.ends_with("Antigravity")).expect("Antigravity's name");
    assert_eq!(rows[agy + 1], format!("{}sin lectura", " ".repeat(11)), "no reading, no bar; under the name when it does not fit beside it: {rows:#?}");
    // Without the right column (under 139 columns): one line of numbers, the low ones in colour; providers with nothing to say are left out.
    let line = q.rail_line(79);
    let text = line_text(&line);
    assert!(text.contains(&format!("58% {reset} · 22%")) && text.contains("5% · 88%") && !text.contains("Antigravity") && !text.contains("sin lectura"), "{text}");
    assert_eq!(line.alignment, Some(ratatui::layout::Alignment::Right));
    assert!(line.spans.iter().any(|s| s.content == "5%" && s.style.fg == Some(theme::RUBY)));
    assert!(line_text(&q.rail_line(10)).chars().count() <= 10, "cut to its width");
}

// odd/tasks/aether-c2-observability-parity.md S10: an agent without a reported quota is never drawn as 0 %.
#[test]
fn a_provider_without_a_reading_never_renders_zero_percent() {
    let q = model(&[], None);
    for width in [20, 40, 80] {
        for row in text(&q, width, 12).iter().chain(q.segments().iter()) {
            assert!(!row.contains("0 %") && !row.contains("0%"), "{row:?}");
        }
    }
    assert!(q.segments().iter().all(|s| s.contains("sin lectura")), "{:?}", q.segments());
}

#[test]
fn the_spend_rows_keep_anthropic_first_whatever_order_the_readings_come_in() {
    let q = model(&[], None).with_spend(&[spent("openai-api", 4_200, 4_200, 0), spent("opencode", 5, 5, 0), spent("deepseek", 5, 5, 0), spent("anthropic-api", 123_400, 123_400, 0)]);
    let rows: Vec<(&str, &str)> = q.entries.iter().filter(|e| matches!(e.body, Body::Spend(_))).map(|e| (e.id, e.name)).collect();
    assert_eq!(rows, [("anthropic-api", "Anthropic API"), ("openai-api", "OpenAI API")], "only the engines AETHER prices, in the panel's order");
}

// ---------- the Antigravity status line reading (odd/tasks/agy-statusline-quota.md S4) ----------

fn agy_reading(read_ago_ms: u64, windows: Vec<UsageWindow>) -> PlanUsage {
    PlanUsage { agent: Agent::Agy, plan: Some("Pro".into()), windows, updated_ms: NOW - read_ago_ms, source: "Antigravity status line".into() }
}

fn agy_windows() -> Vec<UsageWindow> {
    vec![window("5 hours", Some(300), 37.572193, Some(90 * MIN)), window("Weekly", Some(10_080), 6.22, Some(3 * 24 * 60 * MIN))]
}

fn agy_status(state: crate::usage::AgyUsageState) -> Option<crate::usage::AgyUsageStatus> {
    Some(crate::usage::AgyUsageStatus { state })
}

#[test]
fn an_antigravity_reading_shows_its_windows_their_reset_and_how_old_it_is() {
    let q = model(&[agy_reading(3 * MIN, agy_windows())], None);
    let rows = text(&q, 60, 20);
    let head = rows.iter().position(|row| row.contains("Antigravity")).expect("Antigravity's block");
    assert!(rows[head].contains(" Pro ") && rows[head].ends_with("hace 3m"), "{rows:#?}");
    assert_eq!(Line::from(rows[head].as_str()).width(), 60, "the age sits at the right edge");
    assert!(rows[head + 1].contains("5h") && rows[head + 1].contains("62% restante") && rows[head + 1].ends_with(&word_reset(90 * MIN)), "{rows:#?}");
    assert!(rows[head + 2].contains("Sem") && rows[head + 2].contains("94% restante"), "{rows:#?}");
    // Under a minute old it was read just now; nobody else has an age (their readings are polled).
    assert!(text(&model(&[agy_reading(59_000, agy_windows())], None), 60, 20)[head].ends_with("ahora"));
    let others = model(&[plan(Agent::Claude, agy_windows()), plan(Agent::Codex, agy_windows())], None);
    assert!(text(&others, 60, 20).iter().all(|row| !row.contains("hace") && !row.contains("ahora") && !row.contains("obsoleta")));
}

#[test]
fn an_antigravity_reading_older_than_fifteen_minutes_says_obsoleta_in_every_layout() {
    let edge = model(&[agy_reading(15 * MIN, agy_windows())], None);
    assert!(text(&edge, 60, 20).iter().any(|row| row.ends_with("hace 15m")), "fifteen minutes is still fresh");
    let old = model(&[agy_reading(125 * MIN, agy_windows())], None);
    let rows = text(&old, 60, 20);
    assert!(rows.iter().any(|row| row.contains("Antigravity") && row.ends_with("obsoleta · 2h 05m")), "{rows:#?}");
    assert!(rows.iter().any(|row| row.contains("62% restante")), "the numbers stay, with their age: {rows:#?}");
    // One row per provider, and the one line over the chat: the word alone.
    let compact = text(&old, 70, 3);
    assert!(compact.iter().any(|row| row.contains("Antigravity") && row.contains("obsoleta") && row.contains("62%")), "{compact:#?}");
    let line = line_text(&old.rail_line(79));
    assert!(line.contains("62%") && line.contains("94%") && line.ends_with(" obsoleta"), "{line}");
    let fresh = model(&[agy_reading(3 * MIN, agy_windows())], None);
    assert!(!text(&fresh, 70, 3).concat().contains("hace") && !line_text(&fresh.rail_line(79)).contains("hace"), "a fresh reading adds no words to the short forms");
    // The rail's column: beside the name when it fits, under it when it does not.
    let rail: Vec<String> = fresh.rail_lines(22).iter().map(line_text).collect();
    assert!(rail.iter().any(|row| row.contains("Antigravity") && row.ends_with("hace 3m") && row.chars().count() == 22), "{rail:#?}");
    let rail: Vec<String> = old.rail_lines(22).iter().map(line_text).collect();
    let name = rail.iter().position(|row| row.ends_with("Antigravity")).expect("the name alone");
    assert_eq!(rail[name + 1], format!("{}obsoleta · 2h 05m", " ".repeat(22 - 17)), "{rail:#?}");
}

#[test]
fn an_antigravity_window_whose_reset_has_passed_reads_reiniciado() {
    let passed = UsageWindow { label: "5 hours".into(), used_percent: 80.0, window_mins: Some(300), resets_at: Some(NOW - 1) };
    let q = model(&[agy_reading(20 * MIN, vec![passed, window("Weekly", Some(10_080), 6.22, Some(3 * 24 * 60 * MIN))])], None);
    assert_eq!(rows_of(&q, "agy")[0], "5h  ▕██████████▏ reiniciado", "nothing of a window that has reset is used");
    assert!(rows_of(&q, "agy")[1].contains("94% restante"));
}

#[test]
fn antigravity_without_a_reading_says_why_in_fixed_words() {
    use crate::usage::AgyUsageState as S;
    let cases = [
        (S::NotInstalled, "Falta el hook de agy"),
        (S::Waiting, "Esperando a agy"),
        (S::Unreadable, "Lectura ilegible"),
        (S::NoQuota, "Sin cuotas en uso"),
    ];
    for (state, why) in cases {
        let q = model(&[], None).with_agy(agy_status(state));
        let rows = text(&q, 60, 20);
        let head = rows.iter().position(|row| row.contains("Antigravity")).expect("its own block");
        assert_eq!((rows[head + 1].as_str(), rows[head + 2].as_str()), (" sin lectura", format!(" ({why})").as_str()), "{rows:#?}");
        assert!(text(&q, 70, 3).iter().any(|row| row.contains("Antigravity") && row.ends_with(&format!("sin lectura ({why})"))), "one row per provider says it too");
        // The rail: under «sin lectura», when it fits its column.
        let rail: Vec<String> = q.rail_lines(22).iter().map(line_text).collect();
        let name = rail.iter().position(|row| row.ends_with("Antigravity")).expect("the name alone");
        assert_eq!(rail[name + 2].trim_start(), format!("({why})"), "{rail:#?}");
        assert!(rail.iter().all(|row| !row.contains("Esperando la línea")), "Claude's longer reason does not fit the column and stays out: {rail:#?}");
    }
    // Nothing said by the observer, a state this build does not know, or a reading on its way: the quiet shared row.
    for quiet in [None, agy_status(S::Unknown), agy_status(S::Available)] {
        assert_eq!(model(&[], None).with_agy(quiet), model(&[], None));
    }
    // The reason is only for a missing reading; it never replaces windows.
    let read = model(&[agy_reading(MIN, agy_windows())], None);
    assert_eq!(read.clone().with_agy(agy_status(S::NotInstalled)), read);
}

#[test]
fn two_antigravity_families_keep_their_name_on_every_window_the_week_too() {
    let windows = vec![
        window("Gem · 5h", Some(300), 10.0, None), window("Gem · weekly", Some(10_080), 20.0, None),
        window("3P · 5h", Some(300), 30.0, None), window("3P · weekly", Some(10_080), 40.0, None),
    ];
    let q = model(&[agy_reading(MIN, windows)], None);
    let labels: Vec<&str> = batteries(&q, "agy").iter().map(|b| b.label.as_str()).collect();
    assert_eq!(labels, ["Gem 5h", "Gem Sem", "3P 5h", "3P Sem"]);
    // The rail's column gives these labels their cells instead of cutting them to three.
    let rail: Vec<String> = q.rail_lines(22).iter().map(line_text).collect();
    let name = rail.iter().position(|row| row.contains("Antigravity")).unwrap();
    for (row, label) in rail[name + 1..name + 5].iter().zip(labels) {
        assert!(row.starts_with(&format!("{label} ")) && row.chars().count() == 22, "{rail:#?}");
    }
    assert!(rail[name + 1].ends_with(" 90%") && rail[name + 4].ends_with(" 60%"), "{rail:#?}");
}

// ---- OpenCode Go (cuotas-configurables-opencode-go S2) ------------------------------------------------------------

fn go_ok(windows: Vec<UsageWindow>) -> crate::opencode_go_usage::Report {
    crate::opencode_go_usage::Report::Ok { windows, limited: vec![], updated_ms: NOW }
}

/// The three meters OpenCode answers are drawn as they came: five hours, week and month, what is LEFT of each and its
/// reset, after the other subscriptions and before any money row.
#[test]
fn opencode_go_draws_its_three_windows_after_the_subscriptions() {
    let go = go_ok(vec![window("5 hours", Some(300), 30.0, Some(60 * MIN)), window("Weekly", Some(10_080), 100.0, Some(2 * 1440 * MIN)), window("Mes", None, 50.0, Some(20 * 1440 * MIN))]);
    let q = model(&[], None).with_opencode_go(Some(&go), NOW).with_balance(Some(&Report::Ok { available: true, currency: "USD".into(), total: 5.0, granted: 0.0, topped_up: 5.0, updated_ms: 1 }));
    assert_eq!(q.entries.iter().map(|e| e.id).collect::<Vec<_>>(), ["claude", "codex", "agy", OPENCODE_GO, "deepseek"]);
    let labels: Vec<_> = batteries(&q, OPENCODE_GO).iter().map(|b| b.label.clone()).collect();
    assert_eq!(labels, ["5h", "Sem", "Mes"]);
    let texts: Vec<_> = batteries(&q, OPENCODE_GO).iter().map(|b| b.text(true)).collect();
    assert_eq!(texts, ["70% restante", "0% restante", "50% restante"]);
    let rail: Vec<String> = q.rail_lines(40).iter().map(|l| l.to_string()).collect();
    assert!(rail.iter().any(|l| l.contains("OpenCode Go")), "{rail:#?}");
    assert!(rail.iter().any(|l| l.contains("5h") && l.contains("70%")), "{rail:#?}");
}

/// No key, a refused key, a key without Go or a failed reading say so in fixed words and never draw a bar; before the
/// first reading the provider is the quiet «sin lectura». A second reading replaces the first.
#[test]
fn opencode_go_without_a_reading_says_why_and_invents_no_number() {
    use crate::opencode_go_usage::Report as Go;
    for (report, why) in [
        (Some(Go::NoKey), Some("sin clave: /key opencode-go")),
        (Some(Go::Error { reason: "unauthorized".into() }), Some("clave rechazada")),
        (Some(Go::Error { reason: "no_subscription".into() }), Some("la clave no tiene OpenCode Go")),
        (Some(Go::Error { reason: "network".into() }), Some("sin conexión")),
        (Some(Go::Error { reason: "anything".into() }), Some("respuesta inesperada")),
        (None, None),
    ] {
        let q = model(&[], None).with_opencode_go(Some(&go_ok(vec![window("5 hours", Some(300), 10.0, None)])), NOW).with_opencode_go(report.as_ref(), NOW);
        let entry = q.entries.iter().filter(|e| e.id == OPENCODE_GO).collect::<Vec<_>>();
        assert_eq!(entry.len(), 1, "one OpenCode Go row");
        assert_eq!(entry[0].body, Body::Missing { reason: why.map(str::to_owned) }, "{report:?}");
        let rail: String = q.rail_lines(40).iter().map(|l| l.to_string()).collect::<Vec<_>>().join("\n");
        assert!(!rail.lines().any(|l| l.contains("OpenCode Go") && l.contains('%')), "{rail}");
    }
}

/// A quota the user took off the board is not drawn anywhere: the right column, its one-line form and the classic panel.
#[test]
fn a_hidden_quota_leaves_every_form_of_the_panel() {
    let usage = [plan(Agent::Codex, vec![window("5 hours", Some(300), 20.0, Some(60 * MIN))]), plan(Agent::Claude, vec![window("5 hours", Some(300), 40.0, Some(60 * MIN))])];
    let q = model(&usage, None).without(&["codex".to_owned()]);
    assert_eq!(q.entries.iter().map(|e| e.id).collect::<Vec<_>>(), ["claude", "agy"]);
    let rail: String = q.rail_lines(40).iter().map(|l| l.to_string()).collect::<Vec<_>>().join("\n");
    assert!(!rail.contains("Codex") && rail.contains("Claude"), "{rail}");
    assert!(!q.rail_line(80).to_string().contains("80%"), "Codex's 80% left is not in the line over the chat");
    assert!(text(&q, 50, 10).iter().all(|l| !l.contains("Codex")));
}

/// Where the column has room, every window row of the rail has the same columns: the bars end at one cell, the
/// percents under one another and the resets in one column, kept clear on a row that has none. A column too narrow
/// for that lays each row out alone, so that a reset shortens only its own bar.
#[test]
fn the_rails_window_rows_share_their_columns_where_the_column_has_room() {
    let q = model(
        &[
            plan(Agent::Claude, vec![window("5h", Some(300), 42.0, Some(60 * MIN)), window("sem", Some(10_080), 78.0, Some(3 * 24 * 60 * MIN))]),
            plan(Agent::Codex, vec![window("5h", Some(300), 0.0, None), window("sem", Some(10_080), 12.0, Some(2 * 24 * 60 * MIN))]),
        ],
        None,
    );
    let windows = |width: usize| -> Vec<String> { q.rail_lines(width).iter().map(line_text).filter(|row| row.contains('%')).collect() };
    let at = |row: &str, wanted: fn(char) -> bool| row.chars().position(wanted);
    let wide = windows(33);
    assert_eq!(wide.len(), 4, "{wide:#?}");
    for row in &wide {
        assert_eq!(at(row, |c| c == '%'), at(&wide[0], |c| c == '%'), "the percents are under one another: {wide:#?}");
        assert_eq!(at(row, |c| c == '━' || c == '─'), Some(4), "a cell of air after the label: {wide:#?}");
        assert!(row.chars().count() <= 33, "{wide:#?}");
    }
    let (short, weekly) = (short_reset(60 * MIN), short_reset(3 * 24 * 60 * MIN));
    assert!(wide[0].ends_with(&format!(" 58% {short}")) && wide[1].ends_with(&format!(" 22% {weekly}")), "{wide:#?}");
    assert_eq!(at(&wide[0], |c| c == '↻'), at(&wide[1], |c| c == '↻'), "the resets start at one cell: {wide:#?}");
    assert!(wide[2].ends_with("100%"), "a window without a reset leaves that column clear: {wide:#?}");
    // 24 cells, the narrowest column the layout makes: a reset on another day says only its day, which is as wide as
    // a clock, so the columns still line up and every bar keeps its cells.
    let day = |clock: &str| { let parts: Vec<_> = clock.split(' ').collect(); if parts.len() == 3 { parts[..2].join(" ") } else { clock.to_owned() } };
    let tight = windows(24);
    assert!(tight.iter().all(|row| at(row, |c| c == '%') == at(&tight[0], |c| c == '%') && row.chars().count() <= 24), "{tight:#?}");
    assert!(tight[0].ends_with(&format!(" 58% {}", day(&short))) && tight[1].ends_with(&format!(" 22% {}", day(&weekly))), "{tight:#?}");
    assert!(tight[1].matches(['━', '─']).count() >= 6 && !tight[1].contains(':'), "{tight:#?}");
    // 22 cells cannot give every bar six of them beside the week's date: each row alone, as before, so the window
    // without a reset keeps the whole row for its bar.
    let narrow = windows(22);
    assert_ne!(at(&narrow[0], |c| c == '%'), at(&narrow[2], |c| c == '%'), "{narrow:#?}");
    assert!(narrow[2].ends_with("100%") && narrow[2].chars().count() == 22, "{narrow:#?}");
    assert!(narrow.iter().all(|row| row.chars().count() <= 22), "{narrow:#?}");
}
