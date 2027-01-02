//! What a hosted agent's screen asks the user right now (S9): a permission prompt, a folder-trust question.
//!
//! A hook-less agent in AETHER's terminal host that stops to ask for approval leaves no event saying so: its
//! transcript shows a last command with no result, and nothing else. Its screen does show the question. These checks
//! read the last lines of that screen (whose spaces the host sometimes drops, `Doyouwanttoproceed?`) and say what it
//! asks, so an answer about the agent says it is waiting for the user instead of calling it at work.
use super::first_task::current_input;
use crate::assistant::actions::{echo::drawn_end, Terminals};
use crate::terminal::protocol::SessionInfo;

/// Lines of the screen's end looked at: a prompt is drawn at the bottom.
const LAST_LINES: usize = 20;
/// Words a question to the user is drawn with (lowercase, without spaces), and a «Yes» answers.
const ASKS: [&str; 12] = ["doyouwanttoproceed", "doyouwanttomakethisedit", "doyouwanttocreate", "doyouwanttoallow", "doyouwanttorun", "yes,itrustthisfolder", "isthisaprojectyoucreatedoroneyoutrust", "doyoutrustthefilesinthisfolder",
    // Codex's.
    "wouldyouliketorunthefollowingcommand", "wouldyouliketomakethefollowingedits", "wouldyouliketograntthesepermissions", "doyouwanttoapprovenetworkaccess"];
/// The ones with options of their own, where a «yes» is only something an agent wrote: Codex's, and Claude Code's for the
/// servers of a project.
const ASKS_WITH_OPTIONS: [&str; 6] = ["hooksneedreview", "hooksareneworchanged.", "hookisneworchanged.", "updatenow(runs", "newmcpserverfoundin", "newmcpserversfoundin"];
/// The options a permission prompt offers, any of which marks it as one.
const OPTIONS: [&str; 7] = ["yes,anddon'taskagain", "no,andtellclaude", "yes,allow", "entertoconfirm", "trustallandcontinue", "continuewithouttrusting", "skipuntilnextversion"];

fn flat(line: &str) -> String { line.to_lowercase().chars().filter(|c| !c.is_whitespace()).collect() }

/// What `host` shows now, where a question it already got its answer to is gone. The transcript keeps those too, so its end
/// is only for a host that draws nothing.
pub(super) fn shown_now(term: &dyn Terminals, host: &SessionInfo) -> Vec<String> {
    let drawn = term.screen(&host.id).map(|rows| drawn_end(&rows).to_vec()).unwrap_or_default();
    if drawn.is_empty() { term.tail(&host.id, 30).unwrap_or_default() } else { drawn }
}

/// The lines a dialog of `host` is read from: what it shows, from the agent's own input on.
pub(super) fn lines_now(term: &dyn Terminals, host: &SessionInfo) -> Vec<String> {
    current_input(&host.program, &shown_now(term, host)).to_vec()
}

/// What the screen asks the user, when its last lines draw a question waiting for an answer: the question with the
/// lines just above it (the command or the file it is about), cleaned and bounded.
pub(super) fn question(screen: &[String]) -> Option<String> {
    let start = screen.len().saturating_sub(LAST_LINES);
    let tail = &screen[start..];
    if let Some(asked) = approval(tail) { return Some(asked); }
    let draws = |line: &String, words: &[&str]| { let line = flat(line); words.iter().any(|word| line.contains(word)) };
    let at = tail.iter().rposition(|line| draws(line, &ASKS) || draws(line, &ASKS_WITH_OPTIONS))?;
    let yes = draws(&tail[at], &ASKS);
    let options = tail[at..].iter().any(|line| draws(line, &OPTIONS) || (yes && draws(line, &["yes"])));
    if !options { return None; }
    let from = at.saturating_sub(3);
    let text: Vec<String> = tail[from..=at].iter().map(|l| l.trim().to_owned()).filter(|l| !l.is_empty() && !l.chars().all(|c| matches!(c, '─' | '│' | '╭' | '╮' | '╰' | '╯' | ' '))).collect();
    Some(crate::assistant::clean(&text.join(" · "), 240))
}

/// Words other agents draw an approval with (S10: Gentle Shell and Antigravity do not use Claude Code's dialog).
const APPROVAL: [&str; 6] = ["requiresapproval", "needsyourapproval", "waitingforapproval", "approvalrequired", "[y/n]", "(y/n)"];

/// The longest row of options, without its spaces: the prose of an agent also speaks of what it allows and rejects.
const OPTION_CHARS: usize = 48;
/// The keys OpenCode draws after its options, in their same row.
const KEYS: [&str; 3] = ["ctrl+", "⇆", "enterconfirm"];

/// Diff lines, source listings, comments and test runner rows often mention `allow`/`deny` without being a modal.
fn looks_like_code_or_log(raw: &str) -> bool {
    let t = raw.trim_start();
    if t.is_empty() { return false; }
    if t.starts_with("@@") || t.starts_with("+++") || t.starts_with("---") || t.starts_with('+')
        || t.starts_with("//") || t.starts_with("/*") || t.starts_with("* ")
        || t.starts_with("test ") || t.starts_with("fn ") || t.starts_with("pub ")
        || t.starts_with("let ") || t.starts_with("const ") || t.starts_with("use ")
        || t.starts_with("assert") || t.starts_with("error[") || t.starts_with("warning:")
    {
        return true;
    }
    if let Some((num, rest)) = t.split_once(['|', '│']) {
        let num = num.trim();
        if !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()) && !rest.is_empty() {
            return true;
        }
    }
    t.contains("::") || t.contains("=>") || t.contains("->") || t.contains(';') || t.contains('{') || t.contains('}')
}

/// An approval drawn another way: one of [`APPROVAL`], or an «allow» option next to a «deny» or «reject» one.
fn approval(tail: &[String]) -> Option<String> {
    let flats: Vec<String> = tail.iter().map(|l| flat(l)).collect();
    let code: Vec<bool> = tail.iter().map(|l| looks_like_code_or_log(l)).collect();
    let option = |i: usize, words: [&str; 2]| {
        if code[i] { return false; }
        let f = &flats[i];
        let options = &f[..KEYS.iter().filter_map(|key| f.find(key)).min().unwrap_or(f.len())];
        options.chars().count() <= OPTION_CHARS && words.iter().any(|w| options.contains(w))
    };
    let at = flats.iter().enumerate().rev()
        .find_map(|(i, f)| (!code[i] && APPROVAL.iter().any(|a| f.contains(a))).then_some(i))
        .or_else(|| {
            let deny = (0..flats.len()).rev().find(|&i| option(i, ["deny", "reject"]))?;
            (0..=deny).rev().find(|&i| option(i, ["allow", "approve"])).filter(|a| deny - a <= 4)
        })?;
    let from = at.saturating_sub(2);
    let text: Vec<String> = tail[from..(at + 2).min(tail.len())].iter().map(|l| l.trim().to_owned()).filter(|l| !l.is_empty()).collect();
    Some(crate::assistant::clean(&text.join(" · "), 240))
}

/// Whether the agent's last chat message immediately above an idle composer asks the user an explicit question
/// (for broadcasts, so an unrelated broadcast message does not accidentally answer it). Never matches bare
/// onboarding keywords such as `login`, `api key`, `trust` or `allow`.
pub(super) fn open_chat_question(program: &str, shown: &[String]) -> bool {
    let Some(composer) = super::first_task::composer_slice(program, shown) else { return false };
    let above_len = shown.len().saturating_sub(composer.len());
    let is_chrome = |line: &str| {
        let t = line.trim();
        t.is_empty() || t.chars().all(|c| matches!(c, '─' | '━' | '│' | '┃' | '╭' | '╮' | '╰' | '╯' | ' '))
    };
    let recent: Vec<&str> = shown[..above_len].iter().rev()
        .map(String::as_str)
        .filter(|line| !is_chrome(line))
        .take(6)
        .filter(|line| !looks_like_code_or_log(line))
        .collect();
    const ASKING: [&str; 15] = [
        "do you want", "would you like", "should i ", "want me to", "shall i ",
        "which option", "how would you like",
        "¿quieres", "¿deseas", "¿prefieres", "¿te gustaría", "¿lo hago", "¿sigo", "¿continúo", "¿procedo",
    ];
    recent.iter().any(|line| {
        let lower = line.to_lowercase();
        lower.contains('?') && ASKING.iter().any(|phrase| lower.contains(phrase))
    })
}

/// Whether a hosted terminal's visible screen shows an idle composer below an explicit, unquoted final-report
/// closing declaration (`AETHER:TASK_DONE` or `RAMA LISTA PARA INTEGRAR: sí`) with no pending prompt or question.
pub(in crate::aether) fn declares_done_on_screen(program: &str, shown: &[String]) -> bool {
    let Some(composer) = super::first_task::composer_slice(program, shown) else { return false };
    if question(composer).is_some()
        || super::live_wait::detect(program, shown).is_some()
        || open_chat_question(program, shown)
    {
        return false;
    }
    let above_len = shown.len().saturating_sub(composer.len());
    let is_chrome = |line: &str| {
        let t = line.trim();
        t.is_empty() || t.chars().all(|c| matches!(c, '─' | '━' | '│' | '┃' | '╭' | '╮' | '╰' | '╯' | ' '))
    };
    let mut lines: Vec<&str> = shown[..above_len]
        .iter()
        .map(|line| line.trim_matches(|c: char| c.is_whitespace() || matches!(c, '│' | '┃')))
        .collect();
    while lines.last().is_some_and(|line| is_chrome(line)) {
        lines.pop();
    }
    if lines.is_empty() {
        return false;
    }
    let mut probe = crate::model::AgentEvent::new(crate::model::Agent::Agy, "", 0, crate::model::Kind::Message);
    probe.text = Some(lines.join("\n"));
    probe.declares_task_done() && probe.declares_not_ready().is_none()
}

/// Same as [`declares_done_on_screen`], reading the terminal's rendered screen (or tail fallback).
pub(in crate::aether) fn declares_done_now(term: &dyn Terminals, host: &SessionInfo) -> bool {
    let shown = shown_now(term, host);
    declares_done_on_screen(&host.program, &shown)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str) -> Vec<String> { text.lines().map(str::to_owned).collect() }

    #[test]
    fn a_permission_prompt_is_read_with_the_command_it_asks_about_glued_or_spaced() {
        let screen = lines("● Bash(which node)\n  ⎿  Running…\n╭──────────────────╮\n│ Bash command     │\n│   which node     │\n│   Check node     │\n│ Do you want to proceed? │\n│ ❯ 1. Yes │\n│   2. Yes, and don't ask again for which commands │\n│   3. No, and tell Claude what to do differently (esc) │");
        let asked = question(&screen).expect("a permission prompt");
        assert!(asked.contains("which node") && asked.contains("Do you want to proceed?"), "{asked}");
        let glued = lines("Bashcommand\nnode--version\nDoyouwanttoproceed?\n❯1.Yes\n2.No,andtellClaudewhattododifferently(esc)");
        assert!(question(&glued).is_some_and(|q| q.contains("node--version")), "{:?}", question(&glued));
    }

    #[test]
    fn an_approval_drawn_another_way_is_one_too_and_a_word_alone_is_not() {
        let allow = lines("run_command: rm -rf dist\n  Allow once\n  Allow always\n  Deny");
        assert!(question(&allow).is_some_and(|q| q.contains("rm -rf dist")), "{:?}", question(&allow));
        assert!(question(&lines("Delete 3 files? [y/N]\n")).is_none() || question(&lines("Delete 3 files? [y/n]")).is_some());
        assert!(question(&lines("Bash: node gen.js\nThis command requires approval")).is_some());
        assert!(question(&lines("✓ allowed the request\nall good")).is_none(), "allow without deny is no prompt");
    }

    /// 2026-12-22: two agents stood at this screen of Codex and nothing said so.
    #[test]
    fn the_questions_codex_draws_are_read_with_what_they_are_about_glued_or_spaced() {
        let hooks = "  Hooks need review\n  6 hooks are new or changed.\n  Hooks can run outside the sandbox after you trust them.\n\n› 1. Review hooks\n  2. Trust all and continue\n  3. Continue without trusting (hooks won't run)\n\n  Press enter to confirm or esc to go back";
        for screen in [hooks.to_owned(), hooks.replace(' ', ""), hooks.replace("6 hooks are", "1 hook is")] {
            let asked = question(&lines(&screen)).unwrap_or_else(|| panic!("not read: {screen}"));
            assert!(flat(&asked).contains("hooksneedreview") && flat(&asked).contains("neworchanged"), "{asked}");
        }
        let command = include_str!("../../tests/fixtures/pty_wait/codex-approval.txt");
        assert!(question(&lines(command)).is_some_and(|q| q.contains("Would you like to run the following command?")), "{:?}", question(&lines(command)));
        for plain in ["• The guard used to allow every hook that had no owner at all, whatever it did,\n  and now it rejects the ones that nobody signed for.", "• 6 hooks are new or changed in this branch\n• Continue without trusting the old numbers", "• Would you like to run the tests next? Tell me and I will.\n\n› Ask Codex to do anything\n\n  ? for shortcuts"] {
            assert!(question(&lines(plain)).is_none(), "{plain}");
        }
    }

    /// From 80 columns on, OpenCode draws its options and the keys in one row, far from the title when the change is long.
    #[test]
    fn the_options_opencode_draws_next_to_its_keys_are_an_approval() {
        let dialog = |change: &str| format!("┃\n┃  △ Permission required\n┃    → Edit src/main.rs\n┃\n{change}┃\n┃   Allow once   Always allow   Reject                          ctrl+f fullscreen  ⇆ select  enter confirm\n");
        let wide = dialog("┃    12   -     let port = 80;\n┃    12   +     let port = 8080;\n");
        let long = dialog(&(1..=16).map(|n| format!("┃ {n:2} +     line {n}\n")).collect::<String>());
        for screen in [wide.clone(), long, wide.replace("ctrl+f fullscreen  ", ""), wide.replace(' ', "")] {
            let asked = question(&lines(&screen)).unwrap_or_else(|| panic!("not read: {screen}"));
            assert!(flat(&asked).contains("allowoncealwaysallowreject"), "{asked}");
        }
        assert!(question(&lines(include_str!("../../tests/fixtures/pty_wait/opencode-permission.txt"))).is_some());
    }

    #[test]
    fn a_dialog_about_an_update_or_a_new_server_is_a_question_too() {
        let update = "  ✨ Update available! 0.98.0 -> 0.99.0\n\n  Release notes: https://github.com/openai/codex/releases/latest\n\n› 1. Update now (runs `npm install -g @openai/codex`)\n  2. Skip\n  3. Skip until next version\n\n  Press enter to continue";
        let server = " New MCP server found in .mcp.json: codegraph\n\n MCP servers may execute code or access system resources.\n\n ❯ 1. Use this and all future MCP servers in this project\n   2. Use this MCP server\n   3. Continue without using this MCP server\n\n Enter to confirm · Esc to cancel";
        for (screen, about) in [(update, "updatenow"), (server, "codegraph")] {
            for screen in [screen.to_owned(), screen.replace(' ', "")] {
                assert!(question(&lines(&screen)).is_some_and(|asked| flat(&asked).contains(about)), "{:?} of {screen}", question(&lines(&screen)));
            }
        }
        for prose in ["• I would update now and skip the rest.\n• New MCP server found in the config, so I listed it.", "• New MCP server found in .mcp.json, so yes, the session needs a restart.", "• Hooks need review, so yes, I left them as they were."] {
            assert!(question(&lines(prose)).is_none(), "{prose}");
        }
    }

    #[test]
    fn the_folder_trust_question_is_one_and_ordinary_output_or_a_task_that_mentions_trust_is_not() {
        let trust = lines("Accessing workspace:\nQuick safety check: Is this a project you created or one you trust?\n❯ No, exit\n  Yes, I trust this folder\nEnter to confirm · Esc to cancel");
        assert!(question(&trust).is_some());
        for plain in ["● Write(game.js)\n  ⎿  Wrote 120 lines", "> haz que el login sea de confianza (trust) y pregúntame si quieres proceed\n✻ Working…", ""] {
            assert!(question(&lines(plain)).is_none(), "{plain}");
        }
        // A question already answered scrolls up: only the screen's end counts.
        let mut old = lines("Do you want to proceed?\n❯ 1. Yes");
        old.extend((0..30).map(|n| format!("● Write(f{n}.js)")));
        assert!(question(&old).is_none());
    }

    #[test]
    fn code_diffs_and_auth_test_logs_with_allow_and_deny_are_not_approval_modals() {
        for output in [
            "+  fn allow_login(req: &Req) -> bool {\n+  fn deny_login(req: &Req) -> bool {",
            "  42 | allow_token(&session);\n  43 | deny_token(&session);",
            "test auth::allow_session ... ok\ntest auth::deny_expired ... ok",
            "// allow valid api key, deny revoked token\nconst MODE = \"(y/n)\";",
        ] {
            assert!(question(&lines(output)).is_none(), "false positive on code/log:\n{output}");
        }
    }

    #[test]
    fn declares_done_on_screen_recognizes_final_report_above_idle_composer_and_rejects_declines_or_modals() {
        let done_agy = lines("Implementé el módulo y corrí las pruebas.\n  RAMA LISTA PARA INTEGRAR: sí  \n\n> Auto mode: edits & safe commands\n  ctrl+c to exit");
        assert!(declares_done_on_screen("agy", &done_agy));
        let done_bare = lines("Listo.\nAETHER:TASK_DONE\n\n>");
        assert!(declares_done_on_screen("agy", &done_bare));
        let not_ready = lines("Falta migrar.\nRAMA LISTA PARA INTEGRAR: no — falta migración\n\n>");
        assert!(!declares_done_on_screen("agy", &not_ready));
        let streaming = lines("Resumen\nRAMA LISTA PARA INTEGRAR: sí\nCompilando...");
        assert!(!declares_done_on_screen("agy", &streaming), "requires an idle composer below the report");
        let quoted = lines("Ejemplo:\n```text\nAETHER:TASK_DONE\n\n>");
        assert!(!declares_done_on_screen("agy", &quoted), "unclosed code fence is not a closing declaration");
    }
}
