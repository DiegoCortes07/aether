//! Public chat seam: every directed provider change with a new SQLite connection.
use super::*;

mod live;

const ENGINES: [&str; 7] = ["openai", "claude", "anthropic-api", "openai-api", "agy", "opencode", "deepseek"];

fn select(assistant: &Assistant, id: &str, provider: Arc<dyn Provider>) {
    match id {
        "openai" => assistant.set_openai(provider),
        "claude" => assistant.set_claude(provider),
        "opencode" => assistant.set_opencode(provider),
        "deepseek" => assistant.set_deepseek(provider),
        "agy" => {} // the primary provider in this rig
        _ => assistant.set_api(crate::assistant::api::Engine::from_id(id).unwrap(), provider),
    }
    assistant.set_engine(id, false, crate::collector::now_ms()).unwrap();
}

#[test]
fn persistent_chat_switches_every_ordered_provider_pair_after_sqlite_reopen() {
    let file = std::env::temp_dir().join(format!("roundtrip-{}.sqlite", uuid::Uuid::new_v4()));
    let mut n = 0;
    let mut hops = std::collections::HashSet::new();
    let mut prior = None;
    let mut start = None;
    // Seven is prime. Each stride visits all vertices and returns to the first;
    // together the six cycles traverse all 42 directed edges without repetition.
    let ids = std::iter::once(0).chain((1..7).flat_map(|stride| (1..=7).map(move |i| stride * i % 7)));
    for i in ids {
        let id = ENGINES[i];
        let request = format!("Set the sample label for round {n}.");
        let answer = format!("Round {n} is recorded.");
        let response = serde_json::json!({"say":answer}).to_string();
        let r = rig_on(Arc::new(Memory::open(&file).unwrap()), &[&response], true);
        select(&r.aether.assistant, id, r.model.clone());
        let chat = r.aether.current_conversation().unwrap().id;
        assert_eq!(start.get_or_insert_with(|| chat.clone()), &chat);
        assert_eq!(r.aether.say(&request).unwrap().reply, answer, "{id}");
        let prompts = r.prompts();
        assert_eq!(prompts.len(), 1);
        let recent = prompts[0].split_once("<history>\n").unwrap().1.split_once("</history>").unwrap().0;
        if let Some(from) = prior {
            assert!(hops.insert((from, id)));
            let last = n - 1;
            let pair = format!("user: Set the sample label for round {last}.\naether: Round {last} is recorded.\n");
            assert!(recent.ends_with(&pair), "{from} -> {id}, round {n}");
            assert_eq!(recent.matches(&pair).count(), 1);
        }
        assert!(!recent.contains(&request));
        let rows = r.rows(&chat);
        assert_eq!(rows.len(), 2 * (n + 1));
        assert_eq!(rows[2*n..], [pair("user", &request), pair("aether", &answer)]);
        n += 1;
        prior = Some(id);
    }
    assert_eq!(hops.len(), 42);
    std::fs::remove_file(file).unwrap();
}
