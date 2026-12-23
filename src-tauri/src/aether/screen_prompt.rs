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
/// Words a question to the user is drawn with (lowercase, without spaces).
const ASKS: [&str; 14] = ["doyouwanttoproceed", "doyouwanttomakethisedit", "doyouwanttocreate", "doyouwanttoallow", "doyouwanttorun", "yes,itrustthisfolder", "isthisaprojectyoucreatedoroneyoutrust",
    // Codex's.
    "wouldyouliketorunthefollowingcommand", "wouldyouliketomakethefollowingedits", "wouldyouliketograntthesepermissions", "doyouwanttoapprovenetworkaccess",
    "hooksneedreview", "hooksareneworchanged.", "hookisneworchanged."];
/// The options a permission prompt offers, any of which marks it as one.
const OPTIONS: [&str; 6] = ["yes,anddon'taskagain", "no,andtellclaude", "yes,allow", "entertoconfirm", "trustallandcontinue", "continuewithouttrusting"];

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
    let at = tail.iter().rposition(|l| { let f = flat(l); ASKS.iter().any(|a| f.contains(a)) })?;
    let options = tail[at..].iter().any(|l| { let f = flat(l); OPTIONS.iter().any(|o| f.contains(o)) || f.contains("yes") });
    if !options { return None; }
    let from = at.saturating_sub(3);
    let text: Vec<String> = tail[from..=at].iter().map(|l| l.trim().to_owned()).filter(|l| !l.is_empty() && !l.chars().all(|c| matches!(c, '─' | '│' | '╭' | '╮' | '╰' | '╯' | ' '))).collect();
    Some(crate::assistant::clean(&text.join(" · "), 240))
}

/// Words other agents draw an approval with (S10: Gentle Shell and Antigravity do not use Claude Code's dialog).
const APPROVAL: [&str; 6] = ["requiresapproval", "needsyourapproval", "waitingforapproval", "approvalrequired", "[y/n]", "(y/n)"];

/// The longest row of options, without its spaces: the prose of an agent also speaks of what it allows and rejects.
const OPTION_CHARS: usize = 48;

/// An approval drawn another way: one of [`APPROVAL`], or an «allow» option next to a «deny» or «reject» one.
fn approval(tail: &[String]) -> Option<String> {
    let flats: Vec<String> = tail.iter().map(|l| flat(l)).collect();
    let option = |f: &String, words: [&str; 2]| f.chars().count() <= OPTION_CHARS && words.iter().any(|w| f.contains(w));
    let at = flats.iter().rposition(|f| APPROVAL.iter().any(|a| f.contains(a)))
        .or_else(|| {
            let deny = flats.iter().rposition(|f| option(f, ["deny", "reject"]))?;
            flats[..=deny].iter().rposition(|f| option(f, ["allow", "approve"])).filter(|a| deny - a <= 4)
        })?;
    let from = at.saturating_sub(2);
    let text: Vec<String> = tail[from..(at + 2).min(tail.len())].iter().map(|l| l.trim().to_owned()).filter(|l| !l.is_empty()).collect();
    Some(crate::assistant::clean(&text.join(" · "), 240))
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
}
