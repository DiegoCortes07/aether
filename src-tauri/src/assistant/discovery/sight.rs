//! Which models a source says can see images (docs/aether-images.md, «Which models see»). Read from the same document as the
//! model list, in a pass of its own: what a source does not say stays unsaid, it is never guessed from a name.
use super::{safe_id, MAX_MODELS};
use serde_json::Value;
use std::collections::BTreeMap;

/// Model id → whether the source says it takes images. A model the source says nothing about is absent.
pub(crate) type Sights = BTreeMap<String, bool>;

/// Whether `list` (a modality or capability list) names images.
fn names_images(list: &Value) -> Option<bool> {
    let list = list.as_array()?;
    Some(list.iter().filter_map(Value::as_str).any(|m| matches!(m.to_ascii_lowercase().as_str(), "image" | "images" | "vision")))
}

fn flag(value: &Value) -> Option<bool> { value.as_bool().or_else(|| value["supported"].as_bool()) }

/// What one model entry says, in any of the shapes the catalogs use: a list of input modalities (Codex, OpenRouter, OpenCode),
/// a capability flag (Claude Code, Anthropic, Kimi) or a capability list (Ollama).
pub(super) fn declared(model: &Value) -> Option<bool> {
    let (caps, arch) = (&model["capabilities"], &model["architecture"]);
    [&model["input_modalities"], &arch["input_modalities"], &model["modalities"]["input"], &caps["input"], caps].into_iter().find_map(names_images)
        .or_else(|| [&caps["mm_images"], &caps["image_input"], &caps["vision"], &model["supports_image_in"], &model["supports_vision"], &model["vision"]]
            .into_iter().find_map(flag))
        // OpenRouter's older field: `text+image->text`.
        .or_else(|| arch["modality"].as_str().and_then(|m| m.split("->").next()).map(|input| input.split('+').any(|m| m == "image")))
}

/// The models of a catalog document: the list wherever its source keeps it, each model by the id AETHER passes to it.
pub(super) fn of_document(doc: &Value) -> Sights {
    let rows = [&doc["models"], &doc["data"], &doc["catalog"]["config"]["models"]].into_iter().find_map(Value::as_array);
    rows.into_iter().flatten().take(MAX_MODELS).filter_map(|model| {
        let id = model["slug"].as_str().or_else(|| model["id"].as_str())?;
        let id = id.strip_prefix("models/").unwrap_or(id);
        // OpenCode names a model by its provider and its id, as `opencode models` prints it.
        let id = model["providerID"].as_str().map_or_else(|| id.to_owned(), |provider| format!("{provider}/{id}"));
        safe_id(&id).then_some((id, declared(model)?))
    }).collect()
}

/// `gentle-shell -- --list-models`: the sixth column, `images`, says `yes` or `no`.
pub(super) fn of_gentle_shell(text: &str) -> Sights {
    text.lines().filter_map(|line| {
        let cols: Vec<&str> = line.split_whitespace().collect();
        let [provider, model, _, _, _, images, ..] = cols.as_slice() else { return None };
        let sees = match *images { "yes" => true, "no" => false, _ => return None };
        let id = format!("{provider}/{model}");
        safe_id(&id).then_some((id, sees))
    }).collect()
}

/// A saved copy is untrusted input: the same limits as on first discovery.
pub(super) fn checked(saved: Sights) -> Sights {
    saved.into_iter().filter(|(id, _)| safe_id(id)).take(MAX_MODELS).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_catalog_shape_says_which_models_take_images_and_silence_stays_silence() {
        for (what, model, expected) in [
            ("codex", json!({"input_modalities": ["text", "image"]}), Some(true)),
            ("codex text only", json!({"input_modalities": ["text"]}), Some(false)),
            ("opencode", json!({"capabilities": {"tools": true, "input": ["text", "image", "pdf"], "output": ["text"]}}), Some(true)),
            ("opencode text only", json!({"capabilities": {"tools": true, "input": ["text"], "output": ["text", "image"]}}), Some(false)),
            ("claude code", json!({"capabilities": {"mm_images": true, "mm_pdf": true}}), Some(true)),
            ("anthropic api", json!({"capabilities": {"image_input": {"supported": false}}}), Some(false)),
            ("openrouter", json!({"architecture": {"input_modalities": ["text", "image"]}}), Some(true)),
            ("openrouter, older", json!({"architecture": {"modality": "text->text+image"}}), Some(false)),
            ("kimi", json!({"supports_image_in": true}), Some(true)),
            ("ollama", json!({"capabilities": ["completion", "vision"]}), Some(true)),
            ("ollama text only", json!({"capabilities": ["completion", "tools"]}), Some(false)),
            ("nothing said", json!({"name": "GPT Vision Image Ultra"}), None),
            ("no capability about images", json!({"capabilities": {"effort": {"supported": true}}}), None),
        ] {
            assert_eq!(declared(&model), expected, "{what}");
        }
    }

    #[test]
    fn a_document_is_read_wherever_its_source_keeps_the_list_and_unsafe_ids_are_left_out() {
        let sights = |doc: Value| of_document(&doc).into_iter().collect::<Vec<_>>();
        let sees = json!({"input": ["text", "image"]});
        assert_eq!(sights(json!({"models": [{"slug": "gpt-7", "input_modalities": ["image"]}, {"slug": "gpt-8"}]})), [("gpt-7".to_owned(), true)]);
        assert_eq!(sights(json!({"catalog": {"config": {"models": [{"id": "claude-x", "capabilities": {"mm_images": false}}]}}})), [("claude-x".to_owned(), false)]);
        assert_eq!(sights(json!({"data": [{"id": "kimi-k3", "providerID": "opencode-go", "capabilities": sees}, {"id": "a b", "providerID": "x", "capabilities": sees}]})),
            [("opencode-go/kimi-k3".to_owned(), true)]);
        assert_eq!(sights(json!({"data": [{"id": "models/gemini-4", "supports_vision": true}]})), [("gemini-4".to_owned(), true)]);
        assert!(sights(json!({"other": []})).is_empty());
    }

    #[test]
    fn gentle_shell_has_a_column_for_it() {
        let text = "provider model context max-out thinking images\nanthropic claude-x 200K 64K yes yes\nzai glm-5 128K 8K yes no\nshort row\n";
        assert_eq!(of_gentle_shell(text).into_iter().collect::<Vec<_>>(), [("anthropic/claude-x".to_owned(), true), ("zai/glm-5".to_owned(), false)]);
    }
}
