//! Parsing and wording of the conversation commands (aether-tui-terminal-manager S12).
use super::*;

#[test]
fn each_command_takes_exactly_its_arguments_and_refuses_the_rest_with_its_usage() {
    assert_eq!(Conv::parse("reset", "  "), Some(Ok(Conv::Reset)));
    assert_eq!(Conv::parse("reset", "ya"), Some(Err(usage_note("reset"))));
    assert_eq!(Conv::parse("resume", ""), Some(Ok(Conv::Resume(None))));
    assert_eq!(Conv::parse("resume", " 2 "), Some(Ok(Conv::Resume(Some("2".into())))));
    assert_eq!(Conv::parse("resume", "tui-1a2b3c4d"), Some(Ok(Conv::Resume(Some("tui-1a2b3c4d".into())))));
    assert_eq!(Conv::parse("resume", "dos palabras"), Some(Err(usage_note("resume"))));
    assert_eq!(Conv::parse("rename", "  Arreglar el login "), Some(Ok(Conv::Rename("Arreglar el login".into()))));
    assert_eq!(Conv::parse("rename", ""), Some(Err(usage_note("rename"))));
    assert_eq!(Conv::parse("agents", ""), None, "not a conversation command");
    assert_eq!(usage_note("resume"), "Uso: /resume [n|id] — lista las conversaciones guardadas o vuelve a una.");
}

#[test]
fn the_undo_note_says_which_message_went_and_how_much_of_the_answer() {
    let t = |role: &str, text: &str| crate::persistence::AetherTurn { id: 1, ts: 1, role: role.into(), text: text.into() };
    assert_eq!(undone_note(&[t("user", "hola")], true), "Deshecho: borré tu mensaje «hola», que no tenía respuesta, de esta conversación.");
    assert_eq!(undone_note(&[t("user", "hola\nmundo"), t("aether", "nota"), t("aether", "final")], false),
        "Deshecho: borré tu mensaje «hola mundo» y las 2 líneas de AETHER que lo siguieron de esta conversación (no estaba en pantalla).");
    assert_eq!(Conv::parse("undo", ""), Some(Ok(Conv::Undo)));
    assert_eq!(Conv::parse("undo", "todo"), Some(Err(usage_note("undo"))));
}

#[test]
fn copy_export_and_the_bare_commands_parse_their_arguments() {
    assert_eq!(Conv::parse("copy", ""), Some(Ok(Conv::Copy(CopyWhat::Reply(1)))));
    assert_eq!(Conv::parse("copy", "3"), Some(Ok(Conv::Copy(CopyWhat::Reply(3)))));
    for code in ["código", "codigo", "CÓDIGO"] {
        assert_eq!(Conv::parse("copy", code), Some(Ok(Conv::Copy(CopyWhat::Code))), "{code}");
    }
    for wrong in ["0", "-1", "todo"] {
        assert_eq!(Conv::parse("copy", wrong), Some(Err(usage_note("copy"))), "{wrong}");
    }
    assert_eq!(Conv::parse("export", ""), Some(Ok(Conv::Export(None))));
    assert_eq!(Conv::parse("export", "\"mis notas.md\""), Some(Ok(Conv::Export(Some("mis notas.md".into())))), "quotes allow spaces");
    assert_eq!(Conv::parse("export", "C:\\tmp\\x.md"), Some(Ok(Conv::Export(Some("C:\\tmp\\x.md".into())))));
    assert_eq!(Conv::parse("export", "\"\""), Some(Err(usage_note("export"))));
    for (word, command) in [("compact", Conv::Compact), ("retry", Conv::Retry), ("context", Conv::Context)] {
        assert_eq!(Conv::parse(word, ""), Some(Ok(command)));
        assert_eq!(Conv::parse(word, "algo"), Some(Err(usage_note(word))));
    }
}

#[test]
fn the_last_code_block_is_taken_with_or_without_a_language_and_an_open_fence_runs_to_the_end() {
    assert_eq!(last_code_block("a\n```rust\nlet x = 1;\n```\nb\n```\nuno\ndos\n```\nfin"), Some("uno\ndos".into()));
    assert_eq!(last_code_block("mira:\n  ```sh\ncargo test\n"), Some("cargo test".into()), "an open fence runs to the end");
    assert_eq!(last_code_block("```\nbueno\n```\n```\n\n```"), Some("bueno".into()), "an empty block is skipped");
    assert_eq!(last_code_block("sin código `inline`"), None);
    // The cases of the extractor `y`/`Y` had before it moved here (terminal-manager S5, 614924f).
    let reply = "Primero:\n```rust\nfn uno() {}\n```\nY luego:\n```\nlet dos = 2;\n  sangrado\n```\nfin";
    assert_eq!(last_code_block(reply).as_deref(), Some("let dos = 2;\n  sangrado"), "the last one, its own indent kept");
    assert_eq!(last_code_block("```sh\nls -la\n```").as_deref(), Some("ls -la"));
    // A fence inside a list: the content loses the indent the fence had, no more.
    assert_eq!(last_code_block("1. Ejecuta:\n   ```\n   cargo test\n     --lib\n   ```").as_deref(), Some("cargo test\n  --lib"));
    // A fence with a language inside a block is content; only backticks alone close it.
    assert_eq!(last_code_block("````\n```rust\n````").as_deref(), Some("```rust"));
    assert_eq!(last_code_block("```\nabierto\nsigue").as_deref(), Some("abierto\nsigue"));
    assert_eq!(last_code_block("```\nbueno\n```\n```\n   \n```").as_deref(), Some("bueno"));
    assert_eq!(last_code_block("```\n```"), None);
}

#[test]
fn the_cost_text_says_one_call_and_a_missing_quota_as_missing() {
    let spend = [("deepseek-flash".to_owned(), crate::assistant_deepseek::AetherSpend { calls: 1, input: 10, output: 2, cache_hit: 0, est_usd: 0.000_005 })];
    let (_, body) = cost_text(&spend, &[], "Proveedor: deepseek · modelo: deepseek-flash", None);
    let lines: Vec<&str> = body.lines().collect();
    assert_eq!(lines[1], "DeepSeek (coste estimado, todos sus modelos): 1 llamada · ≈ 0.0000 US$ como máximo (a precios de hora punta)");
    assert_eq!(lines[2], "  deepseek-flash: 1 llamada · ≈ 0.0000 US$ como máximo");
    assert_eq!(lines[4..], ["Responde ahora: deepseek · modelo: deepseek-flash", "Cuota: sin datos en este proceso."]);
    let (_, empty) = cost_text(&spend, &[], "x", Some("## Quota (header only)\n"));
    assert!(empty.ends_with("Cuota: sin datos en este proceso."), "a brief with no rows is no data: {empty}");
}

#[test]
fn the_cost_text_lists_each_model_under_the_total_and_no_model_without_calls() {
    use crate::assistant_deepseek::AetherSpend;
    let spend = [
        ("deepseek-flash".to_owned(), AetherSpend { calls: 2, input: 4_000, output: 600, cache_hit: 1_000, est_usd: 0.001_626 }),
        ("deepseek-v4-pro".to_owned(), AetherSpend { calls: 1, input: 1_000, output: 50, cache_hit: 800, est_usd: 0.000_497_2 }),
    ];
    let (_, body) = cost_text(&spend, &[], "x", None);
    assert_eq!(body.lines().skip(1).take(4).collect::<Vec<_>>(), [
        "DeepSeek (coste estimado, todos sus modelos): 3 llamadas · ≈ 0.0021 US$ como máximo (a precios de hora punta)",
        "  deepseek-flash: 2 llamadas · ≈ 0.0016 US$ como máximo",
        "  deepseek-v4-pro: 1 llamada · ≈ 0.0005 US$ como máximo",
        "Uso por proveedor: sin datos en este proceso.",
    ], "{body}");
    let (_, none) = cost_text(&[], &[], "x", None);
    assert_eq!(none.lines().nth(1), Some("DeepSeek: ninguna llamada en este proceso todavía."), "no rows, no zeros: {none}");
    assert!(!none.contains("deepseek-flash"), "{none}");
}

#[test]
fn the_list_numbers_the_conversations_newest_first_and_marks_the_current_one() {
    let c = |id: &str, title: &str, turns, current| Conversation { id: id.into(), title: title.into(), created_at: 1, updated_at: 1_763_374_800_000, turns, current };
    let (title, body) = list_text(&[c("tui-1a2b3c4d", "Arreglar el login", 1, true), c("tui", "¿cómo va el build?", 40, false)]);
    assert_eq!(title, "Conversaciones (2)");
    assert_eq!(body, "1. «Arreglar el login» · tui-1a2b3c4d · 2025-11-17 10:20 UTC · 1 turno · actual\n\
        2. «¿cómo va el build?» · tui · 2025-11-17 10:20 UTC · 40 turnos\n\
        /resume <n> o /resume <id> vuelve a una; /reset empieza otra; /rename <título> nombra la actual.");
    assert_eq!(list_text(&[]).1, "No hay conversaciones guardadas todavía. Escribe a AETHER, o /reset empieza una nueva.");
    assert_eq!(when(0), "sin fecha");
}

#[test]
fn the_cost_text_shows_what_other_providers_reported_and_says_missing_never_zero() {
    use crate::assistant::usage::{ProviderUsage, Usage, UsageTotals};
    let mut claude = UsageTotals::default();
    claude.add(&Usage { input: Some(1_200), output: Some(80), cache_read: Some(900), cache_write: Some(100), cache_miss: Some(300), elapsed_ms: Some(2_500) });
    let mut agy = UsageTotals::default();
    agy.add(&Usage { elapsed_ms: Some(1_000), ..Usage::default() });
    let others = [
        ProviderUsage { provider: "agy".into(), model: "gemini-flash".into(), totals: agy },
        ProviderUsage { provider: "claude".into(), model: "claude-sonnet-5-5".into(), totals: claude },
    ];
    let (_, body) = cost_text(&[], &others, "x", None);
    let lines: Vec<&str> = body.lines().collect();
    assert_eq!(lines[2], "AGY (gemini-flash): 1 llamada · entrada: sin datos · salida: sin datos · leídos de caché: sin datos · escritos en caché: sin datos · sin caché: sin datos · tiempo total: 1000 ms");
    assert_eq!(lines[3], "Claude (claude-sonnet-5-5): 1 llamada · entrada: 1200 · salida: 80 · leídos de caché: 900 · escritos en caché: 100 · sin caché: 300 · tiempo total: 2500 ms · tasa de caché: 75 % (1/1 pares válidos)");
}

#[test]
fn cost_discloses_per_field_coverage_missing_counts_overflow_and_paired_hit_rate() {
    use crate::assistant::usage::{ProviderUsage, Usage, UsageTotals};
    let mut t = UsageTotals::default();
    t.add(&Usage { input: Some(100), output: Some(u64::MAX), cache_read: Some(20), elapsed_ms: Some(500), ..Usage::default() });
    t.add(&Usage { output: Some(1), cache_read: Some(99), ..Usage::default() });
    let providers = [ProviderUsage { provider: "deepseek".into(), model: "deepseek-flash".into(), totals: t }];
    let (_, body) = cost_text(&[], &providers, "x", None);
    assert!(body.contains("DeepSeek (deepseek-flash): 2 llamadas · entrada: 100 (parcial: 1/2) · salida: desbordado · leídos de caché: 119 · escritos en caché: sin datos · sin caché: sin datos · tiempo total: 500 ms (parcial: 1/2) · tasa de caché: 20 % (1/2 pares válidos)"), "{body}");
}
