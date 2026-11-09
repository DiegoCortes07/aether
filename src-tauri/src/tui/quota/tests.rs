use super::*;
use crate::model::Agent;
use crate::usage::{ClaudeUsageState, ClaudeUsageStatus, OauthState, OauthStatus, PlanUsage, UsageWindow};
use ratatui::style::Color;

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

/// The batteries of a provider as plain rows at a generous width.
fn rows_of(q: &Quota, id: &str) -> Vec<String> {
    let b = batteries(q, id);
    let lw = b.iter().map(|b| b.label.chars().count()).max().unwrap();
    b.iter().map(|b| b.row(lw, 200).plain()).collect()
}

const WAITING: &str = "Esperando la línea de estado";

// ---------- providers and S13 ----------

#[test]
fn one_entry_per_quota_provider_in_the_hud_order() {
    let q = model(&[], None);
    let ids: Vec<_> = q.entries.iter().map(|e| (e.id, e.name)).collect();
    assert_eq!(ids, [("claude", "Claude"), ("codex", "Codex"), ("agy", "Antigravity")]);
}

#[test]
fn agents_outside_the_desktop_quota_agents_are_never_shown() {
    let usage = [plan(Agent::Deepseek, vec![window("x", Some(300), 50.0, None)]), plan(Agent::Opencode, vec![window("x", Some(300), 60.0, None)])];
    assert_eq!(model(&usage, None), model(&[], None));
}

#[test]
fn no_usage_reads_sin_lectura_for_every_provider_and_claude_gives_its_reason() {
    let rows = text(&model(&[], None), 60, 20);
    assert_eq!(
        rows,
        ["✳ Claude", " sin lectura", " (Esperando la línea de estado)", "", "⬡ Codex", " sin lectura", "", "✦ Antigravity", " sin lectura"]
    );
    // The default status is the desktop's initial one (app.js:344): waiting for the status line.
    let waiting = ClaudeUsageStatus::default();
    assert_eq!(model(&[], Some(&waiting)), model(&[], None));
}

#[test]
fn a_provider_with_an_empty_window_list_is_absent_like_on_the_desktop() {
    let usage = [plan(Agent::Codex, vec![])];
    assert_eq!(model(&usage, None), model(&[], None));
}

#[test]
fn claude_status_copy_matches_the_desktop_for_each_state() {
    // ui/app.js:1427-1433 (usageCards).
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
    // ui/app.js:1385-1401.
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
fn claude_windows_are_batteries_with_remaining_percent_and_the_desktop_reset_format() {
    let usage = [plan(
        Agent::Claude,
        vec![
            window("5 hours", Some(300), 42.4, Some(125 * MIN)),
            window("Weekly", Some(10_080), 12.5, Some((3 * 24 * 60 + 4 * 60) * MIN)),
        ],
    )];
    // The bar fills with what is USED (ui/app.js:1280-1286); the text says what is left (:1287, :1295).
    assert_eq!(
        rows_of(&model(&usage, None), "claude"),
        ["5h  ▕████░░░░░░▏ 58% restante · reinicia en 2h 05m", "Sem ▕█░░░░░░░░░▏ 87% restante · reinicia en 3d 4h"]
    );
}

#[test]
fn the_panel_draws_the_icon_name_and_one_row_per_window() {
    let usage = [plan(Agent::Claude, vec![window("5 hours", Some(300), 50.0, None)]), plan(Agent::Codex, vec![window("5 hours", Some(300), 10.0, None)])];
    let rows = text(&model(&usage, None), 60, 20);
    assert_eq!(rows[0], "✳ Claude");
    assert_eq!(rows[1], " 5h ▕█████░░░░░▏ 50% restante");
    assert_eq!(rows[2], "");
    assert_eq!(rows[3], "⬡ Codex");
    assert_eq!(rows[4], " 5h ▕█░░░░░░░░░▏ 90% restante");
}

#[test]
fn the_plan_name_follows_the_provider_name() {
    let mut u = plan(Agent::Claude, vec![window("5 hours", Some(300), 50.0, None)]);
    u.plan = Some("Max".into());
    assert_eq!(text(&model(&[u], None), 40, 20)[0], "✳ Claude · Max");
}

#[test]
fn percent_is_clamped_and_the_fill_rounds_the_rounded_percent_to_the_cells() {
    // ui/app.js:1280 clamps 0..100 and :1287 rounds like Math.round (halves up).
    let one = |used: f64| {
        let usage = [plan(Agent::Codex, vec![window("5 hours", Some(300), used, None)])];
        rows_of(&model(&usage, None), "codex").remove(0)
    };
    assert_eq!(one(130.0), "5h ▕██████████▏ 0% restante");
    assert_eq!(one(-5.0), "5h ▕░░░░░░░░░░▏ 100% restante");
    assert_eq!(one(100.0), "5h ▕██████████▏ 0% restante");
    assert_eq!(one(0.0), "5h ▕░░░░░░░░░░▏ 100% restante");
    assert_eq!(one(4.0), "5h ▕░░░░░░░░░░▏ 96% restante");
    assert_eq!(one(5.0), "5h ▕█░░░░░░░░░▏ 95% restante");
    assert_eq!(one(94.0), "5h ▕█████████░▏ 6% restante");
    assert_eq!(one(95.0), "5h ▕██████████▏ 5% restante");
    assert_eq!(one(12.5), "5h ▕█░░░░░░░░░▏ 87% restante");
}

#[test]
fn colour_thresholds_are_the_apps_70_and_90() {
    // ui/app.js:1282: pct >= 90 high, >= 70 mid, else ok.
    let level = |used: f64| {
        let usage = [plan(Agent::Codex, vec![window("5 hours", Some(300), used, None)])];
        batteries(&model(&usage, None), "codex")[0].level()
    };
    assert_eq!(level(0.0), Level::Ok);
    assert_eq!(level(69.9), Level::Ok);
    assert_eq!(level(70.0), Level::Mid);
    assert_eq!(level(89.9), Level::Mid);
    assert_eq!(level(90.0), Level::High);
    assert_eq!(level(250.0), Level::High);
}

fn fill_colour(q: &Quota, row: usize) -> Color {
    let lines = q.lines(60, 20);
    lines[row].spans.iter().find(|s| s.content.contains('█')).unwrap().style.fg.unwrap()
}

#[test]
fn the_fill_wears_the_brand_colour_then_amber_then_red() {
    let at = |used: f64| model(&[plan(Agent::Claude, vec![window("5 hours", Some(300), used, None)])], None);
    assert_eq!(fill_colour(&at(20.0), 1), theme::identity("claude").color);
    assert_eq!(fill_colour(&at(75.0), 1), theme::AMBER);
    assert_eq!(fill_colour(&at(95.0), 1), theme::RED);
    // The title wears the brand colour of its provider.
    assert_eq!(at(20.0).lines(60, 20)[0].spans[0].style.fg, Some(theme::identity("claude").color));
}

#[test]
fn an_expired_window_reads_reiniciado_with_an_empty_bar_and_no_reset() {
    // ui/app.js:1279-1280, 1295: expired = resetsAt <= now → 0 % and «reiniciado».
    for resets in [NOW, NOW - 1, 0] {
        let mut w = window("5 hours", Some(300), 88.0, None);
        w.resets_at = Some(resets);
        let row = rows_of(&model(&[plan(Agent::Claude, vec![w])], None), "claude").remove(0);
        assert_eq!(row, "5h ▕░░░░░░░░░░▏ reiniciado", "{resets}");
    }
}

#[test]
fn a_window_without_a_reset_time_shows_no_reset_text() {
    let usage = [plan(Agent::Claude, vec![window("5 hours", Some(300), 7.0, None)])];
    assert_eq!(rows_of(&model(&usage, None), "claude")[0], "5h ▕█░░░░░░░░░▏ 93% restante");
}

#[test]
fn a_window_without_a_finite_percent_reads_sin_lectura_and_has_no_bar() {
    let usage = [plan(Agent::Claude, vec![window("5 hours", Some(300), f64::NAN, Some(MIN))])];
    assert_eq!(rows_of(&model(&usage, None), "claude")[0], "5h sin lectura");
}

#[test]
fn reset_time_uses_the_desktop_fmtin_steps() {
    // ui/app.js:1176-1182 fmtIn.
    for (ms, expected) in [
        (30 * MIN, "30m"),
        (59 * MIN + 29_000, "59m"),
        (60 * MIN, "1h 00m"),
        (47 * 60 * MIN + 59 * MIN, "47h 59m"),
        (48 * 60 * MIN, "2d 0h"),
        (50 * 60 * MIN, "2d 2h"),
    ] {
        let usage = [plan(Agent::Claude, vec![window("x", Some(300), 1.0, Some(ms))])];
        assert!(rows_of(&model(&usage, None), "claude")[0].ends_with(&format!("· reinicia en {expected}")), "{expected}");
    }
}

#[test]
fn window_labels_follow_the_desktop_strip() {
    // ui/app.js:1262-1275 winLabel + 1449-1452 stripLabel.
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
    let same_text = [plan(Agent::Claude, vec![window("5 hours", Some(300), 42.2, Some(125 * MIN + 5_000)), window("Weekly", Some(10_080), 12.0, None)])];
    let other = [plan(Agent::Claude, vec![window("5 hours", Some(300), 43.0, Some(125 * MIN)), window("Weekly", Some(10_080), 12.0, None)])];
    assert_eq!(model(&a, None), model(&same_text, None));
    assert_ne!(model(&a, None), model(&other, None));
    assert_ne!(model(&a, None), quota_model(&a, None, NOW + 2 * MIN));
}

// ---------- narrow panels ----------

#[test]
fn a_battery_shrinks_first_then_drops_the_reset_text_and_never_wraps() {
    let usage = [plan(Agent::Claude, vec![window("5 hours", Some(300), 42.4, Some(125 * MIN))])];
    let q = model(&usage, None);
    let b = &batteries(&q, "claude")[0];
    let at = |w: usize| b.row(2, w).plain();
    assert_eq!(at(49), "5h ▕████░░░░░░▏ 58% restante · reinicia en 2h 05m");
    assert_eq!(at(45), "5h ▕███░░░▏ 58% restante · reinicia en 2h 05m");
    assert_eq!(at(42), "5h ▕█░░▏ 58% restante · reinicia en 2h 05m");
    // Below the smallest battery with its reset the reset goes and the battery grows back.
    assert_eq!(at(41), "5h ▕████░░░░░░▏ 58% restante");
    assert_eq!(at(28), "5h ▕████░░░░░░▏ 58% restante");
    assert_eq!(at(27), "5h ▕████░░░░░▏ 58% restante");
    assert_eq!(at(21), "5h ▕█░░▏ 58% restante");
    // Without room for a battery only the label and the text stay; then the text is cut.
    assert_eq!(at(20), "5h 58% restante");
    assert_eq!(at(15), "5h 58% restante");
    assert_eq!(at(14), "5h 58% restan…");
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
fn a_short_band_gets_one_row_per_provider_with_every_window() {
    let usage = [
        plan(Agent::Claude, vec![window("5 hours", Some(300), 42.0, Some(125 * MIN)), window("Weekly", Some(10_080), 12.0, None)]),
        plan(Agent::Codex, vec![window("5 hours", Some(300), 80.0, None)]),
    ];
    let rows = text(&model(&usage, None), 70, 3);
    assert_eq!(
        rows,
        [
            "✳ Claude 5h ▕████░░░░░░▏ 58%  Sem ▕█░░░░░░░░░▏ 88%",
            "⬡ Codex 5h ▕████████░░▏ 20%",
            "✦ Antigravity sin lectura",
        ]
    );
}

#[test]
fn a_compact_row_shrinks_its_bars_then_drops_whole_windows_with_an_ellipsis() {
    let usage = [plan(Agent::Claude, vec![window("5 hours", Some(300), 42.0, None), window("Weekly", Some(10_080), 12.0, None)])];
    let q = model(&usage, None);
    let row = |w: usize| text(&q, w, 3)[0].clone();
    assert_eq!(row(50), "✳ Claude 5h ▕████░░░░░░▏ 58%  Sem ▕█░░░░░░░░░▏ 88%");
    assert_eq!(row(41), "✳ Claude 5h ▕██░░░▏ 58%  Sem ▕█░░░░▏ 88%");
    assert_eq!(row(36), "✳ Claude 5h ▕█░░▏ 58%  Sem ▕░░░▏ 88%");
    assert_eq!(row(35), "✳ Claude 5h ▕████░░░░░░▏ 58% …");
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
                let m = ((r - NOW) as f64 / 60_000.0 + 0.5).floor() as u64;
                let h = m / 60;
                ok.extend([m, h, m % 60, h / 24, h % 24].iter().map(u64::to_string));
                ok.push(format!("{:02}", m % 60));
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
                let rows = text(&Quota { entries: vec![entry.clone()] }, 60, 10).join("\n");
                assert!(rows.contains("sin lectura") && !rows.contains('█') && !rows.contains('░') && !rows.contains('▕'), "{rows}");
            }
        }
    }
}

#[test]
fn nothing_is_shown_for_deepseek_balance_or_any_money() {
    let mut rng = Rng(42);
    for _ in 0..300 {
        let (usage, claude) = random_usage(&mut rng);
        let all = text(&model(&usage, Some(&claude)), 80, 30).join("\n");
        assert!(!all.contains("DeepSeek") && !all.contains("Saldo") && !all.contains('$'), "{all}");
    }
}
