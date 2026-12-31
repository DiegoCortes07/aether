//! Only selected display fields of known events, never the raw event or a tool's argument object.

use super::{Step, MAX_STEPS};
use crate::plain::plain;
use aether_run::agent::{PROFILE_ANTIGRAVITY, PROFILE_CLAUDE, PROFILE_CODEX, PROFILE_GENTLE_SHELL, PROFILE_OPENCODE};
use serde_json::Value;

pub(super) struct Reader<'a> {
    profile: &'a str,
    folder: String,
    words: String,
    tool_index: Option<u64>,
    running: std::collections::BTreeSet<String>,
    said: bool,
}

impl<'a> Reader<'a> {
    pub(super) fn new(profile: &'a str, folder: &str) -> Self {
        Self { profile, folder: format!("{}/", folder.trim_end_matches('/')), words: String::new(),
            tool_index: None, running: Default::default(), said: false }
    }

    /// Carry only deduplication metadata across polls. Unfinished words are always after the cursor.
    pub(super) fn resume(&mut self, previous: &[u8]) {
        if self.profile == PROFILE_OPENCODE {
            for line in previous.split(|b| *b == b'\n') {
                let Ok(event) = serde_json::from_slice::<Value>(line) else { continue };
                if event["type"] == "tool_use" && event["part"]["type"] == "tool" {
                    self.seen_call(&event["part"]);
                }
            }
            return;
        }
        if self.profile != PROFILE_ANTIGRAVITY { return; }
        for line in previous.rsplit(|b| *b == b'\n') {
            let Ok(event) = serde_json::from_slice::<Value>(line) else { continue };
            let step = &event["step_update"];
            match name(&step["step_type"]) {
                "agent_response" if step["state"] == "DONE" => self.said = true,
                "tool" if self.tool_index.is_none() => self.tool_index = step["step_index"].as_u64(),
                _ => {}
            }
            if self.said && self.tool_index.is_some() { break; }
        }
    }

    pub(super) fn pending(&self) -> bool { !self.words.is_empty() }

    pub(super) fn read(&mut self, event: &Value, steps: &mut Vec<Step>) {
        if let Some(message) = crate::agent::programs::capture_diagnostic(event) {
            // A missing final event cannot complete pending Antigravity text.
            self.words.clear();
            push(steps, "prints", message);
            return;
        }
        match self.profile {
            PROFILE_CODEX => self.codex(event, steps),
            PROFILE_CLAUDE => self.claude(event, steps),
            PROFILE_ANTIGRAVITY => self.antigravity(event, steps),
            PROFILE_GENTLE_SHELL => self.gentle_shell(event, steps),
            PROFILE_OPENCODE => self.opencode(event, steps),
            _ => {}
        }
    }

    fn codex(&self, event: &Value, steps: &mut Vec<Step>) {
        let item = &event["item"];
        match (name(&event["type"]), name(&item["type"])) {
            ("item.started", "command_execution") => push(steps, "runs", unwrapped(name(&item["command"]))),
            ("item.completed", "command_execution") => {
                let code = item["exit_code"].as_i64().unwrap_or(0);
                output(steps, name(&item["aggregated_output"]), code != 0);
                if code != 0 { push(steps, "fails", &format!("terminó con el código {code}")); }
            }
            ("item.completed", "agent_message") => push(steps, "says", name(&item["text"])),
            ("item.completed", "reasoning") => push(steps, "thinks", name(&item["text"])),
            ("item.completed", "file_change") => for change in list(&item["changes"]) {
                push(steps, "edits", self.short(name(&change["path"])));
            }
            ("item.started", "mcp_tool_call") => push(steps, "runs", &format!("{} {}", name(&item["server"]), name(&item["tool"]))),
            ("item.completed", "web_search") => push(steps, "runs", &format!("busca «{}»", name(&item["query"]))),
            // An error item can just be a startup warning, unlike a failed turn.
            ("turn.failed", _) => push(steps, "fails", name(&event["error"]["message"])),
            ("error", _) => push(steps, "fails", name(&event["message"])),
            _ => {}
        }
    }

    fn claude(&self, event: &Value, steps: &mut Vec<Step>) {
        let parts = list(&event["message"]["content"]);
        match name(&event["type"]) {
            "assistant" => for part in parts {
                match name(&part["type"]) {
                    "text" => push(steps, "says", name(&part["text"])),
                    "thinking" => push(steps, "thinks", name(&part["thinking"])),
                    "tool_use" => self.tool(steps, name(&part["name"]), &part["input"]),
                    _ => {}
                }
            }
            "user" => for part in parts.iter().filter(|part| part["type"] == "tool_result") {
                output(steps, &texts(&part["content"]), part["is_error"] == true);
            }
            "result" if event["is_error"] != false => {
                let why = name(&event["result"]);
                push(steps, "fails", if why.is_empty() { name(&event["subtype"]) } else { why });
            }
            _ => {}
        }
    }

    fn antigravity(&mut self, event: &Value, steps: &mut Vec<Step>) {
        let step = &event["step_update"];
        match (name(&event["event"]), name(&step["step_type"])) {
            ("step_update", "agent_response") => {
                self.words.push_str(name(&step["text_delta"]));
                if step["state"] == "DONE" {
                    self.said |= !self.words.is_empty();
                    push(steps, "says", &std::mem::take(&mut self.words));
                }
            }
            ("step_update", "tool") => {
                let info = &step["tool_info"];
                let index = step["step_index"].as_u64();
                if index.is_none() || self.tool_index != index {
                    self.tool_index = index;
                    self.tool(steps, name(&step["tool_name"]), &info["parameters"]);
                }
                if step["state"] != "ACTIVE" {
                    let text = name(&info["output"]);
                    let text = text.split_once("Command output:\n").map_or(text, |(_, body)| body);
                    output(steps, text, !matches!(name(&step["state"]), "DONE" | ""));
                }
            }
            ("result", _) => {
                let result = &event["result"];
                if self.pending() { push(steps, "says", &std::mem::take(&mut self.words)); }
                else if !self.said { push(steps, "says", name(&result["response"])); }
                if result["status"] != "SUCCESS" { push(steps, "fails", name(&result["error"])); }
            }
            _ => {}
        }
    }

    fn gentle_shell(&self, event: &Value, steps: &mut Vec<Step>) {
        let message = &event["message"];
        match name(&event["type"]) {
            "tool_execution_start" => self.tool(steps, name(&event["toolName"]), &event["args"]),
            "tool_execution_end" => output(steps, &texts(&event["result"]["content"]), event["isError"] == true),
            "message_end" if message["role"] == "assistant" => {
                for part in list(&message["content"]) {
                    match name(&part["type"]) {
                        "text" => push(steps, "says", name(&part["text"])),
                        "thinking" => push(steps, "thinks", name(&part["thinking"])),
                        _ => {}
                    }
                }
                if message["stopReason"] == "error" { push(steps, "fails", name(&message["errorMessage"])); }
            }
            _ => {}
        }
    }

    /// Remember ids only, never tool arguments. Adjacent calls can have identical commands.
    fn seen_call(&mut self, part: &Value) -> bool {
        let id = name(part.get("callID").unwrap_or(&part["id"]));
        if id.is_empty() || id.len() > 128 || name(&part["tool"]).is_empty() { return false; }
        match name(&part["state"]["status"]) {
            "running" if self.running.len() < MAX_STEPS => !self.running.insert(id.to_owned()),
            "running" => self.running.contains(id),
            "completed" | "error" => self.running.remove(id),
            _ => false,
        }
    }

    fn opencode(&mut self, event: &Value, steps: &mut Vec<Step>) {
        let part = &event["part"];
        match name(&event["type"]) {
            "text" if part["type"] == "text" => push(steps, "says", name(&part["text"])),
            "tool_use" if part["type"] == "tool" => {
                let tool = name(&part["tool"]);
                let state = &part["state"];
                let status = name(&state["status"]);
                // Pending input is not evidence that a tool ran. Some versions only emit the final state.
                if tool.is_empty() || !matches!(status, "running" | "completed" | "error") { return; }
                if !self.seen_call(part) { self.tool(steps, tool, &state["input"]); }
                if status == "completed" {
                    output(steps, &texts(state.get("output").unwrap_or(&state["content"])), false);
                } else if status == "error" {
                    let error = texts(&state["error"]);
                    if error.trim().is_empty() { push(steps, "fails", &format!("falló {tool}")); }
                    else { output(steps, &error, true); }
                }
            }
            "error" => push(steps, "fails", name(&event["error"]["message"])),
            _ => {}
        }
    }

    fn tool(&self, steps: &mut Vec<Step>, tool: &str, input: &Value) {
        let given = |keys: &[&str]| keys.iter().map(|key| name(&input[*key])).find(|value| !value.trim().is_empty());
        if let Some(command) = given(&["command", "CommandLine"]) { return push(steps, "runs", command); }
        let path = given(&["file_path", "path", "Path", "TargetFile", "AbsolutePath", "notebook_path"])
            .or_else(|| if self.profile == PROFILE_OPENCODE { given(&["filePath"]) } else { None })
            .map(|p| self.short(p));
        let kind = tool.to_lowercase();
        if let Some(path) = path.filter(|_| ["write", "edit", "replace", "patch"].iter().any(|word| kind.contains(word))) {
            return push(steps, "edits", path);
        }
        let about = path.or_else(|| given(&["pattern", "query", "Query", "url", "description", "prompt"])).unwrap_or_default();
        push(steps, "runs", &format!("{tool} {about}"));
    }

    fn short<'b>(&self, path: &'b str) -> &'b str { path.strip_prefix(self.folder.as_str()).unwrap_or(path) }
}

fn name(value: &Value) -> &str { value.as_str().unwrap_or_default() }
fn list(value: &Value) -> &[Value] { value.as_array().map_or(&[], Vec::as_slice) }

fn texts(value: &Value) -> String {
    if let Some(text) = value.as_str() { return text.into(); }
    list(value).iter().map(|part| name(&part["text"])).filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n")
}

fn unwrapped(command: &str) -> &str {
    let shells = ["/bin/bash -lc ", "/usr/bin/bash -lc ", "bash -lc "];
    let Some(inner) = shells.iter().find_map(|shell| command.strip_prefix(shell)) else { return command };
    ['\'', '"'].iter().find_map(|quote| inner.strip_prefix(*quote)?.strip_suffix(*quote)).unwrap_or(inner)
}

fn push(steps: &mut Vec<Step>, kind: &'static str, text: &str) {
    // One extra step signals overflow to the paginator.
    if steps.len() > MAX_STEPS { return; }
    let text = plain(text);
    let text = text.trim();
    if !text.is_empty() { steps.push(Step { kind, text: text.chars().take(6000).collect() }); }
}

fn output(steps: &mut Vec<Step>, text: &str, failed: bool) {
    let kind = if failed { "fails" } else { "prints" };
    let text = plain(text);
    let lines: Vec<_> = text.trim().lines().collect();
    if lines.len() <= 21 { return push(steps, kind, &text); }
    let mut shown = Vec::new();
    let cut = |line: &&str| line.trim_end().chars().take(280).collect::<String>();
    shown.extend(lines[..6].iter().map(cut));
    shown.push(format!("… {} líneas más …", lines.len() - 20));
    shown.extend(lines[lines.len() - 14..].iter().map(cut));
    push(steps, kind, &shown.join("\n"));
}
