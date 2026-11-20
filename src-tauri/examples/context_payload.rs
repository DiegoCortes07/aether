//! Offline fixture: no app, credential lookup, or transport is initialized.
use agent_radar_lib::{aether::build_prompt, assistant_deepseek::request_body};
use std::{hint::black_box, time::Instant};

fn prefix_bytes(a: &str, b: &str) -> usize {
    a.bytes().zip(b.bytes()).take_while(|(a, b)| a == b).count()
}

fn payload(world: &str, history: &[(String, String)], user: &str, results: &str) -> (String, String) {
    let prompt = build_prompt(world, history, user, results, false);
    let wire = request_body(&prompt).to_string();
    (prompt, wire)
}

fn main() {
    let workspace = "workspace=/sample/bluebird\npolicy=read-only demo\n";
    let world1 = format!("snapshotAt=1000 sessionId=sample-A\n{workspace}state=queued\n");
    let world10 = format!("snapshotAt=2000 sessionId=sample-B\n{workspace}state=waiting\n");
    let history: Vec<_> = (1..=9).flat_map(|turn| [
        ("user".into(), format!("Check build {turn} and keep the workspace read-only.")),
        ("aether".into(), format!("Checked build {turn}; no files changed. Próxima revisión pendiente.")),
    ]).collect();
    let log = format!("[1.1] terminal_tail -> build started\n{}build finished: error at étape 42 🧪\n",
        "[demo] compiling fixture module; état=ok\n".repeat(1_600));
    let fixtures = [
        ("turn1/initial", world1.as_str(), &[][..], "Check build 1 and keep the workspace read-only.", ""),
        ("turn10/initial", world10.as_str(), history.as_slice(), "What failed in build 10?", ""),
        ("turn10/tool", world10.as_str(), history.as_slice(), "What failed in build 10?", log.as_str()),
    ];
    println!("fixture,prompt_bytes,wire_bytes,prompt_chars,estimated_chars_div_4");
    let samples: Vec<_> = fixtures.iter().map(|&(name, world, history, user, results)| {
        let (prompt, wire) = payload(world, history, user, results);
        let chars = prompt.chars().count();
        println!("{name},{},{},{chars},{:.2}", prompt.len(), wire.len(), chars as f64 / 4.0);
        (prompt, wire)
    }).collect();
    println!("pair,common_prompt_prefix_bytes,common_wire_prefix_bytes");
    for (a, b) in [(0, 1), (1, 2)] {
        println!("{} vs {},{},{}", fixtures[a].0, fixtures[b].0,
            prefix_bytes(&samples[a].0, &samples[b].0), prefix_bytes(&samples[a].1, &samples[b].1));
    }
    const RUNS: u32 = 32;
    let elapsed = Instant::now();
    for _ in 0..RUNS {
        for &(_, world, history, user, results) in &fixtures {
            black_box(payload(black_box(world), history, user, results));
        }
    }
    println!("local_cpu_work_elapsed_ms_per_three_payloads (debug, {RUNS} batches): {:.3}",
        elapsed.elapsed().as_secs_f64() * 1_000.0 / f64::from(RUNS));
}
