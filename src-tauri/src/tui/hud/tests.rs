use super::*;
use crate::model::Agent;
use crate::usage::{ClaudeUsageState, ClaudeUsageStatus, OauthState, OauthStatus, PlanUsage, UsageWindow};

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

fn status(state: ClaudeUsageState, oauth: Option<(OauthState, Option<u64>)>) -> ClaudeUsageStatus {
    ClaudeUsageStatus { state, last_received_ms: None, oauth: oauth.map(|(state, retry_in_mins)| OauthStatus { state, retry_in_mins }) }
}

fn usage_line(usage: &[PlanUsage], claude: Option<&ClaudeUsageStatus>) -> String {
    let lines = hud_lines(WORD, usage, claude, NOW, 300);
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0], HEAD);
    lines[1].clone()
}

const WAITING: &str = "Claude sin lectura (Esperando la línea de estado)";
const CODEX_NONE: &str = "Codex sin lectura";
const AGY_NONE: &str = "Antigravity sin lectura";

#[test]
fn no_usage_at_all_reads_sin_lectura_for_every_agent_and_claude_waits() {
    assert_eq!(usage_line(&[], None), format!("{WAITING} · {CODEX_NONE} · {AGY_NONE}"));
    // The default status is the desktop's initial one (app.js:344): waiting for the status line.
    let waiting = ClaudeUsageStatus::default();
    assert_eq!(usage_line(&[], Some(&waiting)), format!("{WAITING} · {CODEX_NONE} · {AGY_NONE}"));
}

#[test]
fn an_agent_with_an_empty_window_list_is_absent_like_on_the_desktop() {
    let usage = [plan(Agent::Codex, vec![])];
    assert!(usage_line(&usage, None).contains(CODEX_NONE));
}

#[test]
fn claude_five_hour_and_weekly_windows_show_rounded_percent_and_the_desktop_reset_format() {
    let usage = [plan(
        Agent::Claude,
        vec![
            window("5 hours", Some(300), 42.4, Some(125 * MIN)),
            window("Weekly", Some(10_080), 12.5, Some((3 * 24 * 60 + 4 * 60) * MIN)),
        ],
    )];
    let avail = status(ClaudeUsageState::Available, None);
    assert_eq!(
        usage_line(&usage, Some(&avail)),
        format!("Claude 5h 42% (reinicia en 2h 05m) · Sem 13% (reinicia en 3d 4h) · {CODEX_NONE} · {AGY_NONE}")
    );
}

#[test]
fn reset_time_uses_the_desktop_fmtin_steps() {
    // ui/app.js:1176-1182 fmtIn: <60 min "Nm"; <48 h "Hh MMm"; else "Dd Hh".
    for (ms, text) in [
        (30 * MIN, "30m"),
        (59 * MIN + 29_000, "59m"),
        (60 * MIN, "1h 00m"),
        (47 * 60 * MIN + 59 * MIN, "47h 59m"),
        (48 * 60 * MIN, "2d 0h"),
        (50 * 60 * MIN, "2d 2h"),
    ] {
        let usage = [plan(Agent::Claude, vec![window("x", Some(300), 1.0, Some(ms))])];
        assert!(usage_line(&usage, None).contains(&format!("(reinicia en {text})")), "{text}");
    }
}

#[test]
fn a_window_without_a_reset_time_shows_no_reset_text() {
    let usage = [plan(Agent::Claude, vec![window("5 hours", Some(300), 7.0, None)])];
    assert!(usage_line(&usage, None).starts_with("Claude 5h 7% · "), "{}", usage_line(&usage, None));
}

#[test]
fn an_expired_window_reads_a_dash_with_no_percent_and_no_reset() {
    // ui/app.js:1431-1432 (strip): expired = resetsAt <= now → "—". This is the desktop's only usage staleness rule.
    for resets in [NOW, NOW - 1, 0] {
        let mut w = window("5 hours", Some(300), 88.0, None);
        w.resets_at = Some(resets);
        let line = usage_line(&[plan(Agent::Claude, vec![w])], None);
        assert!(line.starts_with("Claude 5h — · "), "{resets}: {line}");
        assert!(!line.contains("88"), "{line}");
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
        let line = usage_line(&usage, None);
        assert!(line.contains(&format!("Antigravity {expected} 10%")), "{label}: {line}");
    }
}

#[test]
fn codex_and_antigravity_windows_use_their_names() {
    let usage = [
        plan(Agent::Codex, vec![window("5 hours", Some(300), 1.0, None)]),
        plan(Agent::Agy, vec![window("5 hours", Some(300), 2.0, None)]),
    ];
    assert_eq!(usage_line(&usage, None), format!("{WAITING} · Codex 5h 1% · Antigravity 5h 2%"));
}

#[test]
fn agents_outside_the_desktop_strip_are_never_shown() {
    let usage = [plan(Agent::Deepseek, vec![window("x", Some(300), 50.0, None)]), plan(Agent::Opencode, vec![window("x", Some(300), 60.0, None)])];
    let line = usage_line(&usage, None);
    assert_eq!(line, format!("{WAITING} · {CODEX_NONE} · {AGY_NONE}"));
}

#[test]
fn claude_status_copy_matches_the_desktop_for_each_state() {
    // ui/app.js:1427-1433 (usageCards): waiting → oauth hint or 'Esperando la línea de estado'; connectedWithoutLimits → 'No se informaron límites de cuota'; otherwise 'Esperando a Claude…'.
    let cases = [
        (status(ClaudeUsageState::WaitingForStatusline, None), "Esperando la línea de estado"),
        (status(ClaudeUsageState::ConnectedWithoutLimits, None), "No se informaron límites de cuota"),
        (status(ClaudeUsageState::Available, None), "Esperando a Claude…"),
    ];
    for (st, copy) in cases {
        assert_eq!(usage_line(&[], Some(&st)), format!("Claude sin lectura ({copy}) · {CODEX_NONE} · {AGY_NONE}"));
    }
}

#[test]
fn claude_oauth_hints_match_claudeoauthhint_and_only_apply_while_waiting() {
    // ui/app.js:1385-1401 claudeOauthHint.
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
    for (state, retry, hint) in hints {
        let waiting = status(ClaudeUsageState::WaitingForStatusline, Some((state, retry)));
        assert_eq!(usage_line(&[], Some(&waiting)), format!("Claude sin lectura ({hint}) · {CODEX_NONE} · {AGY_NONE}"), "{state:?}");
        // The desktop only consults the hint in the waiting state.
        let connected = status(ClaudeUsageState::ConnectedWithoutLimits, Some((state, retry)));
        assert!(usage_line(&[], Some(&connected)).contains("(No se informaron límites de cuota)"), "{state:?}");
    }
    // A fine OAuth state gives no hint.
    let ok = status(ClaudeUsageState::WaitingForStatusline, Some((OauthState::Ok, None)));
    assert!(usage_line(&[], Some(&ok)).starts_with(WAITING));
}

#[test]
fn claude_with_windows_shows_no_status_copy() {
    let usage = [plan(Agent::Claude, vec![window("5 hours", Some(300), 3.0, None)])];
    for state in [ClaudeUsageState::WaitingForStatusline, ClaudeUsageState::ConnectedWithoutLimits, ClaudeUsageState::Available] {
        let line = usage_line(&usage, Some(&status(state, Some((OauthState::TokenExpired, None)))));
        assert_eq!(line, format!("Claude 5h 3% · {CODEX_NONE} · {AGY_NONE}"));
    }
}

#[test]
fn narrow_widths_drop_whole_segments_from_the_end_with_an_ellipsis() {
    let full = format!("{WAITING} · {CODEX_NONE} · {AGY_NONE}");
    assert_eq!(full.chars().count(), 95);
    let at = |w: u16| hud_lines(WORD, &[], None, NOW, w)[1].clone();
    assert_eq!(at(95), full);
    assert_eq!(at(94), format!("{WAITING} · {CODEX_NONE} …"));
    assert_eq!(at(71), format!("{WAITING} · {CODEX_NONE} …"));
    assert_eq!(at(70), format!("{WAITING} …"));
    assert_eq!(at(51), format!("{WAITING} …"));
    assert_eq!(at(50), "…");
    assert_eq!(at(1), "…");
    assert_eq!(at(0), "");
}

#[test]
fn a_dropped_window_never_leaves_half_a_number() {
    let usage = [plan(Agent::Claude, vec![window("5 hours", Some(300), 42.0, Some(125 * MIN)), window("Weekly", Some(10_080), 12.0, None)])];
    let at = |w: u16| hud_lines(WORD, &usage, None, NOW, w)[1].clone();
    assert_eq!(at(300), format!("Claude 5h 42% (reinicia en 2h 05m) · Sem 12% · {CODEX_NONE} · {AGY_NONE}"));
    assert_eq!(at(60), "Claude 5h 42% (reinicia en 2h 05m) · Sem 12% …");
    assert_eq!(at(45), "Claude 5h 42% (reinicia en 2h 05m) …");
    assert_eq!(at(36), "Claude 5h 42% (reinicia en 2h 05m) …");
    assert_eq!(at(35), "…");
}

#[test]
fn the_first_line_is_always_the_unfitted_observer_word() {
    assert_eq!(hud_lines("Sin observador · Motivo: desconocido", &[], None, NOW, 10)[0], "AETHER — Sin observador · Motivo: desconocido");
}

#[test]
fn the_model_changes_only_when_what_it_shows_changes() {
    let a = [plan(Agent::Claude, vec![window("5 hours", Some(300), 42.0, Some(125 * MIN)), window("Weekly", Some(10_080), 12.0, None)])];
    let same_text = [plan(Agent::Claude, vec![window("5 hours", Some(300), 42.2, Some(125 * MIN + 5_000)), window("Weekly", Some(10_080), 12.0, None)])];
    let other = [plan(Agent::Claude, vec![window("5 hours", Some(300), 43.0, Some(125 * MIN)), window("Weekly", Some(10_080), 12.0, None)])];
    assert_eq!(hud_model(WORD, &a, None, NOW), hud_model(WORD, &same_text, None, NOW));
    assert_ne!(hud_model(WORD, &a, None, NOW), hud_model(WORD, &other, None, NOW));
    assert_ne!(hud_model(WORD, &a, None, NOW), hud_model("Sin observador", &a, None, NOW));
    assert_ne!(hud_model(WORD, &a, None, NOW), hud_model(WORD, &a, None, NOW + 2 * MIN));
}

// ---------- properties ----------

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

const BAR_CHARS: &str = "█▓▒░▏▎▍▌▋▊▉■▰▱▬▮▯□▪▫●○◐◑◒◓⣿⣀⡇▁▂▃▄▅▆▇#=|[]";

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
    let oauth = if rng.below(2) == 0 {
        let s = [OauthState::Ok, OauthState::RateLimited, OauthState::Network, OauthState::TokenExpired][rng.below(4) as usize];
        let retry = if rng.below(2) == 0 { Some(rng.below(500)) } else { None };
        Some(OauthStatus { state: s, retry_in_mins: retry })
    } else {
        None
    };
    (usage, ClaudeUsageStatus { state, last_received_ms: None, oauth })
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

/// Every digit run a window may legitimately render, computed independently of `hud`.
fn allowed_runs(usage: &[PlanUsage], claude: &ClaudeUsageStatus) -> Vec<String> {
    let mut ok: Vec<String> = Vec::new();
    for u in usage {
        for w in &u.windows {
            ok.push(((w.used_percent + 0.5).floor() as i64).abs().to_string()); // the desktop prints the raw rounded value, negatives included
            if let Some(m) = w.window_mins.filter(|m| *m != 0) {
                ok.extend([m, m / 60, m / 1440].iter().map(u64::to_string));
            }
            if let Some(r) = w.resets_at.filter(|r| *r > NOW) {
                let m = ((r - NOW) as f64 / 60_000.0 + 0.5).floor() as u64;
                let h = m / 60;
                ok.extend([m, h, m % 60, h / 24, h % 24].iter().map(u64::to_string));
                ok.push(format!("{:02}", m % 60));
            }
            // The label itself ("w42") is shown when a window has no usable length.
            ok.extend(digit_runs(&w.label));
        }
    }
    if let Some(retry) = claude.oauth.and_then(|o| o.retry_in_mins) { ok.push(retry.to_string()) }
    ok
}

#[test]
fn no_output_ever_contains_a_bar_gauge_or_block_character() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for _ in 0..3000 {
        let (usage, claude) = random_usage(&mut rng);
        let width = rng.below(200) as u16;
        for line in hud_lines(WORD, &usage, Some(&claude), NOW, width) {
            if let Some(c) = line.chars().find(|c| BAR_CHARS.contains(*c)) {
                panic!("bar character {c:?} in {line:?}");
            }
        }
    }
}

#[test]
fn every_number_in_the_output_comes_from_the_inputs() {
    let mut rng = Rng(0x1234_5678_9ABC_DEF1);
    for _ in 0..3000 {
        let (usage, claude) = random_usage(&mut rng);
        let allowed = allowed_runs(&usage, &claude);
        for line in &hud_lines(WORD, &usage, Some(&claude), NOW, 400)[1..] {
            for run in digit_runs(line) {
                assert!(allowed.contains(&run), "{run:?} in {line:?} is not derived from {usage:?} / {claude:?}");
            }
        }
    }
}

#[test]
fn output_never_exceeds_the_width_and_is_always_a_prefix_of_whole_segments() {
    let mut rng = Rng(0xDEAD_BEEF_CAFE_F00D);
    for _ in 0..2000 {
        let (usage, claude) = random_usage(&mut rng);
        let full = hud_lines(WORD, &usage, Some(&claude), NOW, 1000)[1].clone();
        let width = rng.below(160) as u16;
        let line = hud_lines(WORD, &usage, Some(&claude), NOW, width)[1].clone();
        assert!(line.chars().count() <= width as usize, "{width}: {line:?}");
        if line != full && !line.is_empty() {
            let body = line.strip_suffix(" …").or_else(|| line.strip_suffix('…')).unwrap_or_else(|| panic!("no marker: {line:?}"));
            assert!(body.is_empty() || (full.starts_with(body) && full[body.len()..].starts_with(" · ")), "{line:?} vs {full:?}");
        }
    }
}

#[test]
fn nothing_is_shown_for_deepseek_balance_or_any_money() {
    let mut rng = Rng(42);
    for _ in 0..500 {
        let (usage, claude) = random_usage(&mut rng);
        let text = hud_lines(WORD, &usage, Some(&claude), NOW, 400).join("\n");
        assert!(!text.contains("DeepSeek") && !text.contains("Saldo") && !text.contains('$'), "{text}");
    }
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
    assert_eq!(same.lines(300), plain.lines(300));
    assert_eq!(same.lines(300)[0], HEAD);
    assert!(!same.warns());
}

#[test]
fn a_different_build_warns_on_the_first_row_only() {
    let plain = hud_model(WORD, &[], None, NOW).lines(300);
    let stale = checked(Some(facts(Some("old"))), "new");
    let lines = stale.lines(300);
    assert_eq!(lines[0], format!("{HEAD} · observador de otra versión · reinícialo con: aether-tui --observer-stop"));
    assert_eq!(lines[1], plain[1]);
    assert!(stale.warns());
}

#[test]
fn a_missing_build_is_an_older_observer_and_warns_the_same() {
    let stale = checked(Some(facts(None)), "new");
    assert_eq!(stale.lines(300)[0], format!("{HEAD} · {STALE_BUILD}"));
    assert!(stale.warns());
}

#[test]
fn without_observer_facts_there_is_nothing_to_compare_and_no_warning() {
    let model = checked(None, "new");
    assert_eq!(model.lines(300)[0], HEAD);
    assert!(!model.warns());
}
