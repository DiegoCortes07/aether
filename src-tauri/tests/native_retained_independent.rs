use agent_radar_lib::native_transcript::{NativeSource as N, NativeTranscriptStore as Store};
use std::{fs, path::{Path, PathBuf}, time::{SystemTime, UNIX_EPOCH}};
const ID: &str = "11111111-aaaa-4aaa-8aaa-111111111111";
const OTHER: &str = "22222222-bbbb-4bbb-8bbb-222222222222";
struct Fx(PathBuf);
impl Fx {
    fn new(tag: &str) -> Self {
        let p = std::env::temp_dir().join(format!("native-independent-{tag}-{}-{}", std::process::id(), SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        for d in ["c", "x", "a"] { fs::create_dir_all(p.join(d)).unwrap(); } Self(p)
    }
    fn put(&self, rel: &str, text: &str) -> PathBuf { let p = self.0.join(rel); fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(&p, text).unwrap(); p }
    fn store(&self) -> Store { Store::new(vec![(N::Claude,self.0.join("c")),(N::Codex,self.0.join("x")),(N::Agy,self.0.join("a"))]) }
    fn no_path(&self, text: &str) { let root = self.0.to_string_lossy(); for r in [root.to_string(), root.replace(char::from(92), "/"), root.replace(char::from(92), &char::from(92).to_string().repeat(2))] { assert!(!text.contains(&r)); } }
    fn unchanged<T>(&self, action: impl FnOnce() -> T) -> T { let before = snapshot(&self.0); let result = action(); assert_eq!(before,snapshot(&self.0),"reader changed fixtures"); result }
}
fn snapshot(p: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = vec![];
    for e in fs::read_dir(p).unwrap() { let p=e.unwrap().path(); let m=fs::symlink_metadata(&p).unwrap();
        #[cfg(windows)] { use std::os::windows::fs::MetadataExt; if m.file_attributes() & 0x400 != 0 { continue; } }
        if m.file_type().is_symlink() { continue; } if m.is_dir() { out.extend(snapshot(&p)); } else { out.push((p.clone(),fs::read(p).unwrap())); }
    } out.sort_by(|a,b|a.0.cmp(&b.0)); out
}
fn joined(f: &Fx, s: &Store, source: &str, id: &str, actor: Option<&str>, chars: usize) -> String {
    let (mut cursor,mut text)=(None,String::new());
    loop { let page=f.unchanged(||s.read(source,id,actor,cursor.take(),chars)).unwrap(); f.no_path(&page.to_string());
        let part=page["content"].as_str().unwrap(); assert!(part.chars().count()<=chars); text.push_str(part);
        if page["eof"] == true { let mut parsed=page; for line in text.lines() { parsed=line.parse().unwrap(); assert!(parsed.is_object()); } return text; }
        let next=page["next"].clone(); assert!(!next.is_null()); assert!(next["offset"].as_u64()>Some(0)); cursor=Some(next);
    }
}
#[test] // S5,S6,S10,S11,S18: real reparse points, no access outside configured roots.
fn junctions() {
    #[cfg(not(windows))] { eprintln!("SKIP junctions: Windows only"); return; }
    #[cfg(windows)] {
        use std::{os::windows::fs::MetadataExt, process::Command};
        let f=Fx::new("junction"); let sentinel="{\"text\":\"OUTSIDE_SENTINEL\"}\n";
        f.put(&format!("outside/project/{ID}.jsonl"),sentinel); f.put("outside/subs/agent-a1.jsonl",sentinel);
        f.put(&format!("outside/year/11/04/rollout-time-{ID}.jsonl"),sentinel); f.put("outside/logs/transcript.jsonl",sentinel);
        f.put(&format!("outside/root/project/{ID}.jsonl"),sentinel);
        let links=[("c/project","outside/project"),("c/normal/parent/subagents","outside/subs"),("x/2026","outside/year"),("a/conv/.system_generated/logs","outside/logs"),("alias","outside/root")];
        for (link,target) in links { let link=f.0.join(link); fs::create_dir_all(link.parent().unwrap()).unwrap();
            let win=|p: &Path|p.to_string_lossy().replace('/',&char::from(92).to_string());
            let result=Command::new("cmd.exe").args(["/D","/C","mklink","/J"]).arg(win(&link)).arg(win(&f.0.join(target))).current_dir(&f.0).output().unwrap();
            assert!(result.status.success(),"junction capability unavailable: {}",String::from_utf8_lossy(&result.stderr)); assert_ne!(fs::symlink_metadata(&link).unwrap().file_attributes() & 0x400,0);
        }
        let s=f.store(); for (src,id,actor) in [("claude",ID,None),("claude","parent",Some("a1")),("codex",ID,None),("agy","conv",None)] {
            let v=f.unchanged(||s.list(src,None,50)).unwrap(); f.no_path(&v.to_string()); assert_eq!(v["sessions"].as_array().unwrap().len(),0); assert!(!v.to_string().contains("OUTSIDE_SENTINEL"));
            let e=f.unchanged(||s.read(src,id,actor,None,100)).unwrap_err(); f.no_path(&e); assert_eq!(e,"session not found");
        }
        let alias=Store::new(vec![(N::Claude,f.0.join("alias"))]); let v=f.unchanged(||alias.list("claude",None,50)).unwrap(); assert_eq!(v["state"],"unavailable"); f.no_path(&v.to_string());
        let v=f.unchanged(||alias.read("claude",ID,None,None,100)).unwrap(); assert_eq!(v["state"],"unavailable"); f.no_path(&v.to_string()); eprintln!("executed 5 junctions, all rejected");
    }
}
#[test] // S11,S18: malformed neighbours must not break valid session discovery.
fn codex_names() {
    let f=Fx::new("names"); let valid=format!("x/2026/11/04/rollout-time-{ID}.jsonl"); f.put(&valid,"{\"n\":1}\n");
    for name in [format!("rollout-{}a.jsonl","é".repeat(20)),"rollout-2026-11-04T10-00-00-this-is-not-a-uuid-at-all-zz.jsonl".into(),format!("rollout-time-{}.jsonl",ID.replace('a',"g")),"rollout-short.jsonl".into()] { f.put(&format!("x/2026/11/04/{name}"),"{}\n"); }
    let s=f.store(); let v=f.unchanged(||s.list("codex",None,50)).unwrap(); f.no_path(&v.to_string()); assert_eq!(v["sessions"].as_array().unwrap().len(),1); assert_eq!(v["sessions"][0]["id"],ID);
    assert_eq!(joined(&f,&s,"codex",ID,None,9),"{\"n\":1}\n"); f.put(&format!("x/2026/11/05/rollout-time-{ID}.jsonl"),"{\"n\":2}\n");
    let e=f.unchanged(||s.read("codex",ID,None,None,100)).unwrap_err(); assert_eq!(e,"duplicate session id"); f.no_path(&e);
}
#[test] // S10,S11,S18: image copies, both directions across progress, benign fields/tree IDs.
fn claude_copies() {
    let f=Fx::new("claude"); let raw=concat!(
        r#"{"type":"assistant","uuid":"a1","parentUuid":"u1","message":{"content":[{"type":"tool_use","id":"c0","input":{"file_path":".env","api_key":{"parts":["LEAK_KEY",7,false]}}}]}}"#, "\n",
        r#"{"type":"progress","data":{"message":{"type":"assistant","message":{"content":[{"type":"tool_use","id":"c1","input":{"file_path":"id_rsa"}}]}}}}"#, "\n",
        r#"{"type":"progress","data":{"message":{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"c0","content":"LEAK_NESTED"}]},"toolUseResult":{"file":{"content":"LEAK_NESTED_COPY"}}}}}"#, "\n",
        r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"c1","content":"LEAK_TOP"}]},"toolUseResult":{"stdout":"LEAK_TOP_COPY"}}"#, "\n",
        r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"image-call","content":[{"type":"text","text":"benign"},{"type":"image","source":{"data":"LEAK_IMAGE_BLOCK"}}]}]},"toolUseResult":{"type":"image","file":{"base64":"LEAK_IMAGE_COPY","type":"image/png","width":1}}}"#, "\n",
        r#"{"type":"system","data":{"model":"display","provider":"ordinary","headers":{"Content-Type":"text/plain"},"password":["LEAK_PASSWORD",{"token":"LEAK_TOKEN"}]}}"#, "\n");
    let path=f.put(&format!("c/project/{ID}.jsonl"),raw); let s=f.store(); let t=joined(&f,&s,"claude",ID,None,37); assert!(!t.contains("LEAK_"));
    for keep in ["benign","display","ordinary","Content-Type","text/plain","image/png","\"width\":1","\"uuid\":\"a1\"","\"parentUuid\":\"u1\"","\"id\":\"c0\"","[image omitted]","[sensitive tool result withheld]"] { assert!(t.contains(keep),"lost {keep}"); }
    assert_eq!(fs::read_to_string(path).unwrap(),raw);
}
#[test] // S10,S11,S18: linked event/MCP/compaction copies and images, preserving metadata.
fn codex_copies() {
    let f=Fx::new("codex"); let raw=concat!(
        r#"{"type":"response_item","payload":{"type":"function_call","call_id":"c1","arguments":"{\"command\":\"cat .netrc\"}"}}"#, "\n",
        r#"{"type":"response_item","payload":{"type":"function_call_output","call_id":"c1","output":"LEAK_DIRECT"}}"#, "\n",
        r#"{"type":"event_msg","payload":{"type":"exec_command_end","call_id":"c1","stdout":"LEAK_STDOUT","stderr":"LEAK_STDERR","aggregated_output":"LEAK_AGG","formatted_output":"LEAK_FORMAT","exit_code":0}}"#, "\n",
        r#"{"type":"event_msg","payload":{"type":"mcp_tool_call_end","call_id":"c1","result":{"Ok":{"content":[{"text":"LEAK_MCP"}]}},"duration_ms":12}}"#, "\n",
        r#"{"type":"compacted","payload":{"replacement_history":[{"type":"function_call_output","call_id":"c1","output":"LEAK_OLD"},{"type":"function_call","call_id":"c2","arguments":"{\"path\":\".env\"}"},{"type":"function_call_output","call_id":"c2","output":"LEAK_NEW"}]}}"#, "\n",
        r#"{"type":"event_msg","payload":{"type":"user_message","message":"hello","images":["data:image/png;base64,LEAK_USER_IMAGE"]}}"#, "\n",
        r#"{"type":"response_item","payload":{"type":"message","content":[{"type":"input_image","image_url":"LEAK_INPUT_IMAGE"},{"type":"input_text","text":"ordinary text"}]}}"#, "\n",
        r#"{"type":"response_item","payload":{"type":"reasoning","summary":[{"text":"visible summary"}],"encrypted_content":"LEAK_ENCRYPTED"}}"#, "\n",
        r#"{"type":"event_msg","payload":{"type":"exec_command_end","call_id":"unrelated","stdout":"ordinary stdout","exit_code":1}}"#, "\n");
    f.put(&format!("x/2026/11/04/rollout-time-{ID}.jsonl"),raw); let s=f.store(); let t=joined(&f,&s,"codex",ID,None,53); assert!(!t.contains("LEAK_"));
    for keep in ["hello","ordinary text","visible summary","ordinary stdout","\"exit_code\":0","\"exit_code\":1","\"duration_ms\":12","\"call_id\":\"c1\"","[image omitted]","[sensitive tool result withheld]"] { assert!(t.contains(keep),"lost {keep}"); }
}
#[test] // S10,S11,S18: BOM, exact Unicode reconstruction, bound cursors, append and rewrite.
fn bom_pages_cursors() {
    let f=Fx::new("cursor"); let first=format!("{{\"id\":\"u1\",\"text\":\"{}\"}}\n", "é🦀".repeat(30)); let raw=first.clone()+"{\"id\":\"u2\",\"text\":\"end\"}\n";
    let path=f.put(&format!("c/project/{ID}.jsonl"), &(String::from("\u{feff}")+&raw));
    f.put(&format!("c/project/{OTHER}.jsonl"),&raw); f.put(&format!("c/project/{ID}/subagents/agent-a1.jsonl"),&raw); f.put(&format!("a/{ID}/.system_generated/logs/transcript.jsonl"),&raw);
    let s=f.store(); assert_eq!(joined(&f,&s,"claude",ID,None,7),raw); assert_eq!(joined(&f,&s,"claude",ID,Some("a1"),11),raw);
    let p=f.unchanged(||s.read("claude",ID,None,None,40)).unwrap(); let c=p["next"].clone(); assert!(!c.is_null()); assert!(c["prefix_hash"].is_string()); assert!(!p["warnings"].to_string().contains("malformed"));
    for (src,id,actor) in [("agy",ID,None),("claude",OTHER,None),("claude",ID,Some("a1"))] { let e=f.unchanged(||s.read(src,id,actor,Some(c.clone()),40)).unwrap_err(); assert_eq!(e,"invalid read cursor"); f.no_path(&e); }
    let l=f.unchanged(||s.list("claude",None,1)).unwrap(); assert!(!l["next"].is_null());
    assert_eq!(f.unchanged(||s.read("claude",ID,None,Some(l["next"].clone()),40)).unwrap_err(),"invalid read cursor");
    assert_eq!(f.unchanged(||s.list("claude",Some(c.clone()),1)).unwrap_err(),"invalid list cursor");
    let appended=raw.clone()+"{\"id\":\"u3\",\"text\":\"appended\"}\n"; fs::write(&path,String::from("\u{feff}")+&appended).unwrap();
    let mut joined=p["content"].as_str().unwrap().to_owned(); let mut cursor=Some(c.clone());
    loop { let v=f.unchanged(||s.read("claude",ID,None,cursor.take(),40)).unwrap(); f.no_path(&v.to_string()); joined.push_str(v["content"].as_str().unwrap()); if v["eof"]==true { break; } cursor=Some(v["next"].clone()); }
    assert_eq!(joined,appended); fs::write(&path,appended.replacen("u1","z1",1)).unwrap();
    let e=f.unchanged(||s.read("claude",ID,None,Some(c),40)).unwrap_err(); assert_eq!(e,"invalid or stale cursor"); f.no_path(&e);
}
