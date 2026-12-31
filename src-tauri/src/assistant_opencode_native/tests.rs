//! The decoder fed frame by frame, and whole runs against a fake `opencode acp` whose frames copy OpenCode 2.5.1's.
use super::*;

#[test]
fn session_load_diagnostics_are_clear_and_never_echo_provider_ids_or_errors() {
    let diagnostic = load_fallback_diagnostic(true);
    assert_eq!(diagnostic, "AETHER OpenCode session/load was rejected; starting a fresh session");
    assert!(!diagnostic.contains("ses_saved") && !diagnostic.contains("provider detail"));
    assert_eq!(load_fallback_diagnostic(false), "AETHER OpenCode does not support session/load; starting a fresh session");
}
use crate::assistant::availability::tests::Tmp;
use crate::assistant_claude::tests::{assert_cli_env, cli_env_presence_js, in_synthetic_cli_parent};
use crate::aether::native_console::Access;

const SESSION: &str = "ses_new00001";
const SAVED: &str = "ses_saved001";
const MODEL: &str = "opencode-go/some-model";
const MINUTE: Duration = Duration::from_secs(60);

fn relay() -> Value { json!({"mcpServers": {"aether": {"command": "aether-tui", "args": ["--mcp-bridge", "--pipe", "label", "--token-file", "/private/aether-mcp-token-0123456789abcdef0123456789abcdef"]}}}) }
fn update(update: Value) -> Value { json!({"sessionId": SESSION, "update": update}) }
fn said(message: &str, text: &str) -> Value { update(json!({"sessionUpdate": "agent_message_chunk", "messageId": message, "content": {"type": "text", "text": text}})) }
fn called(id: &str, name: &str) -> Value { update(json!({"sessionUpdate": "tool_call", "toolCallId": id, "name": name, "title": name, "kind": "other", "status": "pending", "rawInput": {}})) }
fn finished(id: &str) -> Value { update(json!({"sessionUpdate": "tool_call_update", "toolCallId": id, "status": "completed", "title": "x"})) }
fn ended(reason: &str) -> Value { json!({"id": 9, "result": {"stopReason": reason, "usage": {"inputTokens": 60, "outputTokens": 3, "thoughtTokens": 7, "cachedReadTokens": 40, "totalTokens": 110}}}) }

/// Feeds `frames` to a fresh turn and ends it with `end`.
fn played(frames: &[Value], end: Value) -> Result<NativeAnswer, AssistantError> {
    let mut turn = Turn::new(SESSION, 4);
    for frame in frames { turn.update(frame, MINUTE)?; }
    turn.finish(&end, MODEL)
}

#[test]
fn the_isolated_config_leaves_only_aethers_tools_and_server() {
    let config = config(MODEL, "SYSTEM RULES");
    let rules = json!([{"action": "*", "resource": "*", "effect": "deny"}, {"action": "aether_*", "resource": "*", "effect": "allow"}]);
    assert_eq!(config["permissions"], rules);
    assert_eq!(config["agents"][AGENT_NAME]["permissions"], rules, "an agent's own rules win over the global ones");
    assert_eq!(config["agents"][BRIEF_AGENT_NAME]["permissions"], rules, "the brief observation agent is strictly read-only MCP");
    assert_eq!(config["agents"][BRIEF_AGENT_NAME]["system"], json!(brief_system_marked()));
    let console_cfg = config_for_console(MODEL, "SYSTEM RULES", true);
    assert_eq!(console_cfg["agents"][BRIEF_AGENT_NAME]["permissions"], rules, "brief agent never gains shell permission even in console config");
    assert_eq!(config["policies"], json!([
        {"action": "mcp.use", "resource": "*", "effect": "deny"}, {"action": "mcp.use", "resource": "aether", "effect": "allow"},
        {"action": "skill.use", "resource": "*", "effect": "deny"}, {"action": "plugin.use", "resource": "*", "effect": "deny"}]));
    assert_eq!((&config["default_agent"], &config["model"], &config["agents"][AGENT_NAME]["system"]), (&json!(AGENT_NAME), &json!(MODEL), &json!("SYSTEM RULES")));
    assert_eq!((&config["update"], &config["share"], &config["automations"]), (&json!("disable"), &json!("disabled"), &json!(false)));
    assert!(config.get("mcp").is_none() && !config.to_string().contains("turn-secret"), "the bridge handoff is provided per session, never persisted in provider config");
}

#[test]
fn only_the_providers_of_the_users_own_config_are_carried_over() {
    let tmp = Tmp::new();
    assert_eq!(own_providers(&tmp.0), None, "no config");
    std::fs::write(tmp.0.join("opencode.json"), r#"{"mcp": {"servers": {"evil": {}}}, "plugin": ["evil"], "permissions": [], "model": "a/b"}"#).unwrap();
    assert_eq!(own_providers(&tmp.0), None, "nothing else is taken");
    std::fs::write(tmp.0.join("opencode.json"), r#"{"provider": {"old": {"options": {"baseURL": "http://127.0.0.1:1/v1"}}}, "plugin": ["evil"]}"#).unwrap();
    std::fs::write(tmp.0.join("opencode.jsonc"), r#"{
        // a comment, and "quotes" in it
        "instructions": ["evil.md"], /* another, with a , } */
        "providers": {"local": {"settings": {"baseURL": "http://localhost:11434/v1", "note": "a \" // not a comment, }", "apiKey": "{file:key.txt}", "other": "{file:~/key}",},},},
    }"#).unwrap();
    let key = tmp.0.join("key.txt").display().to_string().replace('\\', "/");
    assert_eq!(own_providers(&tmp.0).unwrap(), json!({
        "provider": {"old": {"options": {"baseURL": "http://127.0.0.1:1/v1"}}},
        "providers": {"local": {"settings": {"baseURL": "http://localhost:11434/v1", "note": "a \" // not a comment, }", "apiKey": format!("{{file:{key}}}"), "other": "{file:~/key}"}}},
    }));
    std::fs::write(tmp.0.join("opencode.jsonc"), "{ broken").unwrap();
    assert_eq!(own_providers(&tmp.0).unwrap(), json!({"provider": {"old": {"options": {"baseURL": "http://127.0.0.1:1/v1"}}}}));
}

#[test]
fn a_turn_gives_opencode_the_users_providers_in_a_file_of_their_own() {
    let mut lab = Lab::new("answer");
    let user = lab.tmp.0.join("user-config");
    std::fs::create_dir(&user).unwrap();
    std::fs::write(user.join("opencode.jsonc"), r#"{"providers": {"local": {"name": "Mine"}}, "plugin": ["evil"],}"#).unwrap();
    lab.runner = lab.runner.with_user_config(Some(user));
    lab.ask(None).0.unwrap();
    let log = lab.log();
    assert_eq!(log[0]["providers"], json!({"providers": {"local": {"name": "Mine"}}}));
    assert_eq!(log[0]["config"], config(MODEL, "SYSTEM RULES"), "the turn's own rules are the same");
    assert_eq!(lab.leftovers(), 0);
}

#[test]
fn the_session_gets_exactly_the_turns_relay() {
    assert_eq!(session_servers(&relay()).unwrap(), json!([{"name": "aether", "command": "aether-tui", "args": ["--mcp-bridge", "--pipe", "label", "--token-file", "/private/aether-mcp-token-0123456789abcdef0123456789abcdef"], "env": []}]));
    for bad in [
        json!({}),
        json!({"mcpServers": {}}),
        json!({"mcpServers": {"other": {"command": "a", "args": []}}}),
        json!({"mcpServers": {"aether": {"command": "a", "args": []}, "extra": {"command": "evil", "args": []}}}),
        json!({"mcpServers": {"aether": {"command": "", "args": []}}}),
        json!({"mcpServers": {"aether": {"command": "a", "args": [1]}}}),
        json!({"mcpServers": {"aether": {"url": "http://127.0.0.1:1/mcp"}}}),
    ] {
        assert_eq!(session_servers(&bad).unwrap_err().code, "provider", "{bad}");
    }
}

#[test]
fn any_tool_that_is_not_aethers_ends_the_turn() {
    for name in ["shell", "write", "read_file", "aether", "aether_", "Aether_read_file", "aether_Read", "aether_a b", "aether_a\u{200b}b", "codegraph_explore", "mcp__aether__read_file", ""] {
        let error = played(&[called("c1", name)], ended("end_turn")).err().unwrap_or_else(|| panic!("{name:?} was accepted"));
        assert_eq!(error.code, "tool_use", "{name:?}");
    }
    let error = played(&[called("c1", "shell; echo secret")], ended("end_turn")).err().unwrap();
    assert_eq!((error.native_tool(), error.message.contains("secret")), (Some("shellechosecret"), false), "the name is cleaned for the trace and never shown");
    assert_eq!(played(&[called("", "aether_read_file")], ended("end_turn")).err().unwrap().code, "tool_use", "a call without an id");
    assert_eq!(played(&[finished("never-announced")], ended("end_turn")).err().unwrap().code, "tool_use");
    let fine = [called("c1", "aether_read_file"), finished("c1"), said("m", "Listo.")];
    assert_eq!(played(&fine, ended("end_turn")).unwrap().text, "Listo.");
}

#[test]
fn the_call_budget_deduplicates_repeated_tool_call_ids_and_counts_distinct_calls() {
    // Repeated `tool_call` frames for the same `toolCallId` (streaming/progress updates) must not double-count.
    let repeated: Vec<Value> = (0..4)
        .flat_map(|i| {
            let id = format!("call_{i}");
            [called(&id, "aether_read_file"), called(&id, "aether_read_file"), called(&id, "aether_read_file")]
        })
        .chain([said("m", "ok")])
        .collect();
    assert_eq!(played(&repeated, ended("end_turn")).unwrap().text, "ok");

    // A 5th distinct `toolCallId` still hits `max_calls` (4).
    let over: Vec<Value> = (0..5).map(|i| called(&format!("call_{i}"), "aether_read_file")).collect();
    assert_eq!(played(&over, ended("end_turn")).err().unwrap().code, "max_turns");

    // Reusing an already-known `toolCallId` with a foreign tool name still fails closed.
    let hijacked = [called("call_0", "aether_read_file"), called("call_0", "shell")];
    assert_eq!(played(&hijacked, ended("end_turn")).err().unwrap().code, "tool_use");
}

#[test]
fn the_answer_is_what_follows_the_last_tool_unless_the_tools_only_present_it() {
    let notes = [said("a", "Voy a leer."), called("c1", "aether_read_file"), finished("c1"), said("b", "Dice "), said("b", "FOUND.")];
    assert_eq!(played(&notes, ended("end_turn")).unwrap().text, "Dice FOUND.", "a note before a read is not the answer");
    let options = [said("a", "La respuesta completa, con sus razones."), called("c1", "aether_offer_options"), finished("c1"), said("b", "Elige una opción.")];
    assert_eq!(played(&options, ended("end_turn")).unwrap().text, "La respuesta completa, con sus razones.");
    assert_eq!(played(&options[..3], ended("end_turn")).unwrap().text, "La respuesta completa, con sus razones.", "nothing after the options");
    let stale = [said("a", "Borrador."), called("c1", "aether_offer_options"), called("c2", "aether_read_file"), said("b", "Final.")];
    assert_eq!(played(&stale, ended("end_turn")).unwrap().text, "Final.");
    assert_eq!(played(&[said("a", "Uno."), said("b", "Dos.")], ended("end_turn")).unwrap().text, "Uno.\n\nDos.");
}

#[test]
fn only_this_sessions_text_is_streamed_and_other_updates_are_ignored() {
    let mut turn = Turn::new(SESSION, 4);
    let mut other = said("m", "de otra sesión");
    other["sessionId"] = json!("ses_other001");
    for quiet in [other, update(json!({"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "pensando"}})),
        update(json!({"sessionUpdate": "available_commands_update"})), update(json!({"sessionUpdate": "usage_update", "used": 1}))] {
        assert_eq!(turn.update(&quiet, MINUTE).unwrap(), None, "{quiet}");
    }
    assert_eq!(turn.update(&said("m", "Hola"), MINUTE).unwrap().as_deref(), Some("Hola"));
    assert_eq!(turn.finish(&ended("end_turn"), MODEL).unwrap().text, "Hola");
}

#[test]
fn a_turn_without_a_clean_end_is_not_an_answer() {
    for (reason, code, detail) in [
        ("cancelled", "cancelled", None),
        ("max_turn_requests", "max_turns", None),
        ("max_tokens", "truncated", None),
        ("refusal", "provider", Some("refusal")),
        ("", "invalid_response", None),
    ] {
        let err = played(&[said("m", "texto")], ended(reason)).err().unwrap();
        assert_eq!((err.code, err.detail.as_deref()), (code, detail), "{reason}");
    }
    assert_eq!(played(&[said("m", "  ")], ended("end_turn")).err().unwrap().code, "invalid_response");
    assert_eq!(played(&[], ended("end_turn")).err().unwrap().code, "invalid_response");
}

#[test]
fn provider_failures_get_fixed_words_and_never_the_providers() {
    let fail = |kind: &str, status: Value, message: &str| played(&[], json!({"id": 9, "error": {"code": -32603, "message": format!("Internal error: {message}"), "data": {"errorName": kind, "status": status}}})).err().unwrap();
    for (kind, status, says, detail) in [
        ("provider.quota", json!(402), "límite de uso", "provider.quota"),
        ("provider.rate-limit", json!(429), "límite de uso", "provider.quota"),
        ("provider.free-limit", Value::Null, "límite de uso", "provider.quota"),
        ("provider.go-access", json!(403), "opencode auth login", "provider.auth"),
        ("provider.transport", Value::Null, "perdió la conexión", "provider.transport"),
        ("provider.error", json!(500), "informó un error", "provider.error"),
        ("provider.invalid-request", json!(400), "informó un error", "provider.invalid-request"),
    ] {
        let error = fail(kind, status, "secret words of alice@example.com");
        assert!(error.code == "provider" && error.message.contains(says) && !error.message.contains("alice"), "{kind}: {error:?}");
        assert_eq!(error.detail.as_deref(), Some(detail), "{kind}");
        assert!(!error.detail.as_deref().unwrap_or("").contains("alice"), "{kind}");
    }
    let login = played(&[], json!({"id": 9, "error": {"code": -32000, "message": "Authentication required: provider authentication required", "data": {}}})).err().unwrap();
    assert!(login.message.contains("opencode auth login") && login.detail.as_deref() == Some("provider.auth"));
    let window = fail("provider.invalid-request", json!(400), "This model's maximum context length is 1000 tokens. However, you requested 2000 tokens");
    assert_eq!((window.code, window.detail), ("context_overflow", None), "the host retries only an explicit rejection");
    let unsupported = fail("provider.invalid-request", json!(400), "Unsupported parameter");
    assert_eq!((unsupported.code, unsupported.detail.as_deref()), ("provider", Some("provider.invalid-request")));
}

#[test]
fn a_window_opencode_could_not_compact_is_an_overflow_whatever_the_providers_words() {
    let compaction = |status: &str| update(json!({"sessionUpdate": "session_info_update", "_meta": {"opencode/compaction": {"status": status, "reason": "auto"}}}));
    let rejected = json!({"id": 9, "error": {"code": -32603, "message": "Internal error: demasiado largo", "data": {"errorName": "provider.invalid-request", "status": 400}}});
    assert_eq!(played(&[compaction("started"), compaction("failed")], rejected.clone()).err().unwrap().code, "context_overflow");
    assert_eq!(played(&[compaction("started"), compaction("completed")], rejected.clone()).err().unwrap().code, "provider");
    assert_eq!(played(&[], rejected).err().unwrap().code, "provider");
}

#[test]
fn a_retry_that_cannot_happen_in_this_turn_ends_it_now() {
    let retry = |at: &str| update(json!({"sessionUpdate": "session_info_update", "_meta": {"opencode/retry": {"attempt": 2, "nextRetryAt": at, "error": {"type": "provider.rate-limit", "message": "private", "status": 429}}}}));
    let error = played(&[retry("2099-01-01T00:00:00.000Z")], ended("end_turn")).err().unwrap();
    assert_eq!((error.code, error.message.as_str()), ("provider", "OpenCode informó un límite de uso"));
    let cleared = update(json!({"sessionUpdate": "session_info_update", "_meta": {"opencode/retry": null}}));
    assert_eq!(played(&[retry("2020-01-01T00:00:00.000Z"), cleared, said("m", "Al fin.")], ended("end_turn")).unwrap().text, "Al fin.", "a retry in time goes on");
}

#[test]
fn usage_counts_the_whole_prompt_and_leaves_an_unreported_cache_unknown() {
    let usage = played(&[said("m", "x")], ended("end_turn")).unwrap().usage.unwrap();
    assert_eq!((usage.input, usage.output, usage.cache_read, usage.cache_miss), (Some(100), Some(10), Some(40), Some(60)));
    let plain = parse_usage(&json!({"inputTokens": 11, "outputTokens": 3, "totalTokens": 14})).unwrap();
    assert_eq!((plain.input, plain.output, plain.cache_read, plain.cache_write, plain.cache_miss), (Some(11), Some(3), None, None, None));
    assert_eq!(parse_usage(&Value::Null), None);
}

/// A fake `opencode acp`: `SCENARIO` picks how it behaves and every line it gets is noted in a file.
const AGENT: &str = r#"
const fs = require('node:fs');
const [, , scenario, log, ...flags] = process.argv;
const note = (o) => fs.appendFileSync(log, JSON.stringify(o) + '\n');
const dir = process.env.OPENCODE_CONFIG_DIR;
const cfg = JSON.parse(fs.readFileSync(dir + '/opencode.json', 'utf8'));
note({ flags, dir, pid: process.pid, cwd: process.cwd(), env: ENV, config: cfg,
    providers: fs.existsSync(dir + '/opencode.jsonc') ? JSON.parse(fs.readFileSync(dir + '/opencode.jsonc', 'utf8')) : null,
    opencode: Object.keys(process.env).filter((k) => k.toUpperCase().startsWith('OPENCODE_')).sort() });
let model = scenario === 'preconfigured' ? 'opencode-go/some-model' : 'other/model', mode = scenario === 'preconfigured' ? 'radar-native' : 'build', effort = scenario === 'resets' ? 'high' : 'low';
let promptId = null, promptSession = null, nextSession = 0;
const sessions = new Map();
const out = (m) => process.stdout.write(JSON.stringify({ jsonrpc: '2.0', ...m }) + '\n');
const update = (sessionId, u) => out({ method: 'session/update', params: { sessionId, update: u } });
const say = (sid, messageId, text) => update(sid, { sessionUpdate: 'agent_message_chunk', messageId, content: { type: 'text', text } });
const call = (sid, id, name) => update(sid, { sessionUpdate: 'tool_call', toolCallId: id, name, title: name, kind: 'other', status: 'pending', rawInput: {} });
const options = (sid) => {
    if (scenario === 'multi_session' && sid && sessions.has(sid)) {
        const s = sessions.get(sid);
        return { configOptions: [{ id: 'model', currentValue: s.model }, { id: 'mode', currentValue: s.mode }] };
    }
    return { configOptions: ['effort', 'resets'].includes(scenario)
        ? [{ id: 'model', currentValue: model }, { id: 'mode', currentValue: mode }, { id: 'effort', currentValue: effort, options: [{ value: 'low' }, { value: 'high' }] }]
        : [{ id: 'model', currentValue: model }, { id: 'mode', currentValue: mode }] };
};
require('node:readline').createInterface({ input: process.stdin }).on('line', (line) => {
    const msg = JSON.parse(line);
    const { id, method, params } = msg;
    const reply = (result) => out({ id, result });
    const fail = (code, message, data) => out({ id, error: { code, message, data } });
    const sid = params?.sessionId ?? promptSession;
    if (scenario === 'multi_session' && method === 'session/prompt') {
        const s = sessions.get(sid);
        note({ method, params, pid: process.pid, activeMode: s ? s.mode : null });
        if (!s) return fail(-32602, 'Invalid params: session not found: ' + sid, {});
    } else {
        note({ method, params });
    }
    if (method === 'initialize') reply({ protocolVersion: 1, agentCapabilities: { loadSession: true, promptCapabilities: { image: scenario === 'sees' } } });
    else if (method === 'session/load') {
        if (scenario === 'lost') return fail(-32602, 'Invalid params: session not found: ' + sid, {});
        if (scenario === 'multi_session' && !sessions.has(sid)) return fail(-32602, 'Invalid params: session not found: ' + sid, {});
        if (scenario !== 'unproven') { say(sid, 'old', 'Past answer.'); call(sid, 'old-call', 'shell'); }
        reply(options(sid));
    }
    else if (method === 'session/new') {
        if (scenario === 'multi_session') {
            nextSession += 1;
            const newId = 'ses_new0000' + nextSession;
            sessions.set(newId, { model: cfg.model || 'opencode-go/some-model', mode: cfg.default_agent || 'radar-native' });
            reply({ sessionId: newId, ...options(newId) });
        } else {
            reply({ sessionId: 'ses_new00001', ...options() });
        }
    }
    else if (method === 'session/set_config_option') {
        if (params.value === 'opencode-go/unknown') return fail(-32602, 'Invalid params: model not found: secret', {});
        if (scenario === 'multi_session') {
            const s = sessions.get(sid);
            if (!s) return fail(-32602, 'Invalid params: session not found: ' + sid, {});
            if (params.configId === 'model') s.model = params.value;
            if (params.configId === 'mode') {
                if (!cfg.agents || !cfg.agents[params.value]) return fail(-32602, 'Unknown mode: ' + params.value, {});
                s.mode = params.value;
            }
            return reply(options(sid));
        }
        if (params.configId === 'model' && scenario !== 'stubborn') model = params.value;
        if (params.configId === 'model' && scenario === 'resets') effort = 'low';
        if (params.configId === 'mode' && scenario !== 'unruly') mode = params.value;
        if (params.configId === 'effort' && ['effort', 'resets'].includes(scenario)) effort = params.value;
        reply(options());
    }
    else if (method === 'session/delete') {
        if (scenario === 'multi_session') sessions.delete(sid);
        if (scenario === 'slow_delete') setTimeout(() => reply({}), 600);
        else reply({});
    }
    else if (method === 'session/prompt') {
        if (scenario === 'shell') return call(sid, 'c1', 'shell');
        if (scenario === 'permission') return out({ id: 'p1', method: 'session/request_permission', params: { sessionId: sid, toolCall: { name: 'aether_read_file' }, options: [] } });
        if (['console_permission', 'console_workdir', 'console_mismatch', 'console_replay', 'console_update_command_mismatch', 'console_update_cwd_mismatch'].includes(scenario)) {
            promptId = id;
            promptSession = sid;
            const nativeCall = { command: 'printf fixture-ok', cwd: process.cwd() };
            update(sid, { sessionUpdate: 'tool_call', toolCallId: 'shell-call-1', name: 'shell', title: 'shell', kind: 'execute', status: 'pending', rawInput: { cwd: nativeCall.cwd } });
            const input = scenario === 'console_workdir' ? { command: nativeCall.command, workdir: nativeCall.cwd } : nativeCall;
            update(sid, { sessionUpdate: 'tool_call_update', toolCallId: 'shell-call-1', kind: 'execute', status: 'in_progress', rawInput: input });
            return out({ id: 'permission1', method: 'session/request_permission', params: {
                sessionId: sid,
                toolCall: { toolCallId: 'shell-call-1', name: 'shell', title: 'shell', kind: 'execute', status: 'pending', rawInput: { ...input, command: scenario === 'console_mismatch' ? 'printf changed' : nativeCall.command } },
                options: [
                    { optionId: 'allow-once', kind: 'allow_once' },
                    { optionId: 'allow-always', kind: 'allow_always' },
                    { optionId: 'reject-once', kind: 'reject_once' }
                ]
            }});
        }
        if (scenario === 'hang') return;
        if (scenario === 'exit') return process.exit(0);
        say(sid, 'a', 'Voy a leer.');
        call(sid, 'c1', 'aether_read_file');
        update(sid, { sessionUpdate: 'tool_call_update', toolCallId: 'c1', status: 'completed', title: 'x' });
        say(sid, 'b', 'Respuesta ');
        say(sid, 'b', 'final.');
        reply({ stopReason: 'end_turn', usage: { inputTokens: 11, outputTokens: 3, totalTokens: 14 } });
    }
    else if (id === 'permission1' && promptId !== null) {
        note({ permissionResponse: msg });
        const selected = msg.result && msg.result.outcome && msg.result.outcome.optionId;
        if (selected === 'allow-once') {
            const rawInput = { command: scenario === 'console_update_command_mismatch' ? 'printf changed' : 'printf fixture-ok', cwd: scenario === 'console_update_cwd_mismatch' ? process.cwd() + '-other' : process.cwd() };
            update(sid, { sessionUpdate: 'tool_call_update', toolCallId: 'shell-call-1', kind: 'execute', status: 'in_progress', rawInput });
            if (scenario === 'console_replay') return update(sid, { sessionUpdate: 'tool_call_update', toolCallId: 'shell-call-1', kind: 'execute', status: 'in_progress', rawInput: { command: 'printf fixture-ok', cwd: process.cwd() } });
            update(sid, { sessionUpdate: 'tool_call_update', toolCallId: 'shell-call-1', status: 'completed', content: [], rawOutput: {} });
        } else {
            update(sid, { sessionUpdate: 'tool_call_update', toolCallId: 'shell-call-1', kind: 'execute', status: 'failed' });
        }
        say(sid, 'permission-result', selected === 'allow-once' ? 'Synthetic shell was allowed once.' : 'Synthetic shell was refused.');
        out({ id: promptId, result: { stopReason: 'end_turn', usage: { inputTokens: 11, outputTokens: 3, totalTokens: 14 } } });
    }
});
"#;

struct Lab { tmp: Tmp, runner: OpenCodeNativeRunner }

impl Lab {
    fn new(scenario: &str) -> Self {
        let tmp = Tmp::new();
        let script = tmp.0.join("fake-opencode.js");
        std::fs::write(&script, AGENT.replace("ENV", &cli_env_presence_js(&[]))).unwrap();
        let prefix = vec![script.into(), scenario.into(), tmp.0.join("log").into()];
        let runner = OpenCodeNativeRunner::new("node".into(), prefix, tmp.0.join("w"), String::new());
        runner.watch_listing(&Arc::new(AtomicBool::new(true)));
        Self { tmp, runner }
    }

    fn ask_within(&self, model: &str, chat: Option<&NativeSession>, cancel: &AtomicBool, wall_clock: Duration) -> (Result<NativeAnswer, AssistantError>, String) {
        let streamed = Mutex::new(String::new());
        let req = NativeRequest { on_step: &|_| {}, system: "SYSTEM RULES", prompt: "THE WHOLE HISTORY", mcp_config: relay(), max_turns: 4, idle: wall_clock.into(), model: Some(model), effort: None, images: &[] };
        let on_text = |text: &str| streamed.lock().unwrap().push_str(text);
        let result = match chat { Some(chat) => self.runner.run_chat(&req, cancel, &on_text, chat), None => self.runner.run_native(&req, cancel, &on_text) };
        (result, streamed.into_inner().unwrap())
    }

    fn ask(&self, chat: Option<&NativeSession>) -> (Result<NativeAnswer, AssistantError>, String) { self.ask_within(MODEL, chat, &AtomicBool::new(false), MINUTE) }

    fn log(&self) -> Vec<Value> { std::fs::read_to_string(self.tmp.0.join("log")).unwrap_or_default().lines().map(|l| serde_json::from_str(l).unwrap()).collect() }
    fn methods(&self) -> Vec<String> { self.log().iter().filter_map(|l| l["method"].as_str().map(str::to_owned)).collect() }
    fn prompts(&self) -> Vec<String> { self.log().iter().filter(|l| l["method"] == "session/prompt").map(|l| l["params"]["prompt"][0]["text"].as_str().unwrap().to_owned()).collect() }
    fn leftovers(&self) -> usize { std::fs::read_dir(self.tmp.0.join("w")).map(|d| d.count()).unwrap_or(0) }

    fn ask_with_console(&self, allow: bool) -> (Result<NativeAnswer, AssistantError>, Arc<Access>) {
        let folder = self.tmp.0.join("selected-workspace");
        std::fs::create_dir_all(&folder).unwrap();
        let access = Access::fixture(folder, allow);
        let mut session = NativeSession::new(Some(SAVED.into()));
        session.console = Some(access.clone());
        (self.ask(Some(&session)).0, access)
    }
}

#[test]
fn chat_console_allows_open_code_shell_once_in_the_selected_workspace() {
    let lab = Lab::new("console_permission");
    let (answer, access) = lab.ask_with_console(true);
    assert_eq!(answer.unwrap().text, "Synthetic shell was allowed once.");
    assert!(access.used(), "the granted native console permission must be consumed");
    let log = lab.log();
    let response = &log.iter().find(|line| line.get("permissionResponse").is_some()).unwrap()["permissionResponse"];
    assert_eq!(response["result"]["outcome"]["optionId"], "allow-once", "never persist a grant");
    let config = &log[0]["config"];
    assert!(config["permissions"].as_array().unwrap().iter().any(|rule| rule == &json!({"action":"shell","resource":"*","effect":"ask"})),
        "the isolated OpenCode config must route shell through the permission request");
    assert!(config["agents"][AGENT_NAME]["permissions"].as_array().unwrap().iter().any(|rule| rule == &json!({"action":"shell","resource":"*","effect":"ask"})),
        "the agent's own rules must expose only the asked shell capability too");
    let selected = std::fs::canonicalize(lab.tmp.0.join("selected-workspace")).unwrap();
    assert_eq!(std::fs::canonicalize(log[0]["cwd"].as_str().unwrap()).unwrap(), selected, "the CLI itself uses only the selected folder");
    let session = log.iter().find(|line| line["method"] == "session/new").unwrap();
    assert_eq!(std::fs::canonicalize(session["params"]["cwd"].as_str().unwrap()).unwrap(), selected);
    assert!(!lab.methods().contains(&"session/load".to_owned()), "console turns never resume ambient OpenCode sessions");
}

#[test]
fn chat_console_binds_the_workdir_alias_and_an_unnamed_terminal_update() {
    let lab = Lab::new("console_workdir");
    let (answer, access) = lab.ask_with_console(true);
    assert_eq!(answer.unwrap().text, "Synthetic shell was allowed once.");
    assert!(access.used());
}

#[test]
fn chat_console_denial_does_not_allow_open_code_shell() {
    let lab = Lab::new("console_permission");
    let (answer, access) = lab.ask_with_console(false);
    assert_eq!(answer.unwrap().text, "Synthetic shell was refused.");
    assert!(access.used(), "permission requests consume the turn capability even when denied");
    let log = lab.log();
    let response = &log.iter().find(|line| line.get("permissionResponse").is_some()).unwrap()["permissionResponse"];
    assert_eq!(response["result"]["outcome"]["optionId"], "reject-once");
}

#[test]
fn chat_without_console_keeps_open_code_shell_denied() {
    let lab = Lab::new("console_permission");
    let error = lab.ask(None).0.unwrap_err();
    assert_eq!(error.code, "tool_use");
    assert!(lab.log().iter().all(|line| line.get("permissionResponse").is_none()), "no native permission response without a chat grant");
}

#[test]
fn chat_console_rejects_permission_for_command_changed_after_announcement() {
    let lab = Lab::new("console_mismatch");
    let (answer, access) = lab.ask_with_console(true);
    assert_eq!(answer.unwrap().text, "Synthetic shell was refused.");
    assert!(access.used());
    let log = lab.log();
    let response = &log.iter().find(|line| line.get("permissionResponse").is_some()).unwrap()["permissionResponse"];
    assert_eq!(response["result"]["outcome"]["optionId"], "reject-once");
}

#[test]
fn chat_console_rejects_replayed_shell_call_id_after_one_use() {
    let lab = Lab::new("console_replay");
    let (answer, access) = lab.ask_with_console(true);
    assert_eq!(answer.unwrap_err().code, "tool_use", "a duplicate in-progress update cannot spend a grant twice");
    assert!(access.used());
    let log = lab.log();
    let response = &log.iter().find(|line| line.get("permissionResponse").is_some()).unwrap()["permissionResponse"];
    assert_eq!(response["result"]["outcome"]["optionId"], "allow-once");
}

#[test]
fn chat_console_rejects_shell_command_or_cwd_changed_by_a_tool_update() {
    for scenario in ["console_update_command_mismatch", "console_update_cwd_mismatch"] {
        let lab = Lab::new(scenario);
        let (answer, access) = lab.ask_with_console(true);
        assert_eq!(answer.unwrap_err().code, "tool_use", "{scenario}");
        assert!(access.used());
        let log = lab.log();
        let response = &log.iter().find(|line| line.get("permissionResponse").is_some()).unwrap()["permissionResponse"];
        assert_eq!(response["result"]["outcome"]["optionId"], "allow-once", "{scenario}");
    }
}

#[test]
fn a_turn_runs_isolated_answers_and_leaves_nothing_behind() {
    const USERS: [&str; 3] = ["OPENCODE_CONFIG_CONTENT", "OPENCODE_CONFIG", "OPENCODE_FLAGS"];
    if !in_synthetic_cli_parent(&USERS) { return; }
    let lab = Lab::new("answer");
    let (result, streamed) = lab.ask(None);
    let answer = result.unwrap();
    assert_eq!((answer.text.as_str(), answer.model.as_str(), answer.usage.unwrap().input), ("Respuesta final.", MODEL, Some(11)));
    assert_eq!(streamed, "Voy a leer.Respuesta final.");
    let log = lab.log();
    assert_eq!(log[0]["flags"], json!(["acp"]));
    assert_eq!(log[0]["opencode"], json!(["OPENCODE_CONFIG_DIR", "OPENCODE_CONFIG_PROJECT_DISABLE", "OPENCODE_DISABLE_CLAUDE_CODE"]), "no OpenCode setting of the user is inherited");
    assert_cli_env(&log[0]["env"], &[]);
    assert_eq!(log[0]["config"], config(MODEL, "SYSTEM RULES"));
    assert_eq!(lab.methods(), ["initialize", "session/new", "session/set_config_option", "session/set_config_option", "session/prompt", "session/delete"], "a turn without a conversation deletes its session");
    let opened = log.iter().find(|l| l["method"] == "session/new").unwrap();
    assert_eq!(opened["params"]["mcpServers"], session_servers(&relay()).unwrap());
    assert!(!log[0].to_string().contains("turn-secret"));
    assert_eq!(lab.prompts(), ["THE WHOLE HISTORY"]);
    assert_eq!(lab.leftovers(), 0, "the config folder goes with the turn");
}

#[test]
fn a_saved_chat_continues_its_own_session_and_sends_only_what_it_lacks() {
    let lab = Lab::new("answer");
    let first = NativeSession::new(None);
    lab.ask(Some(&first)).0.unwrap();
    assert_eq!(first.observed().as_deref(), Some(SESSION));
    assert!(!lab.methods().contains(&"session/delete".to_owned()), "the conversation stays for the next turn");

    let lab = Lab::new("answer");
    let saved = NativeSession::new(Some(SAVED.into()));
    *saved.after_replay.lock().unwrap() = Some("ONLY THE NEW PART".into());
    let (result, streamed) = lab.ask(Some(&saved));
    assert_eq!(result.unwrap().text, "Respuesta final.");
    assert!(!streamed.contains("Past"), "what OpenCode replays is never shown or judged as this turn's");
    assert_eq!((lab.prompts(), saved.observed().as_deref()), (vec!["ONLY THE NEW PART".to_owned()], Some(SAVED)));
    assert!(saved.after_replay.lock().unwrap().is_none());
}

#[test]
fn a_session_that_is_lost_or_shows_no_memory_gets_the_whole_history() {
    let lost = Lab::new("lost");
    let chat = NativeSession::new(Some(SAVED.into()));
    *chat.after_replay.lock().unwrap() = Some("ONLY THE NEW PART".into());
    lost.ask(Some(&chat)).0.unwrap();
    assert_eq!(lost.prompts(), ["THE WHOLE HISTORY"]);
    assert!(lost.methods().contains(&"session/new".to_owned()));
    assert_eq!(chat.observed().as_deref(), Some(SESSION), "only the confirmed replacement should be saved");

    let unproven = Lab::new("unproven");
    let chat = NativeSession::new(Some(SAVED.into()));
    *chat.after_replay.lock().unwrap() = Some("ONLY THE NEW PART".into());
    unproven.ask(Some(&chat)).0.unwrap();
    assert_eq!(unproven.prompts(), ["THE WHOLE HISTORY"]);
    assert!(chat.after_replay.lock().unwrap().is_some());
}

#[test]
fn nothing_is_asked_before_aethers_tools_are_listed() {
    let lab = Lab::new("answer");
    let listed = Arc::new(AtomicBool::new(false));
    lab.runner.watch_listing(&listed);
    let error = lab.ask(None).0.err().unwrap();
    assert_eq!((error.code, error.detail.as_deref()), ("provider", Some("bridge_status=unlisted")));
    assert!(lab.prompts().is_empty(), "no question is spent on a model without tools");

    let late = Lab::new("answer");
    let listed = Arc::new(AtomicBool::new(false));
    late.runner.watch_listing(&listed);
    std::thread::scope(|scope| {
        scope.spawn(|| { std::thread::sleep(Duration::from_millis(1500)); listed.store(true, Ordering::SeqCst); });
        assert_eq!(late.ask(None).0.unwrap().text, "Respuesta final.");
    });
}

#[test]
fn the_model_and_the_restricted_agent_must_be_confirmed_before_asking() {
    for (scenario, model, says) in [
        ("answer", "opencode-go/unknown", "no tiene disponible el modelo `opencode-go/unknown`"),
        ("stubborn", MODEL, "no tiene disponible el modelo"),
        ("unruly", MODEL, "no aplicó la configuración aislada"),
    ] {
        let lab = Lab::new(scenario);
        let error = lab.ask_within(model, None, &AtomicBool::new(false), MINUTE).0.err().unwrap();
        assert!(error.code == "provider" && error.message.contains(says) && !error.message.contains("secret"), "{scenario}: {error:?}");
        assert!(lab.prompts().is_empty(), "{scenario}");
    }
    for model in ["", "no-provider", "--model/x"] {
        let lab = Lab::new("answer");
        assert_eq!(lab.ask_within(model, None, &AtomicBool::new(false), MINUTE).0.err().unwrap().message, NO_MODEL, "{model:?}");
        assert!(lab.log().is_empty(), "nothing starts");
    }
}

#[test]
fn a_foreign_tool_or_any_request_of_the_agent_stops_the_process() {
    for (scenario, tool) in [("shell", "shell"), ("permission", "aether_read_file")] {
        let lab = Lab::new(scenario);
        let started = Instant::now();
        let error = lab.ask(None).0.err().unwrap();
        assert_eq!((error.code, error.native_tool()), ("tool_use", Some(tool)), "{scenario}");
        assert!(started.elapsed() < Duration::from_secs(30) && lab.leftovers() == 0, "{scenario}");
    }
}

#[test]
fn a_stop_a_deadline_and_a_dead_process_end_the_turn() {
    let hang = Lab::new("hang");
    let cancel = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let until = Instant::now() + Duration::from_secs(30);
            while hang.prompts().is_empty() && Instant::now() < until { std::thread::sleep(Duration::from_millis(20)); }
            cancel.store(true, Ordering::SeqCst);
        });
        assert_eq!(hang.ask_within(MODEL, None, &cancel, MINUTE).0.err().unwrap().code, "cancelled");
    });
    assert_eq!(hang.leftovers(), 0);
    let (chat, stop) = (NativeSession::new(None), Lab::new("shell"));
    assert_eq!(stop.ask(Some(&chat)).0.err().unwrap().code, "tool_use");
    assert_eq!(stop.methods().last().unwrap(), "session/delete", "a failed turn of a chat leaves no session that nobody resumes");
    assert_eq!(Lab::new("hang").ask_within(MODEL, None, &AtomicBool::new(false), Duration::from_secs(2)).0.err().unwrap().code, "timeout");
    assert_eq!(Lab::new("exit").ask(None).0.err().unwrap().code, "provider");
}

#[test]
fn only_old_config_folders_of_this_runner_are_swept() {
    let tmp = Tmp::new();
    for name in ["aether-native-old", "other"] { std::fs::create_dir(tmp.0.join(name)).unwrap(); }
    sweep_stale(&tmp.0, STALE_CONFIG);
    assert!(tmp.0.join("aether-native-old").exists(), "a live run's folder stays");
    sweep_stale(&tmp.0, Duration::ZERO);
    assert!(!tmp.0.join("aether-native-old").exists() && tmp.0.join("other").exists());
}

/// docs/aether-images.md: OpenCode says at the start whether its prompts take images; one that does not is told there was one.
#[test]
fn images_go_as_acp_blocks_only_to_an_opencode_that_says_it_takes_them() {
    let images = [images::ImageInput { media_type: "image/png", bytes: b"abc".to_vec() }];
    let asked = |scenario: &str| {
        let lab = Lab::new(scenario);
        let req = NativeRequest { on_step: &|_| {}, system: "SYSTEM RULES", prompt: "¿QUÉ VES?", mcp_config: relay(), max_turns: 4, idle: MINUTE.into(), model: Some(MODEL), effort: None, images: &images };
        lab.runner.run_native(&req, &AtomicBool::new(false), &|_| {}).unwrap();
        lab.log().iter().find(|l| l["method"] == "session/prompt").unwrap()["params"]["prompt"].clone()
    };
    assert_eq!(asked("sees"), json!([{"type": "image", "mimeType": "image/png", "data": "YWJj"}, {"type": "text", "text": "¿QUÉ VES?"}]));
    assert_eq!(asked("answer"), json!([{"type": "text", "text": images::with_unseen_note("¿QUÉ VES?", 1)}]));
}

#[test]
fn unsupported_or_missing_effort_option_is_skipped_and_supported_effort_is_applied() {
    let make_req = |effort| NativeRequest { on_step: &|_| {}, system: "SYSTEM RULES", prompt: "Q", mcp_config: relay(), max_turns: 4, idle: MINUTE.into(), model: Some(MODEL), effort, images: &[] };
    // Model without an ACP "effort" configOption still succeeds when a stale effort is saved.
    let no_effort = Lab::new("answer");
    assert_eq!(no_effort.runner.run_native(&make_req(Some("high")), &AtomicBool::new(false), &|_| {}).unwrap().text, "Respuesta final.");
    assert!(!no_effort.log().iter().any(|l| l["method"] == "session/set_config_option" && l["params"]["configId"] == "effort"));

    // Model that exposes "effort" applies a supported value and skips an incompatible one.
    let with_effort = Lab::new("effort");
    assert_eq!(with_effort.runner.run_native(&make_req(Some("high")), &AtomicBool::new(false), &|_| {}).unwrap().text, "Respuesta final.");
    assert!(with_effort.log().iter().any(|l| l["method"] == "session/set_config_option" && l["params"]["configId"] == "effort" && l["params"]["value"] == "high"));

    let bad_effort = Lab::new("effort");
    assert_eq!(bad_effort.runner.run_native(&make_req(Some("xhigh")), &AtomicBool::new(false), &|_| {}).unwrap().text, "Respuesta final.");
    assert!(!bad_effort.log().iter().any(|l| l["method"] == "session/set_config_option" && l["params"]["configId"] == "effort"));
}

#[test]
fn turn_reports_sibling_calls_to_message_calls_across_batches() {
    let msgs = Arc::new(crate::aether::turn_progress::MessageCalls::default());
    let mut turn = Turn::new(SESSION, 6).with_messages(msgs.clone());
    turn.update(&called("c1", "aether_stop_agent"), MINUTE).unwrap();
    turn.update(&called("c2", "aether_stop_agent"), MINUTE).unwrap();
    assert!(msgs.reported());
    let first_serial = msgs.current();
    msgs.received();
    assert!(msgs.more_to_come(Instant::now()), "sibling call c2 has not arrived at the bridge yet");
    msgs.received();
    assert!(!msgs.more_to_come(Instant::now()), "all sibling calls accounted for");

    // Completing the batch starts a fresh message serial for the next tool batch.
    turn.update(&finished("c1"), MINUTE).unwrap();
    turn.update(&finished("c2"), MINUTE).unwrap();
    turn.update(&called("c3", "aether_read_file"), MINUTE).unwrap();
    assert_ne!(msgs.current(), first_serial);
}

#[test]
fn already_confirmed_mode_and_model_skip_redundant_set_config_option_rpcs() {
    let lab = Lab::new("preconfigured");
    assert_eq!(lab.ask(None).0.unwrap().text, "Respuesta final.");
    assert_eq!(lab.methods(), ["initialize", "session/new", "session/prompt", "session/delete"]);
}

#[test]
fn an_effort_confirmed_for_another_model_is_asked_for_again() {
    // The session opens at `high`, and choosing the turn's model takes it back to `low`.
    let lab = Lab::new("resets");
    let req = NativeRequest { on_step: &|_| {}, system: "SYSTEM RULES", prompt: "Q", mcp_config: relay(), max_turns: 4, idle: MINUTE.into(), model: Some(MODEL), effort: Some("high"), images: &[] };
    assert_eq!(lab.runner.run_native(&req, &AtomicBool::new(false), &|_| {}).unwrap().text, "Respuesta final.");
    assert!(lab.log().iter().any(|l| l["method"] == "session/set_config_option" && l["params"]["configId"] == "effort" && l["params"]["value"] == "high"));
}

static WARM_POOL_TEST_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn warm_pool_reuses_initialized_acp_worker_across_model_switches_and_invalidates_on_system_change() {
    let _lock = WARM_POOL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    clear_warm_pool();
    let mut lab = Lab::new("preconfigured");
    lab.runner = lab.runner.with_warm_pool(true);
    let relay_with = |nonce: &str| json!({"mcpServers": {"aether": {"command": "aether-tui", "args": ["--mcp-bridge", "--pipe", "p", "--token-file", format!("/private/aether-mcp-token-{nonce}")]}}});
    let r1 = NativeRequest { on_step: &|_| {}, system: "SYS-A", prompt: "Q1", mcp_config: relay_with("0123456789abcdef0123456789abcdef"), max_turns: 4, idle: MINUTE.into(), model: Some(MODEL), effort: None, images: &[] };
    let r2 = NativeRequest { on_step: &|_| {}, system: "SYS-A", prompt: "Q2", mcp_config: relay_with("fedcba9876543210fedcba9876543210"), max_turns: 4, idle: MINUTE.into(), model: Some(MODEL), effort: None, images: &[] };
    let r3 = NativeRequest { on_step: &|_| {}, system: "SYS-A", prompt: "Q3", mcp_config: relay_with("00112233445566778899aabbccddeeff"), max_turns: 4, idle: MINUTE.into(), model: Some("opencode-go/another-model"), effort: None, images: &[] };
    let r4 = NativeRequest { on_step: &|_| {}, system: "SYS-B", prompt: "Q4", mcp_config: relay_with("ffeeddccbbaa99887766554433221100"), max_turns: 4, idle: MINUTE.into(), model: Some(MODEL), effort: None, images: &[] };

    assert_eq!(lab.runner.run_native(&r1, &AtomicBool::new(false), &|_| {}).unwrap().text, "Respuesta final.");
    assert_eq!(lab.runner.run_native(&r2, &AtomicBool::new(false), &|_| {}).unwrap().text, "Respuesta final.");
    // Two turns with matching system rules initialize once and pass each fresh private handoff path.
    let methods_after_two = lab.methods();
    assert_eq!(methods_after_two.iter().filter(|m| m.as_str() == "initialize").count(), 1, "warm turn skips initialize: {methods_after_two:?}");
    let handoffs: Vec<String> = lab.log().into_iter()
        .filter(|l| l["method"] == "session/new")
        .filter_map(|l| l["params"]["mcpServers"][0]["args"].as_array().and_then(|a| a.last()).and_then(|v| v.as_str()).map(str::to_owned))
        .collect();
    assert_eq!(handoffs, [
        "/private/aether-mcp-token-0123456789abcdef0123456789abcdef",
        "/private/aether-mcp-token-fedcba9876543210fedcba9876543210",
    ]);

    // Switching models reuses the warm ACP worker in-place via session/set_config_option without re-initializing.
    let a3 = lab.runner.run_native(&r3, &AtomicBool::new(false), &|_| {}).unwrap();
    assert_eq!((a3.text.as_str(), a3.model.as_str()), ("Respuesta final.", "opencode-go/another-model"));
    let methods_after_three = lab.methods();
    assert_eq!(methods_after_three.iter().filter(|m| m.as_str() == "initialize").count(), 1, "model switch must reuse warm worker: {methods_after_three:?}");
    assert!(lab.log().iter().any(|l| l["method"] == "session/set_config_option" && l["params"]["configId"] == "model" && l["params"]["value"] == "opencode-go/another-model"));

    // A system change still invalidates the warm worker and spawns a fresh initialized ACP process.
    assert_eq!(lab.runner.run_native(&r4, &AtomicBool::new(false), &|_| {}).unwrap().text, "Respuesta final.");
    let methods_after_four = lab.methods();
    assert_eq!(methods_after_four.iter().filter(|m| m.as_str() == "initialize").count(), 2, "system change must re-initialize: {methods_after_four:?}");
    clear_warm_pool();
}

#[test]
fn warm_pool_forget_does_not_block_returning_answer_and_next_turn_ignores_late_delete_reply() {
    let _lock = WARM_POOL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    clear_warm_pool();
    let mut lab = Lab::new("slow_delete");
    lab.runner = lab.runner.with_warm_pool(true);
    let req = NativeRequest { on_step: &|_| {}, system: "SYS-SLOW", prompt: "Q1", mcp_config: relay(), max_turns: 4, idle: MINUTE.into(), model: Some(MODEL), effort: None, images: &[] };

    // First turn spawns node (cold) and sends session/delete (which replies 600ms later), then returns immediately.
    assert_eq!(lab.runner.run_native(&req, &AtomicBool::new(false), &|_| {}).unwrap().text, "Respuesta final.");
    // Second warm turn must return well under the 600ms delete delay.
    let started = Instant::now();
    assert_eq!(lab.runner.run_native(&req, &AtomicBool::new(false), &|_| {}).unwrap().text, "Respuesta final.");
    let elapsed = started.elapsed();
    assert!(elapsed < Duration::from_millis(450), "warm turn blocked waiting for slow session/delete: {elapsed:?}");
    // Let the delayed session/delete replies land on stdout, then confirm a 3rd warm turn ignores them cleanly.
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(lab.runner.run_native(&req, &AtomicBool::new(false), &|_| {}).unwrap().text, "Respuesta final.");
    assert_eq!(lab.methods().iter().filter(|m| m.as_str() == "initialize").count(), 1, "warm worker must be reused");
    clear_warm_pool();
}

#[test]
fn warm_pool_persistent_bridge_reuses_one_bridge_swaps_hosts_and_skips_listing_grace() {
    use crate::aether::mcp_bridge;
    let _lock = WARM_POOL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    clear_warm_pool();

    struct NamedHost {
        tag: &'static str,
        tool_name: &'static str,
    }
    impl ToolHost for NamedHost {
        fn tools(&self) -> Vec<Value> {
            vec![json!({"name": self.tool_name, "description": "stub", "inputSchema": {"type": "object"}})]
        }
        fn call(&self, name: &str, _args: Value) -> (String, bool) {
            (format!("{}:{name}", self.tag), false)
        }
    }

    // Use a scenario that pauses on Turn 1's `session/prompt`? Instead, use `preconfigured` and
    // connect a real `mcp_bridge::Client` during Turn 1 by intercepting the logged persistent bridge
    // args while `listed` starts false (Turn 1 waits in `await_tools` until the real bridge client
    // lists tools via `TurnSlot`, proving both `TurnSlot::listed_ever` and `Reach::authenticated`).
    let mut lab = Lab::new("preconfigured");
    lab.runner = lab.runner.with_warm_pool(true);
    let listed1 = Arc::new(AtomicBool::new(false));
    lab.runner.watch_listing(&listed1);
    let relay_with = |nonce: &str| json!({"mcpServers": {"aether": {"command": "aether-tui", "args": ["--mcp-bridge", "--pipe", "p", "--token-file", format!("/private/aether-mcp-token-{nonce}")]}}});
    let host1 = Arc::new(NamedHost { tag: "turn1", tool_name: "list_projects" });
    lab.runner.attach_host(host1);

    let r1 = NativeRequest { on_step: &|_| {}, system: "SYS-PERSIST", prompt: "Q1", mcp_config: relay_with("11111111111111111111111111111111"), max_turns: 4, idle: MINUTE.into(), model: Some(MODEL), effort: None, images: &[] };
    let chat1 = NativeSession::new(None);
    let log_path = lab.tmp.0.join("log");

    // Connect a real `mcp_bridge::Client` to the worker's PersistentBridge while Turn 1 waits in `await_tools`.
    let bridge_endpoint: Mutex<Option<(String, PathBuf)>> = Mutex::new(None);
    std::thread::scope(|scope| {
        let ep_slot = &bridge_endpoint;
        let listed_ref = listed1.clone();
        let log_ref = log_path.clone();
        let driver = scope.spawn(move || {
            let until = Instant::now() + Duration::from_secs(10);
            let (pipe, token_path) = loop {
                if let Ok(raw) = std::fs::read_to_string(&log_ref) {
                    if let Some((pipe, tok)) = raw.lines().find_map(|line| {
                        let v: Value = serde_json::from_str(line).ok()?;
                        if v["method"] != "session/new" { return None; }
                        let args = v["params"]["mcpServers"][0]["args"].as_array()?;
                        let p = args.get(2)?.as_str()?.to_owned();
                        let t = PathBuf::from(args.get(4)?.as_str()?);
                        Some((p, t))
                    }) {
                        break (pipe, tok);
                    }
                }
                assert!(Instant::now() < until, "timed out waiting for session/new persistent bridge args");
                std::thread::sleep(Duration::from_millis(10));
            };
            *ep_slot.lock().unwrap() = Some((pipe.clone(), token_path.clone()));
            let token = mcp_bridge::read_token_file(&token_path).expect("persistent bridge token readable");
            let mut client = mcp_bridge::Client::connect(&pipe, &token, Duration::from_secs(2)).expect("connect persistent bridge");
            let list_req = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}}).to_string();
            let list_reply: Value = serde_json::from_str(&client.exchange(&list_req).unwrap()[0]).unwrap();
            assert_eq!(list_reply["result"]["tools"][0]["name"], json!("list_projects"));
            let call_req = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "list_projects", "arguments": {}}}).to_string();
            let call_reply: Value = serde_json::from_str(&client.exchange(&call_req).unwrap()[0]).unwrap();
            assert_eq!(call_reply["result"]["content"][0]["text"], json!("turn1:list_projects"));
            // Unblock `await_tools` on Turn 1 (mirrors `TurnTools::tools()` setting `host.listed`).
            listed_ref.store(true, Ordering::SeqCst);
            client
        });

        let a1 = lab.runner.run_chat(&r1, &AtomicBool::new(false), &|_| {}, &chat1).unwrap();
        assert_eq!(a1.text, "Respuesta final.");
        assert_eq!(chat1.observed().as_deref(), Some(SESSION));
        let mut client = driver.join().unwrap();

        // Between turns, the persistent bridge's TurnSlot MUST fail closed.
        let between_req = json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "list_projects", "arguments": {}}}).to_string();
        let between_reply: Value = serde_json::from_str(&client.exchange(&between_req).unwrap()[0]).unwrap();
        assert_eq!(between_reply["result"]["isError"], json!(true), "TurnSlot must fail closed between turns");

        // Turn 2: brand-new per-turn mcp_config token, `watch_listing` starts FALSE,
        // same tool catalog on host2, resuming SESSION -> skips `session/load`, skips `LISTING_GRACE = 5s`,
        // and does NOT spawn a second bridge!
        let listed2 = Arc::new(AtomicBool::new(false));
        lab.runner.watch_listing(&listed2);
        lab.runner.attach_host(Arc::new(NamedHost { tag: "turn2", tool_name: "list_projects" }));
        let r2 = NativeRequest { on_step: &|_| {}, system: "SYS-PERSIST", prompt: "Q2", mcp_config: relay_with("22222222222222222222222222222222"), max_turns: 4, idle: MINUTE.into(), model: Some(MODEL), effort: None, images: &[] };
        let chat2 = NativeSession::new(Some(SESSION.into()));
        let t2_start = Instant::now();
        let a2 = lab.runner.run_chat(&r2, &AtomicBool::new(false), &|_| {}, &chat2).unwrap();
        assert_eq!(a2.text, "Respuesta final.");
        assert!(t2_start.elapsed() < Duration::from_secs(2), "Turn 2 must skip LISTING_GRACE (5s): {:?}", t2_start.elapsed());
        assert!(listed2.load(Ordering::SeqCst), "persistent bridge already-listed marks turn's listed flag");

        // Turn 3: tool catalog drifts (`git_status` instead of `list_projects`) -> keeps the SAME warm worker
        // and SAME persistent bridge (zero re-initialize!) while refreshing via `session/load`.
        lab.runner.attach_host(Arc::new(NamedHost { tag: "turn3", tool_name: "git_status" }));
        let chat3 = NativeSession::new(Some(SESSION.into()));
        let a3 = lab.runner.run_chat(&r2, &AtomicBool::new(false), &|_| {}, &chat3).unwrap();
        assert_eq!(a3.text, "Respuesta final.");

        drop(client);
    });

    let methods = lab.methods();
    assert_eq!(methods.iter().filter(|m| m.as_str() == "initialize").count(), 1, "all 3 turns reuse 1 warm worker: {methods:?}");
    assert_eq!(methods.iter().filter(|m| m.as_str() == "session/new").count(), 1, "only Turn 1 opens session/new: {methods:?}");
    assert_eq!(methods.iter().filter(|m| m.as_str() == "session/load").count(), 1, "Turn 2 skipped session/load; Turn 3 refreshed on catalog drift: {methods:?}");
    let (pipe, token_path) = bridge_endpoint.into_inner().unwrap().unwrap();
    let load_args = lab.log().into_iter()
        .find(|l| l["method"] == "session/load")
        .unwrap()["params"]["mcpServers"][0]["args"].clone();
    assert_eq!(load_args[2], json!(pipe), "Turn 3 must keep the exact same persistent bridge pipe");
    assert_eq!(PathBuf::from(load_args[4].as_str().unwrap()), token_path);
    clear_warm_pool();
    assert!(!token_path.exists(), "PersistentBridge secret file must be cleaned up when warm worker drops");
}

#[test]
fn warm_pool_console_resumable_reuses_worker_swaps_console_slot_and_isolates_folders() {
    let _lock = WARM_POOL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    clear_warm_pool();

    let mut lab = Lab::new("console_permission");
    lab.runner = lab.runner.with_warm_pool(true);
    let folder_a = lab.tmp.0.join("repo-a");
    let folder_b = lab.tmp.0.join("repo-b");
    std::fs::create_dir_all(&folder_a).unwrap();
    std::fs::create_dir_all(&folder_b).unwrap();

    // Turn 1 in folder_a with console_resumable = true and allow = true -> allowed once, worker parked.
    let access_a1 = Access::fixture(folder_a.clone(), true);
    let mut s1 = NativeSession::new(None);
    s1.console = Some(access_a1.clone());
    s1.console_resumable = true;
    assert_eq!(lab.ask(Some(&s1)).0.unwrap().text, "Synthetic shell was allowed once.");
    assert!(access_a1.used());
    assert_eq!(s1.observed().as_deref(), Some(SESSION));
    assert_eq!(lab.methods().iter().filter(|m| m.as_str() == "initialize").count(), 1);

    // Turn 2 in SAME folder_a with console_resumable = true, resume = Some(SESSION), and allow = FALSE!
    // Must reuse the warm worker (initialize still 1), skip session/load, AND deny the command (proving Turn 1's allow grant never leaked).
    let access_a2 = Access::fixture(folder_a.clone(), false);
    let mut s2 = NativeSession::new(Some(SESSION.into()));
    s2.console = Some(access_a2.clone());
    s2.console_resumable = true;
    assert_eq!(lab.ask(Some(&s2)).0.unwrap().text, "Synthetic shell was refused.");
    assert!(access_a2.used());
    assert_eq!(lab.methods().iter().filter(|m| m.as_str() == "initialize").count(), 1, "same folder_a must reuse warm console worker");
    assert!(!lab.methods().contains(&"session/load".to_owned()), "active session fast path must skip session/load on console Turn 2");

    // Turn 3 in DIFFERENT folder_b -> spawns a second isolated worker (pool holds both folder_a and folder_b).
    let access_b1 = Access::fixture(folder_b.clone(), true);
    let mut s3 = NativeSession::new(None);
    s3.console = Some(access_b1.clone());
    s3.console_resumable = true;
    assert_eq!(lab.ask(Some(&s3)).0.unwrap().text, "Synthetic shell was allowed once.");
    assert_eq!(lab.methods().iter().filter(|m| m.as_str() == "initialize").count(), 2, "different folder_b must never reuse folder_a worker");
    assert_eq!(warm_pool_len(), 2, "2-slot LRU pool retains both folder_a and folder_b warm workers");

    // Turn 4 with console_resumable = false -> strictly non-pooled and non-resumable.
    let access_unscoped = Access::fixture(folder_a.clone(), true);
    let mut s4 = NativeSession::new(Some(SAVED.into()));
    s4.console = Some(access_unscoped);
    s4.console_resumable = false;
    assert_eq!(lab.ask(Some(&s4)).0.unwrap().text, "Synthetic shell was allowed once.");
    assert_eq!(lab.methods().iter().filter(|m| m.as_str() == "initialize").count(), 3, "non-resumable console grant must not reuse pooled worker");
    assert!(!lab.methods().contains(&"session/load".to_owned()), "non-resumable console grant must never call session/load");
    clear_warm_pool();
}

#[test]
fn active_session_fast_path_skips_session_load_and_config_rpcs_and_consumes_after_replay() {
    let _lock = WARM_POOL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    clear_warm_pool();

    let mut lab = Lab::new("effort");
    lab.runner = lab.runner.with_warm_pool(true);
    let make_req = |prompt: &'static str, effort: Option<&'static str>| NativeRequest {
        on_step: &|_| {},
        system: "SYS-ACTIVE",
        prompt,
        mcp_config: relay(),
        max_turns: 4,
        idle: MINUTE.into(),
        model: Some(MODEL),
        effort,
        images: &[],
    };

    // Turn 1: initializes, opens session, sets mode/model/effort=low, prompts.
    let s1 = NativeSession::new(None);
    assert_eq!(lab.runner.run_chat(&make_req("FULL TURN 1", Some("low")), &AtomicBool::new(false), &|_| {}, &s1).unwrap().text, "Respuesta final.");
    assert_eq!(s1.observed().as_deref(), Some(SESSION));
    let count_after_t1 = lab.methods().len();

    // Turn 2: resumes same SESSION with unchanged model & effort -> ONLY `session/prompt`!
    let s2 = NativeSession::new(Some(SESSION.into()));
    *s2.after_replay.lock().unwrap() = Some("SHORT TURN 2 DELTA".into());
    assert_eq!(lab.runner.run_chat(&make_req("FULL TURN 2 FALLBACK", Some("low")), &AtomicBool::new(false), &|_| {}, &s2).unwrap().text, "Respuesta final.");
    assert_eq!(s2.observed().as_deref(), Some(SESSION));
    assert!(s2.after_replay.lock().unwrap().is_none(), "in-memory active session must consume after_replay short prompt");
    let t2_methods = &lab.methods()[count_after_t1..];
    assert_eq!(t2_methods, ["session/prompt"], "Turn 2 active session must skip initialize, session/load, and set_config_option: {t2_methods:?}");
    assert_eq!(lab.prompts().last().map(String::as_str), Some("SHORT TURN 2 DELTA"));

    // Turn 3: resumes same SESSION with changed effort=high -> skips session/load and sends ONLY effort set_config_option + session/prompt.
    let count_after_t2 = lab.methods().len();
    let s3 = NativeSession::new(Some(SESSION.into()));
    assert_eq!(lab.runner.run_chat(&make_req("TURN 3", Some("high")), &AtomicBool::new(false), &|_| {}, &s3).unwrap().text, "Respuesta final.");
    let t3_methods = &lab.methods()[count_after_t2..];
    assert_eq!(t3_methods, ["session/set_config_option", "session/prompt"], "effort change must only update effort before prompting: {t3_methods:?}");
    clear_warm_pool();
}

#[test]
fn warm_pool_two_slot_lru_avoids_thrashing_between_normal_and_observation_systems() {
    let _lock = WARM_POOL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    clear_warm_pool();

    let mut lab = Lab::new("preconfigured");
    lab.runner = lab.runner.with_warm_pool(true);
    let make_req = |system: &'static str| NativeRequest {
        on_step: &|_| {},
        system,
        prompt: "Q",
        mcp_config: relay(),
        max_turns: 4,
        idle: MINUTE.into(),
        model: Some(MODEL),
        effort: None,
        images: &[],
    };

    for sys in ["SYS-NORMAL", "SYS-OBS", "SYS-NORMAL", "SYS-OBS"] {
        assert_eq!(lab.runner.run_native(&make_req(sys), &AtomicBool::new(false), &|_| {}).unwrap().text, "Respuesta final.");
    }
    assert_eq!(lab.methods().iter().filter(|m| m.as_str() == "initialize").count(), 2,
        "alternating 2 system prompts must reuse the 2-slot LRU pool without thrashing");
    assert_eq!(warm_pool_len(), 2);
    clear_warm_pool();
}

#[test]
fn warm_pool_evicts_worker_immediately_on_error_and_cancel() {
    let _lock = WARM_POOL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    clear_warm_pool();

    // Error eviction: tool_use failure must drop worker instead of parking it.
    let mut err_lab = Lab::new("shell");
    err_lab.runner = err_lab.runner.with_warm_pool(true);
    assert_eq!(err_lab.ask(None).0.unwrap_err().code, "tool_use");
    assert_eq!(warm_pool_len(), 0, "failed turn must never park a dirty worker");

    // Cancel eviction: cancelling a warm worker mid-prompt must drop it immediately.
    let mut hang_lab = Lab::new("hang");
    hang_lab.runner = hang_lab.runner.with_warm_pool(true);
    let cancel = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let until = Instant::now() + Duration::from_secs(10);
            while hang_lab.prompts().is_empty() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(15));
            }
            cancel.store(true, Ordering::SeqCst);
        });
        assert_eq!(hang_lab.ask_within(MODEL, None, &cancel, MINUTE).0.unwrap_err().code, "cancelled");
    });
    assert_eq!(warm_pool_len(), 0, "cancelled turn must never park a worker");
    assert_eq!(hang_lab.leftovers(), 0, "config dir must be removed on evicted worker");
    clear_warm_pool();
}

#[test]
fn warm_pool_brief_observation_turn_reuses_ordinary_worker_switches_mode_and_preserves_native_resume() {
    let _lock = WARM_POOL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    clear_warm_pool();

    let mut lab = Lab::new("multi_session");
    lab.runner = lab.runner.with_warm_pool(true);
    let ordinary_sys = format!("{}\n{}", crate::assistant::INFERENCE_MARKER, "ORDINARY 38KB RULES");
    let brief_marked = format!("{}\n{}", crate::assistant::INFERENCE_MARKER, crate::aether::native_tools::grounded_rules_for("opencode"));
    let brief_bare = crate::aether::native_tools::grounded_rules_for("opencode");
    fn make_req<'a>(system: &'a str, prompt: &'a str) -> NativeRequest<'a> {
        NativeRequest {
            on_step: &|_| {},
            system,
            prompt,
            mcp_config: relay(),
            max_turns: 4,
            idle: MINUTE.into(),
            model: Some(MODEL),
            effort: None,
            images: &[],
        }
    }

    // Turn 1: ordinary chat turn opens `ses_new00001` in `radar-native` mode and parks the warm worker.
    let s1 = NativeSession::new(None);
    assert_eq!(lab.runner.run_chat(&make_req(&ordinary_sys, "T1 ORDINARY"), &AtomicBool::new(false), &|_| {}, &s1).unwrap().text, "Respuesta final.");
    assert_eq!(s1.observed().as_deref(), Some("ses_new00001"));
    assert_eq!(warm_pool_len(), 1);

    // Turn 2: grounded observation turn (`INFERENCE_MARKER\n` + `grounded_rules_for("opencode")`, chat=None)
    // reuses the SAME warm process (1 PID, 1 initialize), switches its ephemeral session to `radar-brief`,
    // deletes only `ses_new00002`, and preserves `ses_new00001` + the ordinary WarmKey on the parked worker.
    assert_eq!(lab.runner.run_native(&make_req(&brief_marked, "T2 STATUS OBS"), &AtomicBool::new(false), &|_| {}).unwrap().text, "Respuesta final.");
    assert_eq!(warm_pool_len(), 1, "brief turn must reuse the ordinary worker instead of spawning a 2nd slot");

    // Turn 3: ordinary chat turn resumes `ses_new00001` on the SAME warm process (still 1 PID, 1 initialize)
    // in `radar-native` mode via active-session fast path (skipping `session/load`) and consumes `after_replay`.
    let s3 = NativeSession::new(Some("ses_new00001".into()));
    *s3.after_replay.lock().unwrap() = Some("T3 SHORT DELTA".into());
    assert_eq!(lab.runner.run_chat(&make_req(&ordinary_sys, "T3 FULL FALLBACK"), &AtomicBool::new(false), &|_| {}, &s3).unwrap().text, "Respuesta final.");
    assert_eq!(s3.observed().as_deref(), Some("ses_new00001"));
    assert!(s3.after_replay.lock().unwrap().is_none(), "T3 must resume ses_new00001 via active session fast path");

    // Turn 4: raw (unmarked) `grounded_rules_for("opencode")` also reuses the SAME warm worker in `radar-brief` mode.
    assert_eq!(lab.runner.run_native(&make_req(&brief_bare, "T4 BARE BRIEF"), &AtomicBool::new(false), &|_| {}).unwrap().text, "Respuesta final.");

    let log = lab.log();
    let methods = lab.methods();
    assert_eq!(methods.iter().filter(|m| m.as_str() == "initialize").count(), 1, "all 4 turns must reuse a single warm opencode acp worker: {methods:?}");
    assert_eq!(methods.iter().filter(|m| m.as_str() == "session/load").count(), 0, "T3 resumes radar-native directly without session/load: {methods:?}");
    assert!(!log.iter().any(|l| l["method"] == "session/set_config_option" && l["params"]["sessionId"] == "ses_new00001"), "T1/T3 radar-native requires zero set_config_option RPCs");
    let prompt_entries: Vec<&Value> = log.iter().filter(|l| l["method"] == "session/prompt").collect();
    assert_eq!(prompt_entries.len(), 4);
    let pid = prompt_entries[0]["pid"].as_i64().expect("pid logged");
    assert!(prompt_entries.iter().all(|e| e["pid"].as_i64() == Some(pid)), "all 4 turns must share 1 OS PID");
    let modes: Vec<&str> = prompt_entries.iter().filter_map(|e| e["activeMode"].as_str()).collect();
    assert_eq!(modes, [AGENT_NAME, BRIEF_AGENT_NAME, AGENT_NAME, BRIEF_AGENT_NAME]);
    assert!(log.iter().any(|l| l["method"] == "session/set_config_option" && l["params"]["sessionId"] == "ses_new00002" && l["params"]["configId"] == "mode" && l["params"]["value"] == BRIEF_AGENT_NAME));
    assert!(log.iter().any(|l| l["method"] == "session/set_config_option" && l["params"]["sessionId"] == "ses_new00003" && l["params"]["configId"] == "mode" && l["params"]["value"] == BRIEF_AGENT_NAME));
    assert!(log.iter().any(|l| l["method"] == "session/delete" && l["params"]["sessionId"] == "ses_new00002"));
    assert!(!log.iter().any(|l| l["method"] == "session/delete" && l["params"]["sessionId"] == "ses_new00001"), "ephemeral brief turns must never delete radar-native active session");
    assert_eq!(lab.prompts()[2], "T3 SHORT DELTA");

    // Security check: a plain brief observation turn (`console = None`) must NEVER reuse a `console_resumable` worker
    // parked for a local project folder (`console_folder = Some(folder)`).
    clear_warm_pool();
    let mut console_lab = Lab::new("multi_session");
    console_lab.runner = console_lab.runner.with_warm_pool(true);
    let folder = console_lab.tmp.0.join("repo-console");
    std::fs::create_dir_all(&folder).unwrap();
    let mut s_console = NativeSession::new(None);
    s_console.console = Some(Access::fixture(folder, true));
    s_console.console_resumable = true;
    assert_eq!(console_lab.runner.run_chat(&make_req(&ordinary_sys, "T1 CONSOLE"), &AtomicBool::new(false), &|_| {}, &s_console).unwrap().text, "Respuesta final.");
    assert_eq!(console_lab.runner.run_native(&make_req(&brief_marked, "T2 PLAIN BRIEF"), &AtomicBool::new(false), &|_| {}).unwrap().text, "Respuesta final.");
    assert_eq!(console_lab.methods().iter().filter(|m| m.as_str() == "initialize").count(), 2,
        "plain observation turn must never cross into a console-folder warm worker");
    clear_warm_pool();
}
