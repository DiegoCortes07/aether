# Independent verification: incomplete
Baseline/HEAD: 05a3e0e4248fdd32987a2fe0637b54b2e8f8719a. Candidate: authorized dirty verifier-helper snapshot (794 files, 35,915,735 bytes), not a candidate commit. Full spec/log read. No runnable spec examples. No source/index edits, installs, credentials or provider calls.

## Blocker B1
src-tauri/src/aether.rs:457-464,1416: final-line-only readiness rejects an input editor followed by normal footer. Actual installed Pi FooterComponent.render(100), dependency stubs and synthetic empty session, emits cwd and stats/model; interactive-mode.js:713-729 orders editor before footer. Probe uses synthetic recognized editor glyph plus this actual footer and unchanged extracted readiness/question/tail functions. Candidate ready=false. Baseline exact visible-output prerequisite evaluates true on same input; full baseline launch NOT executed. This is module/renderer proof, NOT live ConPTY/provider acceptance proof.
Prefer verified launch-bound native input-ready signal if supported; none found in reviewed terminal protocol. Profile ACK proves binding, not readiness. Otherwise recognize provider-specific editor/screen structure and valid footer/cursor context, preserving all guards. Never accept an arbitrary earlier glyph from logs.

## Spec verdicts
S1 UNMET: B1. Bootstrap/permission helper negatives pass; live startup/acceptance unverified.
S2 UNMET (independent runtime proof unavailable): bounded/redacted 24 activities/six messages, 2000 chars; actor/session scope and unavailable placeholders present. Parent tests passed; own extra projection probe did not run. No additional proven defect.
S3 UNMET (live/visual proof unavailable): existing provider capture feeds projection; Codex extracts only cmd/command. Parent fixtures pass, not live child-observer/PNG proof.
S4 structurally MET, model behavior unverified: history user2000/assistant800/recent12; parent continuity test passes. Both rewritten RULES lines compared sentence-by-sentence (contract-delta.json): intended blanket-history distrust relaxation retains machine-data distrust and accepted-proposal/native-consent requirements. All old concrete-task/ask/wait/no-invention conditions remain; observed/recommended profile distinction added. No unintended lost qualifier/absolute rule found. Own boundary tests unrun.
S5 MET within inspected scope: unrelated hosted-detail changes preserved, guards retained, no owned scope creep found.

## Evidence
Node footer generation exit0. rustc readiness first exit1 (clean-env SDK library lookup); exactly one correction added installed SDK/MSVC native paths, compile exit0. readiness.exe --nocapture exit101: THREE tests, TWO pass/ONE fail. stdout/stderr preserved. Additional projection/prompt/tree generator exit1 (CRLF-sensitive terminator Error: const REDACTED:); follow-on rustc exit1 missing projection.rs; ZERO tests, NO retry.
Parent cargo --lib log inspected once: build succeeded, 3737 pass/51 fail/14 ignored, exit101. Compact causes retained for all51: AppData authorization/project-Git warmup/build-ID patterns, not observed readiness assertions. NOT classified preexisting without baseline execution. Parent npm735 pass/skipped12 is reported, not own execution.
UNRUN: independent projection/prompt/public-tree differential; baseline/candidate affected-failure cargo focused checks; live startup/visual tests. E.g. cargo test --offline --manifest-path src-tauri/Cargo.toml --lib aether::direct::tests::typed_safe_launch_uses_explicit_authorization_without_autonomy -- --exact remains unrun at baseline. Pure helpers touch no stored data; async audit invariants rely on parent evidence only.
Scratch: /tmp/tmp.IjtAZow9DI (Windows C:/Users/diego/AppData/Local/Temp/gpYKJqWE/gaY6D1cY/tmp.IjtAZow9DI). Parent removes; not deleted. Two long artifact-writing commands were truncated before execution and failed syntax; this short command only persists artifacts, not a probe retry.

## Probe source / regression
Executed source follows. For suite regression use its actual_default_footer_after_prompt_must_not_drop_task body in src-tauri/src/aether/direct/tests.rs, qualifying helpers with crate::aether and crate::terminal::protocol; S1. Writer should additionally feed same fixture through guarded async delivery. No tests written to source.

~~~rust
#![allow(dead_code)]
const MAX_TAIL_LINES:usize=400;
fn first_prompt_ready(lines: &[String]) -> bool {
    let Some(last) = lines.iter().rev().find(|line| !line.trim().is_empty()) else { return false };
    let last = last.trim();
    matches!(last, "❯" | "›" | ">")
        || matches!(last.to_ascii_lowercase().as_str(), "ready" | "claude ready" | "codex ready" | "gentle-shell ready")
}
fn looks_like_question(lines: &[String]) -> bool {
    let tail = lines.iter().rev().take(15).cloned().collect::<Vec<_>>().join("\n").to_lowercase();
    ["trust", "do you want", "(y/n)", "[y/n]", "allow ", "permission", "proceed?", "confiar", "¿continuar", "continue?", "press enter", "enter to confirm", "enter to select", "choose", "select ", "sign in", "log in", "login", "api key", "theme", "paste "].iter().any(|k| tail.contains(k))
}
pub fn strip_ansi(data: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(data);
    let mut lines = Vec::new();
    let mut line = String::new();
    let mut chars = text.chars().peekable();
    let break_line = |line: &mut String, lines: &mut Vec<String>| {
        lines.push(std::mem::take(line).trim_end().to_string());
    };
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => match chars.next() {
                Some('[') => {
                    let mut last = None;
                    for n in chars.by_ref() {
                        if ('\x40'..='\x7e').contains(&n) {
                            last = Some(n);
                            break;
                        }
                    }
                    if matches!(last, Some('H') | Some('f')) && !line.trim().is_empty() {
                        break_line(&mut line, &mut lines);
                    }
                }
                // OSC, DCS, SOS, PM, APC: skip until BEL or ESC \ (string terminator).
                Some(']') | Some('P') | Some('X') | Some('^') | Some('_') => {
                    while let Some(n) = chars.next() {
                        if n == '\x07' {
                            break;
                        }
                        if n == '\x1b' {
                            if chars.peek() == Some(&'\\') {
                                chars.next();
                            }
                            break;
                        }
                    }
                }
                // Charset selection and similar take one more character.
                Some('(') | Some(')') | Some('*') | Some('+') | Some('#') => {
                    chars.next();
                }
                _ => {}
            },
            '\n' => break_line(&mut line, &mut lines),
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    continue;
                }
                line.clear();
            }
            '\x08' => {
                line.pop();
            }
            '\t' => line.push('\t'),
            c if (c as u32) < 0x20 || c == '\x7f' => {}
            c => line.push(c),
        }
    }
    if !line.trim().is_empty() {
        lines.push(line.trim_end().to_string());
    }
    lines
}

/// The last `n` lines of plain text. Runs of blank lines (ConPTY repaints produce many)
/// collapse into one, and trailing blank lines are dropped.
pub fn tail_lines(data: &[u8], n: usize) -> Vec<String> {
    let mut lines = strip_ansi(data);
    lines.dedup_by(|a, b| a.is_empty() && b.is_empty());
    while lines.last().map_or(false, |l| l.is_empty()) {
        lines.pop();
    }
    let start = lines.len().saturating_sub(n.min(MAX_TAIL_LINES));
    lines.split_off(start)
}
#[test]fn empty_and_bootstrap_remain_closed(){for lines in [vec![],vec!["Startup is still in progress".into()],vec!["Packages loaded".into()]]{assert!(!first_prompt_ready(&lines));}}
#[test]fn recognized_prompt_and_permission_are_distinct(){for glyph in ["❯","›",">","ready","Claude ready"]{let lines=vec![glyph.into()];assert!(first_prompt_ready(&lines));assert!(!looks_like_question(&lines));}assert!(looks_like_question(&["Do you trust this folder?".into(),"❯".into()]));}
#[test]fn actual_default_footer_after_prompt_must_not_drop_task(){let tail=tail_lines(r####"❯
C:/work/project
0.0%/200k (auto)                                                                       fixture-model"####.as_bytes(),30);println!("real footer tail={tail:?}; candidate_ready={}",first_prompt_ready(&tail));assert!(tail.iter().any(|l|!l.trim().is_empty()),"baseline delivery prerequisite");assert!(first_prompt_ready(&tail),"S1: default provider footer follows an input-ready editor; terminal last line is not the input prompt");}

~~~

## Key Learnings
1. Profile binding/output silence are not input readiness.
2. Pi footer follows its editor.
3. Fixture rendering is not live acceptance proof.
4. Clean Windows linking needs explicit SDK library paths.

## Exact suite regression (S1; proposed, not written to source)
Target: src-tauri/src/aether/direct/tests.rs
~~~rust
#[test]
fn independent_provider_footer_does_not_drop_first_task() {
    let raw = format!("❯
C:/work/project
0.0%/200k (auto){}fixture-model", " ".repeat(71));
    let tail = crate::terminal::protocol::tail_lines(raw.as_bytes(), 30);
    assert!(crate::aether::first_prompt_ready(&tail), "ready editor must survive provider footer");
}
~~~

## Key Learnings
1. Profile binding and quiet output do not establish readiness.
2. Footer-aware positive readiness must not become arbitrary-glyph detection.
