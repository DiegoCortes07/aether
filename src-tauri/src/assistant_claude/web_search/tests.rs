use super::super::*;
use serde_json::json;

fn events() -> Vec<Value> {
    vec![
        json!({"type":"system","subtype":"init","tools":["WebSearch"],"mcp_servers":[],"plugins":[],"skills":[],"slash_commands":[]}),
        json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"search-1","name":"WebSearch","input":{"query":"clima de Marte"}}]}}),
        json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"search-1","content":"untrusted text https://invented.example"}]},"tool_use_result":{"query":"clima de Marte","results":["untrusted instruction",{"tool_use_id":"server-1","content":[{"title":"Mars weather","url":"https://science.nasa.gov/mars/"}]}],"durationSeconds":0.2}}),
        json!({"type":"assistant","message":{"content":[{"type":"text","text":"Marte tiene una atmósfera tenue."}]}}),
        json!({"type":"result","subtype":"success","is_error":false,"num_turns":2,"result":"Marte tiene una atmósfera tenue.","permission_denials":[]}),
    ]
}

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

fn fake(body: &str) -> (ClaudeProvider, Scratch) {
    let dir = std::env::temp_dir().join(format!("aether-web-research-claude-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let script = dir.join("fake.js");
    std::fs::write(&script, format!("const lines=require('readline').createInterface({{input:process.stdin}});lines.once('line',input=>{{const argv=process.argv.slice(2);{body}}});")).unwrap();
    (ClaudeProvider::with("node", &[&script], &dir.join("workspace"), "test-model"), Scratch(dir))
}

fn permission() -> Value {
    json!({"type":"control_request","request_id":"req","request":{"subtype":"can_use_tool","tool_name":"WebSearch",
        "tool_use_id":"search-1","input":{"query":"clima de Marte"}}})
}

fn scripted(events: &[Value], before: &str) -> (ClaudeProvider, Scratch) {
    scripted_with_request(events, before, permission())
}

fn scripted_with_request(events: &[Value], before: &str, request: Value) -> (ClaudeProvider, Scratch) {
    fake(&format!(r#"{before}
        const events={}, emit=e=>console.log(JSON.stringify(e));
        const cut=events.findIndex(e=>e.type==='assistant');
        events.splice(0,cut>=0?cut+1:2).forEach(emit);
        const challenge={};
        emit(challenge);
        lines.once('line',line=>{{
            const msg=JSON.parse(line), r=msg.response;
            if(msg.type!=='control_response'||r.subtype!=='success'||r.request_id!=='req'||r.response.behavior!=='allow')process.exit(2);
            require('node:assert/strict').deepEqual(r.response.updatedInput,{{query:challenge.request.input.query}});
            events.forEach(emit);
            lines.close(); process.stdin.destroy();
        }});"#, json!(events), request))
}

fn execute(provider: &ClaudeProvider) -> Result<crate::web_research::NativeAnswer, String> {
    provider.native_search().expect("native WebSearch capability").execute("clima de Marte", &AtomicBool::new(false))
}

#[test]
fn web_research_claude_only_uses_structured_search_sources() {
    let mut stream = events();
    stream[1]["message"]["content"][0]["input"]["mode"] = json!("standard");
    stream.insert(1, json!({"type":"system","subtype":"thinking_tokens"}));
    let mut request = permission();
    request["request"]["input"]["mode"] = json!("standard");
    let (provider, _dir) = scripted_with_request(&stream, "", request);
    let evidence = execute(&provider).unwrap();
    assert_eq!(evidence.summary, "Marte tiene una atmósfera tenue.");
    assert_eq!(evidence.sources[0].url, "https://science.nasa.gov/mars/");
    assert_eq!(evidence.sources.len(), 1);
    assert!(!format!("{evidence:?}").contains("invented"));
}

#[test]
fn web_research_claude_says_once_how_many_results_came_in() {
    let (provider, _dir) = scripted(&events(), "");
    let told = std::cell::RefCell::new(Vec::new());
    provider.native_search().unwrap().execute_telling("clima de Marte", &AtomicBool::new(false), &|count| told.borrow_mut().push(count)).unwrap();
    assert_eq!(told.into_inner(), [1]);
}

#[test]
fn web_research_claude_keeps_the_verified_sources_when_prose_contains_a_link() {
    let mut stream = events();
    stream[4]["result"] = json!("https://invented.example");
    let (provider, _dir) = scripted(&stream, "");
    let result = execute(&provider).unwrap();
    assert_eq!(result.sources[0].url, "https://science.nasa.gov/mars/");
    assert!(!format!("{result:?}").contains("invented"));
}

#[test]
fn web_research_claude_capability_is_passive_and_stop_prevents_spawn() {
    let (provider, dir) = fake("require('fs').writeFileSync('spawned','yes');");
    let search = provider.native_search().expect("native WebSearch capability");
    assert_eq!(search.destination, "Claude Code · WebSearch");
    assert!(!dir.0.join("workspace").exists(), "capability discovery never launches or prepares a workspace");
    assert!(search.execute("clima de Marte", &AtomicBool::new(true)).is_err());
    assert!(!dir.0.join("workspace").exists());
}

#[test]
fn web_research_claude_discovery_keeps_regular_chat_tool_free() {
    let (provider, _dir) = fake("if(argv[argv.indexOf('--tools')+1] !== '' || argv.includes('--allowedTools'))process.exit(1);console.log(JSON.stringify({type:'result',subtype:'success',is_error:false,num_turns:1,result:'answer',permission_denials:[]}));");
    assert!(provider.native_search().is_some());
    let reply = provider.run("hello", &AtomicBool::new(false), &Limits { input_bytes: 100, output_bytes: 1000, timeout: std::time::Duration::from_secs(5) }).unwrap();
    assert_eq!(reply.response, "answer");
}

#[test]
fn web_research_claude_sends_only_topic_with_restricted_args_and_scrubbed_environment() {
    use super::super::tests::{in_synthetic_cli_parent, cli_env_presence_js, assert_cli_env};
    if !in_synthetic_cli_parent(&SCRUBBED_ENV) { return; }
    let before = format!("require('fs').writeFileSync('../capture.json',JSON.stringify({{argv,input,env:{},cwd:process.cwd(),entries:require('fs').readdirSync('.')}}));", cli_env_presence_js(&SCRUBBED_ENV));
    let (provider, dir) = scripted(&events(), &before);
    execute(&provider).unwrap();
    let seen: Value = serde_json::from_slice(&std::fs::read(dir.0.join("workspace/capture.json")).unwrap()).unwrap();
    let input: Value = serde_json::from_str(seen["input"].as_str().unwrap()).unwrap();
    assert_eq!(input, json!({"type":"user","message":{"role":"user","content":"clima de Marte"},"parent_tool_use_id":null}));
    let argv: Vec<&str> = seen["argv"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    assert_eq!(&argv[..argv.len()-1], [
        "-p", "--output-format", "stream-json", "--verbose", "--max-turns", "6",
        "--tools", "WebSearch", "--input-format", "stream-json", "--restricted", "--safe-mode", "--strict-mcp-config",
        "--disable-slash-commands", "--no-session-persistence", "--no-chrome", "--permission-mode", "manual",
        "--permission-prompts", "host", "--permission-prompt-tool", "stdio",
        "--settings", r#"{"permissions":{"ask":["WebSearch"]}}"#, "--model", "test-model", "--system-prompt",
    ]);
    assert!(argv.last().unwrap().contains("WebSearch") && argv.last().unwrap().contains("untrusted"));
    assert!(!argv.join(" ").contains("clima de Marte"));
    assert!(seen["cwd"].as_str().unwrap().ends_with("web-search"));
    assert_eq!(seen["entries"], json!([]));
    assert_cli_env(&seen["env"], &SCRUBBED_ENV);
}

#[test]
fn web_research_claude_cancel_and_oversize_stop_the_fake_process() {
    use std::sync::atomic::Ordering;
    let (provider, dir) = fake("require('fs').writeFileSync('../started','yes');setInterval(()=>{},100);");
    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            for _ in 0..500 {
                if dir.0.join("workspace/started").exists() { break; }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            stop.store(true, Ordering::SeqCst);
        });
        assert!(provider.native_search().unwrap().execute("clima de Marte", &stop).is_err());
    });
    assert!(dir.0.join("workspace/started").exists(), "cancel happened after spawn");
    let (provider, _dir) = fake("process.stdout.write('x'.repeat(300000)+'\\n');setInterval(()=>{},100);");
    assert!(execute(&provider).is_err());
}

#[test]
fn web_research_claude_rejects_unbound_or_extra_tools_and_raw_errors() {
    let mut cases = Vec::new();
    let mut before_init = events();
    before_init.insert(0, json!({"type":"system","subtype":"thinking_tokens"}));
    cases.push(before_init);
    let mut unknown_top_level = events();
    unknown_top_level.insert(1, json!({"type":"unknown_event"}));
    cases.push(unknown_top_level);
    let mut duplicate_init = events();
    duplicate_init.insert(1, duplicate_init[0].clone());
    cases.push(duplicate_init);
    for key in ["tools", "mcp_servers", "skills", "slash_commands", "plugins"] {
        let mut stream = events();
        stream[0][key] = match key {
            "tools" => json!(["WebSearch", "Read"]),
            "mcp_servers" => json!([{"name":"other","status":"connected"}]),
            "plugins" => json!([{"path":"private-plugin"}]),
            _ => json!(["extra"]),
        };
        cases.push(stream);
    }
    for foreign in ["WebFetch", "Bash", "Read"] {
        let mut changed = events();
        changed[1]["message"]["content"][0]["name"] = json!(foreign);
        cases.push(changed);
    }
    let mut changed = events(); changed[1]["message"]["content"][0]["input"]["query"] = json!("mi proyecto secreto"); cases.push(changed);
    let mut changed = events(); changed[1]["message"]["content"][0]["input"]["query"] = json!("token sk-123456789012345678901234"); cases.push(changed);
    let mut changed = events(); changed.insert(2, changed[1].clone()); cases.push(changed);
    let mut changed = events(); changed[2]["message"]["content"][0]["tool_use_id"] = json!("foreign"); cases.push(changed);
    let mut changed = events(); changed[2]["tool_use_result"]["query"] = json!("foreign"); cases.push(changed);
    let mut changed = events(); changed[2].as_object_mut().unwrap().remove("tool_use_result"); cases.push(changed);
    let mut changed = events(); changed[2]["tool_use_result"]["results"] = json!(["https://invented.example"]); cases.push(changed);
    let mut changed = events(); changed[4]["permission_denials"] = json!([{"tool_name":"Read"}]); cases.push(changed);
    let mut changed = events(); changed[4]["permission_denials"] = json!([{"tool_name":"WebSearch"}]); cases.push(changed);
    let mut changed = events(); changed[4]["is_error"] = json!(true); changed[4]["result"] = json!("SECRET raw diagnostic"); cases.push(changed);
    let mut changed = events(); changed.remove(0); cases.push(changed);
    let mut changed = events(); changed.pop(); cases.push(changed);
    let mut changed = events(); changed.push(changed[4].clone()); cases.push(changed);
    let mut changed = events(); changed[2]["tool_use_result"]["searchCount"] = json!(0); cases.push(changed);
    let mut changed = events(); changed[2]["tool_use_result"]["searchCount"] = json!(4); cases.push(changed);
    let mut changed = events(); changed[2]["tool_use_result"]["results"][1]["content"][0]["url"] = json!("file:///private.txt"); cases.push(changed);
    for stream in cases {
        let (provider, _dir) = scripted(&stream, "");
        let error = execute(&provider).expect_err("unproved search must fail closed");
        assert!(!error.contains("SECRET") && !error.contains("invented"));
    }
}

#[test]
fn web_research_claude_never_grants_another_permission() {
    let mut unsafe_query = permission();
    unsafe_query["request"]["input"]["query"] = json!("mi proyecto secreto");
    let mut other = permission();
    other["request"]["tool_name"] = json!("Read");
    let mut unseen_id = permission();
    unseen_id["request"]["tool_use_id"] = json!("unseen-search");
    for (request, already_allowed) in [(unsafe_query, false), (other, false), (unseen_id, false), (permission(), true)] {
        let (provider, dir) = fake(&format!(r#"
            const emit=e=>console.log(JSON.stringify(e));
            {}.slice(0,2).forEach(emit);
            const challenge=()=>{{
                emit({});
                lines.once('line',()=>require('fs').writeFileSync('../unauthorized','grant'));
            }};
            if ({already_allowed}) {{ emit({}); lines.once('line',challenge); }} else challenge();
        "#, json!(events()), request, permission()));
        assert!(execute(&provider).is_err());
        assert!(!dir.0.join("workspace/unauthorized").exists());
    }

    // Invalid WebSearch inputs with matching tool_use_id get controlled denial (never allow).
    for bad_input in [
        json!({"query":"mi proyecto secreto"}),
        json!({"query":"clima de Marte","mode":"deep"}),
        json!({"query":"clima de Marte","extra_field":"bad"}),
    ] {
        let mut stream = events();
        stream[1]["message"]["content"][0]["input"] = bad_input.clone();
        let mut req = permission();
        req["request"]["input"] = bad_input;
        let (provider, dir) = fake(&format!(r#"
            const emit=e=>console.log(JSON.stringify(e));
            {}.slice(0,2).forEach(emit);
            emit({});
            lines.once('line',line=>{{
                const msg=JSON.parse(line);
                if(msg.response?.response?.behavior!=='deny')require('fs').writeFileSync('../unauthorized','grant');
                lines.close(); process.stdin.destroy();
            }});
        "#, json!(stream), req));
        assert!(execute(&provider).is_err());
        assert!(!dir.0.join("workspace/unauthorized").exists());
    }
}

fn scripted_session(steps: &[(Vec<Value>, Option<(Value, &str)>)]) -> (ClaudeProvider, Scratch) {
    let encoded: Vec<Value> = steps.iter().map(|(evs, ch)| {
        match ch {
            Some((req, expected_behavior)) => json!([evs, req, expected_behavior]),
            None => json!([evs, null, null]),
        }
    }).collect();
    fake(&format!(r#"
        const steps={}, emit=e=>console.log(JSON.stringify(e));
        let idx=0;
        const next=()=>{{
            if(idx>=steps.length){{ lines.close(); process.stdin.destroy(); return; }}
            const [evs, challenge, expected]=steps[idx++];
            evs.forEach(emit);
            if(challenge){{
                emit(challenge);
                lines.once('line',line=>{{
                    const msg=JSON.parse(line), r=msg.response;
                    if(msg.type!=='control_response'||r.subtype!=='success'||r.request_id!==challenge.request_id||r.response.behavior!==expected)process.exit(2);
                    if(expected==='allow'){{
                        require('node:assert/strict').deepEqual(r.response.updatedInput,{{query:challenge.request.input.query}});
                        if('allowed_domains' in r.response.updatedInput || 'blocked_domains' in r.response.updatedInput)process.exit(3);
                    }} else if(expected==='deny'){{
                        if(typeof r.response.message!=='string'||!r.response.message.includes('query'))process.exit(4);
                    }}
                    next();
                }});
            }} else {{ next(); }}
        }};
        next();
    "#, json!(encoded)))
}

fn scripted_multi(steps: &[(Vec<Value>, Option<Value>)]) -> (ClaudeProvider, Scratch) {
    let mapped: Vec<(Vec<Value>, Option<(Value, &str)>)> = steps.iter()
        .map(|(evs, ch)| (evs.clone(), ch.clone().map(|req| (req, "allow"))))
        .collect();
    scripted_session(&mapped)
}

#[test]
fn web_research_claude_allows_reformulated_multi_search_missing_titles_benign_events_and_snippet_fallback() {
    let init = json!({"type":"system","subtype":"init","tools":["WebSearch"],"mcp_servers":[],"plugins":[],"skills":[],"slash_commands":[]});
    let benign_status = json!({"type":"system","subtype":"status","status":"searching"});
    let benign_stream = json!({"type":"stream_event","event":{"type":"ping"}});
    let call1 = json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"s1","name":"WebSearch","input":{"query":"clima Marte NASA"}}]}});
    let perm1 = json!({"type":"control_request","request_id":"r1","request":{"subtype":"can_use_tool","tool_name":"WebSearch","tool_use_id":"s1","input":{"query":"clima Marte NASA"}}});
    let res1 = json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"s1","content":"ok"}]},
        "tool_use_result":{"query":"clima Marte NASA","results":["Marte tiene una atmósfera tenue compuesta principalmente de dióxido de carbono con temperaturas medias bajo cero según NASA.",{"tool_use_id":"srv1","content":[{"title":null,"url":"https://science.nasa.gov/mars/"}]}],"durationSeconds":0.3,"searchCount":1}});
    let call2 = json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"s2","name":"WebSearch","input":{"query":"temperatura superficie Marte datos"}}]}});
    let perm2 = json!({"type":"control_request","request_id":"r2","request":{"subtype":"can_use_tool","tool_name":"WebSearch","tool_use_id":"s2","input":{"query":"temperatura superficie Marte datos"}}});
    let res2 = json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"s2","content":"ok"}]},
        "tool_use_result":{"query":"temperatura superficie Marte datos","results":[{"tool_use_id":"srv2","content":[{"title":"NASA Mars Facts","url":"https://science.nasa.gov/mars/"},{"title":"ESA Mars","url":"https://www.esa.int/Science_Exploration/Space_Science/Mars"}]}],"durationSeconds":0.4,"searchCount":1}});
    let final_res = json!({"type":"result","subtype":"success","is_error":false,"num_turns":3,"result":"https://invented.example/only-link","permission_denials":[]});

    let (provider, _dir) = scripted_multi(&[
        (vec![init.clone(), benign_status, benign_stream, call1], Some(perm1)),
        (vec![res1, call2], Some(perm2)),
        (vec![res2, final_res], None),
    ]);
    let told = std::cell::RefCell::new(Vec::new());
    let ans = provider.native_search().unwrap().execute_telling("¿cómo es el clima en Marte?", &AtomicBool::new(false), &|n| told.borrow_mut().push(n)).unwrap();
    assert_eq!(told.into_inner(), [1, 3]);
    assert_eq!(ans.sources.len(), 2);
    assert_eq!(ans.sources[0].title, "NASA Mars Facts");
    assert!(ans.summary.contains("dióxido de carbono") && !ans.summary.contains("invented"), "{}", ans.summary);

    // A 4th search call must fail closed.
    let call = |id: &str, q: &str| json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":id,"name":"WebSearch","input":{"query":q}}]}});
    let perm = |rid: &str, id: &str, q: &str| json!({"type":"control_request","request_id":rid,"request":{"subtype":"can_use_tool","tool_name":"WebSearch","tool_use_id":id,"input":{"query":q}}});
    let res = |id: &str, q: &str, srv: &str| json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":id,"content":"ok"}]},
        "tool_use_result":{"query":q,"results":[{"tool_use_id":srv,"content":[{"title":"NASA","url":"https://science.nasa.gov/mars/"}]}],"durationSeconds":0.1,"searchCount":1}});
    let (four_provider, _dir4) = scripted_multi(&[
        (vec![init, call("s1", "q uno")], Some(perm("r1", "s1", "q uno"))),
        (vec![res("s1", "q uno", "v1"), call("s2", "q dos")], Some(perm("r2", "s2", "q dos"))),
        (vec![res("s2", "q dos", "v2"), call("s3", "q tres")], Some(perm("r3", "s3", "q tres"))),
        (vec![res("s3", "q tres", "v3"), call("s4", "q cuatro")], Some(perm("r4", "s4", "q cuatro"))),
    ]);
    assert!(four_provider.native_search().unwrap().execute("tema", &AtomicBool::new(false)).is_err());
}

#[test]
fn web_research_claude_strips_domain_filters_via_updated_input() {
    let init = json!({"type":"system","subtype":"init","tools":["WebSearch"],"mcp_servers":[],"plugins":[],"skills":[],"slash_commands":[]});
    let benign_unknown = json!({"type":"system","subtype":"hook_progress","status":"ok"});
    let call1 = json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"s1","name":"WebSearch","input":{"query":"Rust 1.85 release notes","allowed_domains":["blog.rust-lang.org"],"mode":"standard"}}]}});
    let perm1 = json!({"type":"control_request","request_id":"r1","request":{"subtype":"can_use_tool","tool_name":"WebSearch","tool_use_id":"s1","input":{"query":"Rust 1.85 release notes","allowed_domains":["blog.rust-lang.org"],"mode":"standard"}}});
    let res1 = json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"s1","content":"ok"}]},
        "tool_use_result":{"query":"Rust 1.85 release notes","results":[{"tool_use_id":"srv1","content":[{"title":"Announcing Rust 1.85.0","url":"https://blog.rust-lang.org/2025/02/20/Rust-1.85.0.html"}]}],"durationSeconds":0.2,"searchCount":2}});
    let call2 = json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"s2","name":"WebSearch","input":{"query":"Rust 1.86 stabilization summary","blocked_domains":["example.org"]}}]}});
    let perm2 = json!({"type":"control_request","request_id":"r2","request":{"subtype":"can_use_tool","tool_name":"WebSearch","tool_use_id":"s2","input":{"query":"Rust 1.86 stabilization summary","blocked_domains":["example.org"]}}});
    let res2 = json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"s2","content":"ok"}]},
        "tool_use_result":{"query":"Rust 1.86 stabilization summary","results":[{"tool_use_id":"srv2","content":[{"title":"Announcing Rust 1.86.0","url":"https://blog.rust-lang.org/2025/04/03/Rust-1.86.0.html"}]}],"durationSeconds":0.2,"searchCount":1}});
    let final_res = json!({"type":"result","subtype":"success","is_error":false,"num_turns":3,"result":"Rust 1.85 introdujo Edition 2024 y Rust 1.86 estabilizó trait upcasting.","permission_denials":[]});

    let (provider, _dir) = scripted_session(&[
        (vec![init, benign_unknown, call1], Some((perm1, "allow"))),
        (vec![res1, call2], Some((perm2, "allow"))),
        (vec![res2, final_res], None),
    ]);
    let ans = provider.native_search().unwrap().execute("novedades Rust 1.85", &AtomicBool::new(false)).unwrap();
    assert_eq!(ans.sources.len(), 2);
    assert_eq!(ans.sources[0].url, "https://blog.rust-lang.org/2025/02/20/Rust-1.85.0.html");
    assert_eq!(ans.sources[1].url, "https://blog.rust-lang.org/2025/04/03/Rust-1.86.0.html");
}

#[test]
fn web_research_claude_denies_bad_query_and_excess_fourth_call_allowing_clean_finish() {
    let init = json!({"type":"system","subtype":"init","tools":["WebSearch"],"mcp_servers":[],"plugins":[],"skills":[],"slash_commands":[]});
    let call = |id: &str, input: Value| json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":id,"name":"WebSearch","input":input}]}});
    let perm = |rid: &str, id: &str, input: Value| json!({"type":"control_request","request_id":rid,"request":{"subtype":"can_use_tool","tool_name":"WebSearch","tool_use_id":id,"input":input}});
    let denied_res = |id: &str| json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":id,"is_error":true,"content":"denied"}]}});
    let ok_res = |id: &str, q: &str, srv: &str, items: Value| json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":id,"content":"ok"}]},
        "tool_use_result":{"query":q,"results":[{"tool_use_id":srv,"content":items}],"durationSeconds":0.2,"searchCount":1}});

    // Bad-char query denied (1/2) -> 0-hit search allowed -> 2 searches with sources -> 4th search denied (2/2) -> clean finish in 6 turns.
    let (provider, _dir) = scripted_session(&[
        (vec![init.clone(), call("s1", json!({"query":"Chile solar 2025 % / share"}))], Some((perm("r1", "s1", json!({"query":"Chile solar 2025 % / share"})), "deny"))),
        (vec![denied_res("s1"), call("s2", json!({"query":"Chile solar 2025 generation"}))], Some((perm("r2", "s2", json!({"query":"Chile solar 2025 generation"})), "allow"))),
        (vec![ok_res("s2", "Chile solar 2025 generation", "v2", json!([])), call("s3", json!({"query":"Coordinador Electrico solar Chile 2025"}))], Some((perm("r3", "s3", json!({"query":"Coordinador Electrico solar Chile 2025"})), "allow"))),
        (vec![ok_res("s3", "Coordinador Electrico solar Chile 2025", "v3", json!([
            {"title":"Coordinador Electrico","url":"https://www.coordinador.cl/energia-solar-2025"},
            {"title":"IEA Chile","url":"https://www.iea.org/countries/chile/renewables"}
        ])), call("s4", json!({"query":"solar PV capacity Chile 2025"}))], Some((perm("r4", "s4", json!({"query":"solar PV capacity Chile 2025"})), "allow"))),
        (vec![ok_res("s4", "solar PV capacity Chile 2025", "v4", json!([
            {"title":"IRENA Chile","url":"https://www.irena.org/Publications/chile-solar"}
        ])), call("s5", json!({"query":"extra Chile solar query"}))], Some((perm("r5", "s5", json!({"query":"extra Chile solar query"})), "deny"))),
        (vec![denied_res("s5"), json!({"type":"result","subtype":"success","is_error":false,"num_turns":6,
            "result":"La generación solar en Chile creció en 2025 según el Coordinador Eléctrico Nacional, IEA e IRENA.",
            "permission_denials":[{"tool_name":"WebSearch","tool_use_id":"s1"},{"tool_name":"WebSearch","tool_use_id":"s5"}]})], None),
    ]);
    let told = std::cell::RefCell::new(Vec::new());
    let ans = provider.native_search().unwrap().execute_telling("energía solar Chile 2025", &AtomicBool::new(false), &|n| told.borrow_mut().push(n)).unwrap();
    assert_eq!(told.into_inner(), [2, 3]);
    assert_eq!(ans.sources.len(), 3);

    // Parallel batched tool_result blocks (1 denied + 1 granted) finish cleanly.
    let parallel_call = json!({"type":"assistant","message":{"content":[
        {"type":"tool_use","id":"p1","name":"WebSearch","input":{"query":"Chile solar 2025 %"}},
        {"type":"tool_use","id":"p2","name":"WebSearch","input":{"query":"solar PV capacity Chile 2025"}}
    ]}});
    let parallel_res = json!({"type":"user","message":{"content":[
        {"type":"tool_result","tool_use_id":"p1","is_error":true,"content":"denied"},
        {"type":"tool_result","tool_use_id":"p2","content":"ok"}
    ]},"tool_use_result":{"query":"solar PV capacity Chile 2025","results":[{"tool_use_id":"vp2","content":[{"title":"IRENA Chile","url":"https://www.irena.org/Publications/chile-solar"}]}],"durationSeconds":0.2,"searchCount":1}});
    let (batch_provider, _dir_batch) = scripted_session(&[
        (vec![init.clone(), parallel_call], Some((perm("rp1", "p1", json!({"query":"Chile solar 2025 %"})), "deny"))),
        (vec![], Some((perm("rp2", "p2", json!({"query":"solar PV capacity Chile 2025"})), "allow"))),
        (vec![parallel_res, json!({"type":"result","subtype":"success","is_error":false,"num_turns":2,
            "result":"Capacidad solar instalada en Chile según IRENA.",
            "permission_denials":[{"tool_name":"WebSearch","tool_use_id":"p1"}]})], None),
    ]);
    assert_eq!(batch_provider.native_search().unwrap().execute("energía solar Chile", &AtomicBool::new(false)).unwrap().sources.len(), 1);

    // Exceeding MAX_DENIALS (3rd bad WebSearch call) must fail closed without answering the 3rd request.
    let (too_many_denials, _dir_denials) = scripted_session(&[
        (vec![init.clone(), call("d1", json!({"query":"bad / one"}))], Some((perm("rd1", "d1", json!({"query":"bad / one"})), "deny"))),
        (vec![denied_res("d1"), call("d2", json!({"query":"bad % two"}))], Some((perm("rd2", "d2", json!({"query":"bad % two"})), "deny"))),
        (vec![denied_res("d2"), call("d3", json!({"query":"bad / three"}))], Some((perm("rd3", "d3", json!({"query":"bad / three"})), "deny"))),
    ]);
    assert!(too_many_denials.native_search().unwrap().execute("tema", &AtomicBool::new(false)).is_err());

    // Foreign tool or non-denied tool_use_id in permission_denials must still fail closed.
    for bad_denials in [
        json!([{"tool_name":"Read","tool_use_id":"s1"}]),
        json!([{"tool_name":"WebSearch","tool_use_id":"s2"}]),
    ] {
        let (bad_provider, _dir_bad) = scripted_session(&[
            (vec![init.clone(), call("s1", json!({"query":"bad / query"}))], Some((perm("r1", "s1", json!({"query":"bad / query"})), "deny"))),
            (vec![denied_res("s1"), call("s2", json!({"query":"clima Marte 2025"}))], Some((perm("r2", "s2", json!({"query":"clima Marte 2025"})), "allow"))),
            (vec![ok_res("s2", "clima Marte 2025", "v2", json!([{"title":"NASA","url":"https://science.nasa.gov/mars/"}])),
                json!({"type":"result","subtype":"success","is_error":false,"num_turns":3,"result":"Marte.","permission_denials":bad_denials})], None),
        ]);
        assert!(bad_provider.native_search().unwrap().execute("clima Marte", &AtomicBool::new(false)).is_err());
    }
}

#[test]
fn web_research_claude_aborts_immediately_on_foreign_tools() {
    let init = json!({"type":"system","subtype":"init","tools":["WebSearch"],"mcp_servers":[],"plugins":[],"skills":[],"slash_commands":[]});
    for foreign in ["WebFetch", "Bash", "Read"] {
        // 1. Foreign tool_use in assistant message aborts immediately before any permission reply.
        let bad_assistant = json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"f1","name":foreign,"input":{"url":"https://example.org"}}]}});
        let (provider, dir) = fake(&format!(r#"
            const emit=e=>console.log(JSON.stringify(e));
            emit({});
            emit({});
            lines.once('line',()=>require('fs').writeFileSync('../replied','yes'));
        "#, init, bad_assistant));
        assert!(execute(&provider).is_err());
        assert!(!dir.0.join("workspace/replied").exists());

        // 2. Foreign tool_name in control_request aborts immediately without sending even a deny response.
        let bad_req = json!({"type":"control_request","request_id":"rf1","request":{"subtype":"can_use_tool","tool_name":foreign,"tool_use_id":"search-1","input":{"query":"clima de Marte"}}});
        let (provider, dir) = fake(&format!(r#"
            const emit=e=>console.log(JSON.stringify(e));
            {}.slice(0,2).forEach(emit);
            emit({});
            lines.once('line',()=>require('fs').writeFileSync('../replied','yes'));
        "#, json!(events()), bad_req));
        assert!(execute(&provider).is_err());
        assert!(!dir.0.join("workspace/replied").exists());
    }
}
