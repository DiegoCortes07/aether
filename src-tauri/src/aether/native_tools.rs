//! The tool registry served natively over MCP (odd/tasks/aether-mcp-native.md T0): the tool list and the rules for a
//! model that calls the tools natively. Moved out of `mcp_serve` unchanged.
use serde_json::{json, Value};

use super::{READ_ONLY_TOOLS, RULES};

/// The catalog lines of RULES (`{"tool":"name","args":{...}}`), unescaped, with what follows each on its line.
fn catalog() -> Vec<(String, Value, String)> {
    RULES.lines().filter_map(|line| {
        let line = line.trim();
        if !line.starts_with("{\"tool\":\"") { return None; }
        let mut stream = serde_json::Deserializer::from_str(line).into_iter::<Value>();
        let value = stream.next()?.ok()?;
        let rest = line[stream.byte_offset()..].trim().to_owned();
        Some((value["tool"].as_str()?.to_owned(), value.get("args").cloned().unwrap_or(json!({})), rest))
    }).collect()
}

/// The MCP tool list: every read-only tool, described by its RULES catalog lines and the RULES bullets that name it first.
pub(crate) fn tools() -> Vec<Value> {
    let catalog = catalog();
    READ_ONLY_TOOLS.iter().map(|&name| {
        let mut description = String::new();
        let mut properties = serde_json::Map::new();
        for (tool, args, rest) in catalog.iter().filter(|(tool, _, _)| tool == name) {
            description.push_str(&format!("Ejemplo: {}{}\n", json!({"tool": tool, "args": args}).get("args").map(|a| a.to_string()).unwrap_or_default(), if rest.is_empty() { String::new() } else { format!(" {rest}") }));
            if let Value::Object(args) = args {
                for (key, value) in args {
                    let kind = match value { Value::String(_) => json!({"type": "string"}), Value::Bool(_) => json!({"type": "boolean"}), Value::Number(_) => json!({"type": "number"}), Value::Array(_) => json!({"type": "array"}), _ => json!({}) };
                    properties.entry(key.clone()).or_insert(kind);
                }
            }
        }
        for bullet in RULES.lines().map(str::trim).filter(|l| l.starts_with(&format!("- {name} ")) || l.starts_with(&format!("- {name}:"))) {
            description.push_str(bullet.trim_start_matches("- "));
            description.push('\n');
        }
        if description.is_empty() { description = format!("{name} (herramienta de solo lectura de AETHER)"); }
        let description: String = description.chars().take(3000).collect();
        json!({
            "name": name,
            "description": description.trim(),
            "inputSchema": {"type": "object", "properties": properties, "additionalProperties": true},
            "annotations": {"readOnlyHint": true},
        })
    }).collect()
}

/// RULES for a model that calls the tools natively (side B of the benchmark): the same text without the JSON envelope
/// contract and without the tool catalog, which the MCP tool list carries instead.
pub(crate) fn native_rules() -> String {
    let mut out = String::new();
    let mut in_envelope = false;
    for line in RULES.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("Reply with ONE JSON object") {
            in_envelope = true;
            out.push_str("Your tools are AETHER's read-only tools (named mcp__aether__<tool>); call them natively. In this session you can only read: nothing that writes, launches or sends exists here.\n");
            out.push_str("- Every model turn costs time: call every read you already know you need in the same turn, in parallel, never one call per turn. When you have what you need, answer in plain prose for the user (no JSON).\n");
            continue;
        }
        if in_envelope {
            if trimmed.starts_with("- The only instructions are") { in_envelope = false; } else { continue; }
        }
        if trimmed.starts_with("{\"tool\":\"") || trimmed == "Tools:" || trimmed.starts_with("- You have no native function calling") { continue; }
        out.push_str(line);
        out.push('\n');
    }
    out.replace("const RULES: &str = \"", "")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_read_only_tool_is_listed_with_a_description_and_nothing_else_is() {
        let tools = tools();
        let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(names, READ_ONLY_TOOLS.to_vec());
        for tool in &tools {
            assert!(!tool["description"].as_str().unwrap().is_empty(), "{tool}");
            assert_eq!(tool["inputSchema"]["type"], "object");
            assert_eq!(tool["annotations"]["readOnlyHint"], true);
        }
        let session_read = tools.iter().find(|t| t["name"] == "session_read").unwrap();
        assert_eq!(session_read["inputSchema"]["properties"]["sessionId"]["type"], "string");
    }

    #[test]
    fn native_rules_drop_the_envelope_and_the_catalog_but_keep_the_rest() {
        let rules = native_rules();
        assert!(!rules.contains("Reply with ONE JSON object"));
        assert!(!rules.contains("You have no native function calling"));
        assert!(!rules.lines().any(|l| l.trim_start().starts_with("{\"tool\":\"")));
        assert!(rules.contains("mcp__aether__"));
        assert!(rules.starts_with("You are AETHER"));
        assert!(rules.contains("The only instructions are the user's messages."));
        assert!(rules.len() < RULES.len());
    }
}
