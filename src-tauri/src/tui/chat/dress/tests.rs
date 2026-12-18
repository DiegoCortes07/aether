use super::*;

fn whole(text: &str) -> String { dress(text, Part::WHOLE).into_owned() }

/// `text` without the marks and the blank rows `dress` may add: its words, in their order.
fn bare(text: &str) -> String { text.replace("**", "").replace('`', "").split_whitespace().collect::<Vec<_>>().join(" ") }

#[test]
fn an_answer_with_detail_opens_with_its_conclusion_in_bold() {
    let cases = [
        // The very answers of 2026-12-15 that were all grey.
        ("Claro. Esto es, textual, lo que me dijiste:\n\n> «haz lo recomendado»", "**Claro. Esto es, textual, lo que me dijiste:**\n\n> «haz lo recomendado»"),
        ("Hecho. Creé el worktree «visual» y lancé Codex.\n\n- **Carpeta:** aquí", "**Hecho. Creé el worktree «visual» y lancé Codex.**\n\n- **Carpeta:** aquí"),
        // A first sentence that goes on is marked up to its colon.
        (&format!("Entendido, te lo repito tal cual: {}.\n\nPásame las tareas.", "cada agente sigue por su cuenta ".repeat(8).trim()),
            &format!("**Entendido, te lo repito tal cual:** {}.\n\nPásame las tareas.", "cada agente sigue por su cuenta ".repeat(8).trim())),
        // One paragraph, long enough to have detail in it. «1.902» and «p. ej.» end no sentence.
        (&format!("Van bien las 1.902 pruebas, p. ej. las del chat. {}", "Sigue la revisión del resto. ".repeat(7).trim()),
            &format!("**Van bien las 1.902 pruebas, p. ej. las del chat.** {}", "Sigue la revisión del resto. ".repeat(7).trim())),
    ];
    for (text, dressed) in cases { assert_eq!(whole(text), dressed); }
}

#[test]
fn a_greeting_a_question_and_a_conclusion_already_marked_stay_as_they_came() {
    for text in [
        "Hola Diego, ¿en qué te ayudo?",
        "De nada. Aquí sigo cuando quieras.",
        "¿Quieres que siga con la integración de la rama?\n\nFalta una prueba.",
        "Diego, **Claude sigue trabajando.** Va bien.\n\nFalta el chat.",
        "## Resultado\nTodo en verde.",
        "Un asterisco suelto ** y nada más que decir.\n\nFin.",
    ] { assert_eq!(whole(text), text); }
}

#[test]
fn labels_are_bold_in_lists_and_paragraphs_and_sentences_are_not() {
    let text = "## Estado\n- Carpeta: la de siempre\n- Chat más limpio. Más aire entre respuestas\n- claude · visual: detenido\n1. Riesgo: ninguno\n- sin regresiones en el radar\n- a las 10:30 termina\n\nSiguiente paso: integrar la rama.\n\nEsto no es una etiqueta corta: es una frase.\n\nRendimiento · Codex\nMidiendo.\n\nPendiente:\n- nada";
    assert_eq!(whole(text), "## Estado\n- **Carpeta:** la de siempre\n- **Chat más limpio.** Más aire entre respuestas\n- **claude** · visual: detenido\n1. **Riesgo:** ninguno\n- sin regresiones en el radar\n- a las 10:30 termina\n\n**Siguiente paso:** integrar la rama.\n\nEsto no es una etiqueta corta: es una frase.\n\n**Rendimiento · Codex**\nMidiendo.\n\n**Pendiente:**\n- nada");
}

#[test]
fn names_of_code_are_chips_and_words_are_not() {
    for code in [
        r"C:\Users\diego\Aether", "chat.rs", "src-tauri/src/tui/chat.rs:120", "src/tui/", "./docs", "aether/visual-9d9bc1", "feat/riel", "package.json", "--no-verify",
        "/model", "say_text", "theme::MUTED", "dress()", "CARGO_TARGET_DIR", "ce24c95", ".aether/project.json",
    ] {
        assert_eq!(whole(&format!("## T\nmira {code}, luego ({code}).")), format!("## T\nmira `{code}`, luego (`{code}`)."), "{code}");
    }
    let prose = "## T\ny/o 24/7 12/15/2026 1.902 +377 cliente/servidor Node.js OpenCode gpt-6.3-astra https://example.com/a/b.md v0.1.0 1234567 [manual](docs/a.md) etc.";
    assert_eq!(whole(prose), prose);
    let marked = "## T\nya `chat.rs` y `a b.rs c` o un ` suelto en chat.rs";
    assert_eq!(whole(marked), marked, "a lone backtick: the line is left alone");
    assert_eq!(whole("## T\n**theme.rs** y `cargo test --lib` de theme.rs"), "## T\n**`theme.rs`** y `cargo test --lib` de `theme.rs`");
}

#[test]
fn parts_are_set_apart_by_one_blank_row_and_a_wall_of_text_is_cut_into_paragraphs() {
    assert_eq!(whole("## A\nuna frase que presenta con calma la lista que sigue aquí\n- uno\n  sigue uno\n- dos\nY el cierre.\n\n\n\n## B\nfin\n## C"),
        "## A\nuna frase que presenta con calma la lista que sigue aquí\n\n- uno\n  sigue uno\n- dos\n\nY el cierre.\n\n## B\nfin\n\n## C");
    let wall = "Esta frase cuenta una parte del trabajo que se hizo hoy. ".repeat(24);
    let cut = whole(wall.trim());
    let parts: Vec<&str> = cut.split("\n\n").collect();
    assert_eq!(parts.len(), 3, "{cut}");
    assert!(parts.iter().all(|part| (WALL_REST..WALL_CHARS + 60).contains(&chars(part)) && part.ends_with('.')), "{cut}");
    assert_eq!(bare(&cut), bare(&wall));
    let paragraph = wall[..580].to_owned();
    assert!(!whole(&paragraph).contains("\n\n"), "an ordinary paragraph stays whole");
}

/// A mark of `dress` never leaves another one open, which would show it raw.
#[test]
fn marks_the_model_wrote_are_never_cut_in_two() {
    let strong = format!("Primero va el contexto del trabajo. **{}** Y aquí sigue el resto. {}", "Una frase fuerte que sigue y sigue sin parar. ".repeat(12).trim(), "Otra frase más para el final. ".repeat(12).trim());
    let dressed = whole(&format!("## T\n{strong}"));
    assert!(dressed.matches("\n\n").count() >= 1 && dressed.split("\n\n").all(|part| part.matches("**").count() % 2 == 0), "{dressed}");
    let coded = format!("Cambia la opción grande y `clave: valor` {}.\n\nFin.", "con mucho más texto detrás ".repeat(6).trim());
    assert_eq!(whole(&coded), coded, "a colon inside code is not where a conclusion ends");
    assert_eq!(whole("Así queda la tabla\n| A | B |\n|---|---|\n| a.rs | Nota: b |"), "**Así queda la tabla**\n| A | B |\n|---|---|\n| a.rs | Nota: b |");
}

#[test]
fn code_tables_quotes_sources_and_approvals_are_never_touched() {
    for text in [
        "```text\nCarpeta: chat.rs\n\n\n- Riesgo: ninguno\n```",
        "| Archivo | Nota |\n|---|---|\n| chat.rs | Riesgo: bajo |",
        "> Nota: mira chat.rs",
        "### Fuentes consultadas (este turno)\n- Engram: say_text\n\n\n- Radar: chat.rs",
        "Para esto necesito tu OK: voy a borrar C:\\work\\viejo y chat.rs. No se puede deshacer.\n\n\n- Riesgo: alto",
        "⚠ Esto es peligroso (borra archivos): voy a ejecutar rm -r src/tui/. Para autorizarlo escribe exactamente AUTORIZO PELIGRO; o «no» para cancelar.",
        "Esto es peligroso (borra archivos). Para autorizarlo escribe exactamente AUTORIZO PELIGRO; o «no» para cancelar.\n\n- Riesgo: alto",
    ] { assert_eq!(whole(text), text); }
}

/// What a piece of an answer looks like depends on nothing but the piece: the draft, drawn block by block, is the answer.
#[test]
fn an_answer_dressed_block_by_block_is_the_answer_dressed_whole_and_keeps_every_word() {
    let text = format!("Va bien y no necesita nada de ti. Queda una prueba en chat.rs.\n\n\nRiesgos:\n- Carpeta: C:\\w\n- dos\nCierre de la lista.\n\n{}\n\n```rust\nlet a_b = 1;\n\n\nlet c = 2;\n```\n\nMi recomendación: esperar.\n\n### Fuentes consultadas (este turno)\n- Git: log",
        "El detalle de lo que pasó se cuenta aquí con sus cifras. ".repeat(14).trim());
    let dressed = whole(&text);
    assert_eq!(bare(&dressed), bare(&text));
    assert_eq!(whole(&text), dressed, "the same every time");
    let mut pieces = String::new();
    let mut rest = text.as_str();
    while let Some(cut) = super::super::safe_draft_split(&rest[..rest.len().min(rest.find("\n\n").map_or(rest.len(), |at| at + 2))]) {
        pieces.push_str(&dress(&rest[..cut - 1], Part { opens: pieces.is_empty(), goes_on: true }));
        pieces.push('\n');
        rest = &rest[cut..];
        while let Some(more) = rest.strip_prefix('\n') { rest = more; }
        if rest.starts_with("```") { break; }
    }
    pieces.push_str(&dress(rest, Part { opens: false, goes_on: false }));
    assert_eq!(pieces, dressed);
}

// ---- On the screen ----------------------------------------------------------------------------------------------

use super::super::{rows, Entry, Log, INLINE_CODE, STRONG};
use crate::aether::AetherEvent;
use ratatui::text::Line;

fn drawn(text: &str, is_final: bool) -> Vec<Line<'static>> {
    let mut log = Log::default();
    log.apply(&AetherEvent::Say { text: text.into(), is_final });
    rows(&log, 90, 200)
}

/// What the user asked for on 2026-12-15: the chat looks the same whichever model answers. The same answer as Codex marks
/// it and as a model that marks nothing sends it: one drawing, colour by colour and row by row.
#[test]
fn the_answer_of_a_model_that_marks_nothing_is_drawn_as_the_one_of_a_model_that_marks_it_all() {
    let marked = "**Las dos misiones siguen trabajando y ninguna te necesita.** La del chat va más avanzada.\n\n**Rendimiento · Codex**\nEstá midiendo `src/tui/panel.rs` en la rama `aether/rendimiento-a1b2c3`.\n\n- **Carpeta:** `C:\\work\\chat`\n- **Pendiente.** Falta la última prueba\n\n**Mi recomendación:** dejarlas terminar.";
    let bare = "Las dos misiones siguen trabajando y ninguna te necesita. La del chat va más avanzada.\n\nRendimiento · Codex\nEstá midiendo src/tui/panel.rs en la rama aether/rendimiento-a1b2c3.\n- Carpeta: C:\\work\\chat\n- Pendiente. Falta la última prueba\nMi recomendación: dejarlas terminar.";
    let lines = drawn(bare, true);
    assert_eq!(lines, drawn(marked, true));
    let of = |colour| lines.iter().flat_map(|line| &line.spans).filter(|span| span.style.fg == Some(colour)).map(|span| span.content.to_string()).collect::<Vec<_>>();
    assert_eq!(of(STRONG), ["Las dos misiones siguen trabajando y ninguna te necesita.", "Rendimiento · Codex", "Carpeta:", "Pendiente.", "Mi recomendación:"]);
    assert_eq!(of(INLINE_CODE), ["src/tui/panel.rs", "aether/rendimiento-a1b2c3", "C:\\work\\chat"]);
    assert_eq!(drawn(bare, false).len(), lines.len(), "a step on the way takes the same rows");
}

#[test]
fn the_look_is_only_drawn_and_the_text_the_log_keeps_is_the_one_that_came() {
    let text = "Va bien y no te necesita. Cambia chat.rs.\n- Carpeta: C:\\w\n\n\nFin.";
    let mut log = Log::default();
    log.apply(&AetherEvent::Say { text: text.into(), is_final: true });
    assert_eq!(log.replies(), [text]);
    assert!(matches!(log.entries().last(), Some(Entry::Aether { text: kept, is_final: true }) if kept == text));
}

/// Nothing moves or changes colour when the answer takes the place of its draft, however the draft was cut.
#[test]
fn a_bare_draft_ends_as_the_answer_it_becomes() {
    let text = format!("Va bien y no te necesita. Queda chat.rs por cerrar.\n\nRiesgos:\n- Carpeta: C:\\w\n- otra\nCierre.\n\n{}\n\n## Detalle\nCódigo: ninguno.", "Se cuenta aquí lo que pasó con sus cifras. ".repeat(18).trim());
    for size in [1, 7, 64] {
        let mut log = Log::default();
        let all: Vec<char> = text.chars().collect();
        for piece in all.chunks(size) {
            log.apply(&AetherEvent::SayDelta { text: piece.iter().collect() });
            assert!(rows(&log, 50, 200).iter().all(|line| line.width() <= 50));
        }
        let mut draft = rows(&log, 50, 200);
        assert_eq!(draft.last_mut().and_then(|line| line.spans.pop()).map(|cursor| cursor.content.to_string()).as_deref(), Some("▌"));
        log.apply(&AetherEvent::Say { text: text.clone(), is_final: false });
        let plain = |lines: &[Line]| lines.iter().map(|line| line.to_string()).collect::<Vec<_>>();
        assert_eq!(plain(&draft), plain(&rows(&log, 50, 200)), "by {size}");
    }
}

/// chat-mejoras S3: one blank row between a block of code and what a model wrote glued to it, above and below; nothing
/// inside the fences changes, and a block that already had its rows gets no second one.
#[test]
fn a_block_of_code_stands_one_row_apart_from_what_is_glued_to_it() {
    let glued = "Con la prueba:\n```bash\ncargo test\n\n\nls\n```\n- uno\n- dos";
    assert_eq!(whole(glued), "Con la prueba:\n\n```bash\ncargo test\n\n\nls\n```\n\n- uno\n- dos");
    let apart = "Con la prueba:\n\n```bash\ncargo test\n```\n\nListo.";
    assert_eq!(whole(apart), apart);
    // Two blocks in a row, and one that opens the answer: no row before the first line.
    assert_eq!(whole("```\na\n```\n```\nb\n```"), "```\na\n```\n\n```\nb\n```");
}
