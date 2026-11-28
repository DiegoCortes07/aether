//! AETHER-only local reads. Legacy lookups and action/project confinement stay unchanged.
use super::*;
use std::{fs::{File, OpenOptions}, io::Read};
const REFUSED: &str = "lectura local no disponible o ruta no permitida";
pub(crate) struct Outcome { pub text: String, pub summary: String, pub ok: bool, pub outside_reads: u64 }
struct Reader<'a> { known: Vec<PathBuf>, memory: Option<&'a Memory>, outside_reads: u64, outside_audits: u64, remaining_entries: usize }

/// Accept only ordinary absolute local paths. Check names before and after canonicalization.
fn permitted(path: &Path, internal: bool) -> bool {
    let raw=path.to_string_lossy();
    let text=if internal {raw.strip_prefix("\\\\?\\").filter(|s|s.as_bytes().get(1)==Some(&b':')).unwrap_or(&raw)} else {&raw};
    let normalized=text.replace('\\',"/");
    if !path.is_absolute() || normalized.starts_with("//") || text.chars().any(char::is_control) {return false;}
    #[cfg(windows)] {
        let bytes=text.as_bytes();
        if bytes.get(1)==Some(&b':') && crate::terminal::win::is_remote_drive(bytes[0] as char) {return false;}
    }
    for (i,name) in normalized.split('/').enumerate() {
        if name.is_empty() || name=="." {continue;}
        if i==0 && name.len()==2 && name.as_bytes()[0].is_ascii_alphabetic() && name.ends_with(':') {continue;}
        if name==".." || name.contains(':') || name.trim_end_matches(['.',' '])!=name
            || secretish(name) || secret_dir(name) {return false;}
    }
    !agent_data_path(Path::new(text))
}
fn plain(path: &Path) -> bool {
    let Ok(metadata)=std::fs::symlink_metadata(path) else {return false;};
    if metadata.file_type().is_symlink() {return false;}
    #[cfg(windows)] {use std::os::windows::fs::MetadataExt;if metadata.file_attributes() & 0x400 != 0 {return false;}}
    true
}
fn resolve_local(path: &Path) -> Result<PathBuf,String> {
    if !permitted(path,false) {return Err(REFUSED.into());}
    let mut prefix=PathBuf::new();
    for component in path.components() {
        prefix.push(component.as_os_str());
        if matches!(component,Component::Normal(_)) && !plain(&prefix) {return Err(REFUSED.into());}
    }
    let real=path.canonicalize().map_err(|_|REFUSED)?;
    if !permitted(&real,true) {return Err(REFUSED.into());}Ok(real)
}
/// Verify the opened object, not merely a pathname checked before opening it.
#[cfg(windows)]
fn opened_path(file: &File, _: &Path) -> Result<PathBuf,String> {
    use std::{ffi::{c_void,OsString},os::windows::{ffi::OsStringExt,io::AsRawHandle}};
    #[link(name="kernel32")]
    unsafe extern "system" {fn GetFinalPathNameByHandleW(handle:*mut c_void,path:*mut u16,len:u32,flags:u32)->u32;}
    let mut text=vec![0u16;32768];
    let len=unsafe {GetFinalPathNameByHandleW(file.as_raw_handle(),text.as_mut_ptr(),text.len() as u32,0)} as usize;
    if len==0 || len>=text.len() {return Err(REFUSED.into());}
    Ok(PathBuf::from(OsString::from_wide(&text[..len])))
}
#[cfg(not(windows))]
fn opened_path(file: &File, path: &Path) -> Result<PathBuf,String> {
    use std::os::unix::fs::MetadataExt;
    let real=path.canonicalize().map_err(|_|REFUSED)?;
    let current=std::fs::metadata(&real).map_err(|_|REFUSED)?;let opened=file.metadata().map_err(|_|REFUSED)?;
    if current.dev()!=opened.dev() || current.ino()!=opened.ino() {return Err(REFUSED.into());}Ok(real)
}
impl Reader<'_> {
    fn outside(&self,path: &Path) -> bool { !self.known.iter().any(|root|path.starts_with(root)) }
    fn audit(&mut self,path: &Path,class: &str) -> Result<Option<String>,String> {
        if !self.outside(path) {return Ok(None);}
        let memory=self.memory.ok_or("auditoría no disponible")?;
        let id=uuid::Uuid::new_v4().to_string();
        memory.audit_insert(&crate::persistence::AuditEntry{id:id.clone(),timestamp:crate::collector::now_ms(),
            action_kind:"read_outside_project".into(),target_session:Some(class.into()),payload:String::new(),
            approved_by_user:false,execution_status:"attempted".into()}).map_err(|_|"auditoría no disponible")?;
        self.outside_audits+=1;Ok(Some(id))
    }
    fn finish(&self,id: Option<String>,ok: bool) -> Result<(),String> {
        if let Some(id)=id {self.memory.ok_or("auditoría no disponible")?.audit_update_status(&id,if ok {"ok"} else {"failed"}).map_err(|_|"auditoría no disponible")?;}
        Ok(())
    }
    fn read(&mut self,path: &Path,limit: u64) -> Result<String,String> {
        let mut options=OpenOptions::new();options.read(true);
        #[cfg(windows)] {use std::os::windows::fs::OpenOptionsExt;options.custom_flags(0x00200000).share_mode(3);}
        let file=options.open(path).map_err(|_|REFUSED)?;
        if !file.metadata().is_ok_and(|m|m.is_file()) {return Err(REFUSED.into());}
        let real=opened_path(&file,path)?;
        if !permitted(&real,true) || !plain(&real) {return Err(REFUSED.into());}
        let audit=self.audit(&real,"local_file")?;let outside=self.outside(&real);
        let mut bytes=Vec::new();let result=file.take(limit).read_to_end(&mut bytes);
        if outside && (result.is_ok() || !bytes.is_empty()) {self.outside_reads+=1;}
        self.finish(audit,result.is_ok())?;result.map_err(|_|REFUSED)?;
        if looks_binary(&bytes) {return Err("no es un archivo de texto".into());}
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
    fn list(&mut self,dir: &Path) -> Result<Vec<PathBuf>,String> {
        let audit=self.audit(dir,"local_directory")?;
        let result=std::fs::read_dir(dir);self.finish(audit,result.is_ok())?;
        let mut paths=Vec::new();
        for entry in result.map_err(|_|REFUSED)?.take(self.remaining_entries) {
            self.remaining_entries-=1;
            let Ok(entry)=entry else {continue;};let path=entry.path();
            if permitted(&path,true) && plain(&path) {paths.push(path);}
        }
        paths.sort();Ok(paths)
    }
    fn search(&mut self,root: &Path,pattern: &str) -> Result<String,String> {
        let pattern=pattern.trim().to_lowercase();
        if !(3..=100).contains(&pattern.chars().count()) {return Err("el texto a buscar debe tener entre 3 y 100 caracteres".into());}
        let mut pending=vec![(root.to_path_buf(),0)];let mut hits=Vec::new();let mut files=0;let mut entries=0;
        'walk: while let Some((dir,depth))=pending.pop() {
            if self.remaining_entries==0 {break;}
            for path in self.list(&dir)? {
                entries+=1;if entries>SEARCH_FILES {break 'walk;}
                let name=path.file_name().unwrap_or_default().to_string_lossy();
                if path.is_dir() {if depth<8 && !SKIP_DIRS.contains(&name.as_ref()) {pending.push((path,depth+1));}continue;}
                if files>=SEARCH_FILES {break 'walk;}
                if std::fs::metadata(&path).map_or(true,|m|m.len()>SEARCH_FILE_BYTES) {continue;}
                files+=1;
                let text=match self.read(&path,SEARCH_FILE_BYTES) {
                    Ok(text)=>text,Err(why) if why=="auditoría no disponible"=>return Err(why),Err(_)=>continue,
                };
                for (i,line) in text.lines().enumerate() {
                    if line.to_lowercase().contains(&pattern) {
                        hits.push(format!("{}:{}: {}",path.strip_prefix(root).unwrap_or(&path).display(),i+1,clean(line.trim(),160)));
                        if hits.len()>=SEARCH_HITS {break 'walk;}
                    }
                }
            }
        }
        Ok(if hits.is_empty() {"sin coincidencias en la búsqueda acotada; no es un inventario completo".into()} else {format!("{}\n…[búsqueda acotada; no es un inventario completo]",hits.join("\n"))})
    }
}
pub(crate) fn run(lookup: &RawLookup, known: &[String], memory: Option<&Memory>) -> Outcome {
    let mut known_project=known.iter().any(|root|root==&lookup.project) && !Path::new(&lookup.path).is_absolute();
    let known=known.iter().filter_map(|root|resolve_local(Path::new(root)).ok()).collect();
    let mut reader=Reader{known,memory,outside_reads:0,outside_audits:0,remaining_entries:SEARCH_FILES};
    let raw=Path::new(&lookup.path);
    let path=if raw.is_absolute() {raw.to_path_buf()} else {Path::new(&lookup.project).join(raw)};
    let result=resolve_local(&path).and_then(|path|{known_project=!reader.outside(&path);match lookup.kind.as_str() {
        "read_file"=>reader.read(&path,READ_BYTES),
        "list_dir"=>reader.list(&path).map(|paths|{
            let mut text=paths.iter().take(LIST_ENTRIES).map(|path|
                format!("{}{}",path.file_name().unwrap_or_default().to_string_lossy(),if path.is_dir(){"/"}else{""})).collect::<Vec<_>>().join("\n");
            if paths.len()>LIST_ENTRIES || reader.remaining_entries==0 {text.push_str("\n…[enumeración acotada]");}text
        }),
        "search"=>reader.search(&path,&lookup.pattern),_=>Err(REFUSED.into()),
    }});
    let ok=result.is_ok();let body=match result {Ok(text)=>sanitize(&text,RESULT_CHARS),Err(why)=>format!("refused: {why}")};
    let what=if known_project && reader.outside_audits==0 {
        let what=if lookup.kind=="search" {clean(&format!("\"{}\" en {}",lookup.pattern,lookup.project),160)}
            else {clean(&format!("{}{}{}",lookup.project,if lookup.path.is_empty(){""}else{" › "},lookup.path),160)};
        if let Some(memory)=memory {let _=memory.audit_insert(&crate::persistence::AuditEntry{
            id:uuid::Uuid::new_v4().to_string(),timestamp:crate::collector::now_ms(),action_kind:"lookup".into(),
            target_session:Some(format!("{} {}",lookup.kind,what)),payload:String::new(),approved_by_user:false,
            execution_status:if ok {"ok".into()} else {"refused".into()},
        });}what
    } else {"local".into()};
    Outcome{text:format!("### lookup 1 ({} {what})\n{body}\n\n",lookup.kind),summary:clean(&what,120),ok,outside_reads:reader.outside_reads}
}

// ---- Ranged / cursor `read_file` (odd/tasks/aether-project-agent-copilot.md S3) ---------------------------------------
// Opt-in through `startLine`/`endLine`/`cursor`; the legacy `run` above is untouched. Files are read through the same
// validated handle, confined to a recognized root, and returned as one JSON object that always fits the caller's budget.
use serde::Serialize;
use serde_json::Value;
use std::{collections::VecDeque, io::{Seek, SeekFrom}, sync::Mutex, time::{Duration, Instant, UNIX_EPOCH}};

/// File bytes inspected per call: `SCAN_BYTES` + 1 EOF probe + `BEHIND` bytes of redaction context stay under 32 KiB.
const SCAN_BYTES: usize = 31 * 1024;
const BEHIND: usize = 512;
const JSON_CAP: usize = 8192;
const MAX_WIDTH: u64 = 200;
const MAX_LINE: u64 = 2_147_483_647;
const MAX_CURSORS: usize = 64;
const CURSOR_TTL: Duration = Duration::from_secs(1800);
/// Gap, in bytes, after which a long unbroken run offers a cut point of its own.
const FORCED_GAP: usize = 128;
const MASK: &str = "[redacted]";

/// What a ranged read hands back: the JSON for the model and whether the arguments were valid (only then is the call
/// recorded as a read).
pub(crate) struct Ranged { pub json: String, pub validated: bool }

/// A cut inside an unbroken run of text: whether the part already passed can still be a credential.
#[derive(Clone, Copy)]
struct Run { masked: bool, alpha: bool }
#[derive(Clone, Copy)]
struct Pos { offset: u64, line: u32, mid: bool, run: Option<Run>, pem: Pem }
/// Where a cut falls relative to a PEM private key block: outside, in its body, or past `-----END` awaiting the closing dashes.
#[derive(Clone, Copy, PartialEq)]
enum Pem { Out, Body, Closing }
#[derive(Clone)]
struct Entry { id: String, root: PathBuf, file: PathBuf, size: u64, mtime: u128, start: u32, end: u32, pos: Pos, at: Instant }

/// Ephemeral, bounded continuation state: the model only ever holds an opaque id, never an offset it could forge.
#[derive(Default)]
pub(crate) struct Cursors(Mutex<VecDeque<Entry>>);
impl Cursors {
    pub(crate) fn len(&self) -> usize { self.0.lock().unwrap().len() }
    fn find(&self, id: &str) -> Option<Entry> {
        let mut held = self.0.lock().unwrap();
        held.retain(|e| e.at.elapsed() < CURSOR_TTL);
        held.iter().find(|e| e.id == id).cloned()
    }
    fn issue(&self, mut entry: Entry) -> String {
        entry.id = format!("c-{}", uuid::Uuid::new_v4().simple());
        let id = entry.id.clone();
        let mut held = self.0.lock().unwrap();
        held.push_back(entry);
        while held.len() > MAX_CURSORS { held.pop_front(); }
        id
    }
}

enum Fail { Unauthorized, Denied, NotText, Io, Cursor, Stale, Budget }
fn refusal(state: &str, reason: &str) -> String { format!(r#"{{"state":"{state}","reason":"{reason}"}}"#) }
fn failure(fail: &Fail) -> String {
    match fail {
        Fail::Unauthorized | Fail::Denied => refusal("refused", "access_denied"),
        Fail::NotText => refusal("refused", "not_text"),
        Fail::Io => refusal("unavailable", "io_error"),
        Fail::Cursor => refusal("refused", "invalid_cursor"),
        Fail::Stale => refusal("refused", "stale_cursor"),
        Fail::Budget => refusal("unavailable", "page_budget"),
    }
}

/// A call asks for the ranged mode when any of its three keys is present, whatever its value.
pub(crate) fn is_ranged(args: &Value) -> bool {
    args.as_object().is_some_and(|o| ["startLine", "endLine", "cursor"].iter().any(|k| o.contains_key(*k)))
}

enum Req { Range { folder: String, path: String, start: u32, end: u32 }, Resume { folder: String, path: String, cursor: String } }
fn line_number(value: &Value) -> Option<u32> { value.as_u64().filter(|n| (1..=MAX_LINE).contains(n)).map(|n| n as u32) }
/// Pure validation: nothing here touches the disk, the audit or the cursors. The error is the public reason.
fn parse(args: &Value) -> Result<Req, &'static str> {
    let object = args.as_object().ok_or("invalid_range")?;
    let only = |keys: &[&str]| object.len() == keys.len() && object.keys().all(|k| keys.contains(&k.as_str()));
    let text = |key: &str| object.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
    if object.contains_key("cursor") && !object.contains_key("startLine") && !object.contains_key("endLine") {
        if !only(&["folder", "path", "cursor"]) { return Err("invalid_cursor"); }
        let cursor = text("cursor").filter(|c| c.len() == 34 && c.starts_with("c-") && c[2..].bytes().all(|b| b.is_ascii_hexdigit())).ok_or("invalid_cursor")?;
        return Ok(Req::Resume { folder: text("folder").ok_or("invalid_cursor")?, path: text("path").ok_or("invalid_cursor")?, cursor });
    }
    if !only(&["folder", "path", "startLine", "endLine"]) { return Err("invalid_range"); }
    let (start, end) = (line_number(&object["startLine"]).ok_or("invalid_range")?, line_number(&object["endLine"]).ok_or("invalid_range")?);
    if end < start || (end - start) as u64 + 1 > MAX_WIDTH { return Err("invalid_range"); }
    Ok(Req::Range { folder: text("folder").ok_or("invalid_range")?, path: text("path").ok_or("invalid_range")?, start, end })
}

struct Located { root: PathBuf, file: File, real: PathBuf, size: u64, mtime: u128 }
fn fingerprint(file: &File) -> Option<(u64, u128)> {
    let meta = file.metadata().ok()?;
    Some((meta.len(), meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos())))
}
/// The folder must sit inside a recognized root (never the wider read-anywhere permission) and the path inside the folder.
fn locate(folder: &str, path: &str, known: &[String]) -> Result<Located, Fail> {
    let base = Path::new(folder);
    if !base.is_absolute() { return Err(Fail::Unauthorized); }
    let root = resolve_local(base).map_err(|_| Fail::Unauthorized)?;
    if !known.iter().filter_map(|k| resolve_local(Path::new(k)).ok()).any(|k| root.starts_with(&k)) { return Err(Fail::Unauthorized); }
    let rel = Path::new(path);
    if rel.has_root() || rel.is_absolute() || !rel.components().all(|c| matches!(c, Component::Normal(_))) { return Err(Fail::Denied); }
    let joined = base.join(rel);
    if !permitted(&joined, false) { return Err(Fail::Denied); }
    let mut prefix = base.to_path_buf();
    for part in rel.components() {
        prefix.push(part.as_os_str());
        match std::fs::symlink_metadata(&prefix) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(Fail::Io),
            Err(_) => return Err(Fail::Denied),
            Ok(_) if !plain(&prefix) => return Err(Fail::Denied),
            Ok(_) => {}
        }
    }
    let real = joined.canonicalize().map_err(|_| Fail::Io)?;
    if !permitted(&real, true) || !real.starts_with(&root) { return Err(Fail::Denied); }
    if real.is_dir() { return Err(Fail::NotText); }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)] {use std::os::windows::fs::OpenOptionsExt; options.custom_flags(0x00200000).share_mode(3);}
    let file = options.open(&joined).map_err(|_| Fail::Io)?;
    if !file.metadata().is_ok_and(|m| m.is_file()) { return Err(Fail::NotText); }
    let opened = opened_path(&file, &joined).map_err(|_| Fail::Denied)?;
    if !permitted(&opened, true) || !plain(&opened) || !opened.starts_with(&root) { return Err(Fail::Denied); }
    let (size, mtime) = fingerprint(&file).ok_or(Fail::Io)?;
    Ok(Located { root, file, real: opened, size, mtime })
}

fn secret_alphabet(c: char) -> bool { c.is_ascii_alphanumeric() || "/+=_-".contains(c) }
/// Fold one more piece of an unbroken run into its state. Without the whole token a piece that could be a credential
/// (a known prefix, key=value, or hash-like alphabet) is masked; a piece with any other character cannot be.
fn advance(prev: Option<Run>, piece: &str) -> Run {
    let mut run = prev.unwrap_or_else(|| Run { masked: crate::assistant::SECRET_PREFIXES.iter().any(|(p, _)| piece.starts_with(p)), alpha: true });
    run.alpha &= piece.chars().all(secret_alphabet);
    run.masked |= run.alpha || piece.contains([':', '=']);
    run
}
/// Bytes at the start of `text` that still belong to the PEM block open in `state`, and the state after them.
fn pem_leave(state: Pem, text: &str) -> (usize, Pem) {
    let mut at = 0;
    if state == Pem::Out { return (0, Pem::Out); }
    if state == Pem::Body {
        match text.find("-----END") { Some(e) => at = e + 8, None => return (text.len(), Pem::Body) }
    }
    match text[at..].find("-----") { Some(c) => (at + c + 5, Pem::Out), None => (text.len(), Pem::Closing) }
}
/// The PEM state after `text`. A `-----BEGIN` line cut short is treated as a private key: the cut could hide its name.
fn pem_track(mut state: Pem, text: &str) -> Pem {
    let mut rest = text;
    loop {
        let (n, next) = pem_leave(state, rest);
        (state, rest) = (next, &rest[n..]);
        if state != Pem::Out { return state; }
        let Some(b) = rest.find("-----BEGIN") else { return Pem::Out };
        let line = rest[b..].lines().next().unwrap_or("");
        if line.contains("PRIVATE KEY") || !rest[b..].contains('\n') { state = Pem::Body; }
        rest = &rest[b + "-----BEGIN".len()..];
    }
}
fn cleaned(raw: &str) -> String { raw.replace("\r\n", "\n").chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).collect() }

/// The text of one page, masked. `ctx` is the file text just before the page (it ends at a delimiter); a page that
/// starts or ends inside an unbroken run is masked by the state of that run instead. Returns (text, changed, run left open).
fn render(ctx: &str, raw: &str, pem: Pem, carry: Option<Run>, forced: bool) -> (String, bool, Option<Run>) {
    let (mut out, mut rest, mut ctx, mut carry) = (String::new(), raw, ctx, carry);
    // Inside a private key opened on an earlier page nothing is shown until its footer has passed.
    if pem != Pem::Out {
        let (skipped, _) = pem_leave(pem, raw);
        (rest, ctx, carry) = (&raw[skipped..], "", None);
        if rest.is_empty() { return (out, !raw.is_empty(), None); }
    }
    let joined;
    if let Some(prev) = carry {
        let end = rest.find(crate::assistant::is_delim).unwrap_or(rest.len());
        let state = advance(Some(prev), &rest[..end]);
        out.push_str(if state.masked { MASK } else { &rest[..end] });
        // The run's own text stays as context: a key that ends here (`..._password:`) masks the value after the cut.
        let all = format!("{ctx}{}", &rest[..end]);
        let mut skip = all.len().saturating_sub(BEHIND);
        while !all.is_char_boundary(skip) { skip += 1; }
        joined = all[skip..].to_owned();
        ctx = &joined;
        rest = &rest[end..];
        if rest.is_empty() { let changed = out != raw; return (out, changed, forced.then_some(state)); }
    }
    let cut = if forced { rest.char_indices().rev().find(|(_, c)| crate::assistant::is_delim(*c)).map_or(0, |(i, c)| i + c.len_utf8()) } else { rest.len() };
    let (head, piece) = rest.split_at(cut);
    let prefix = crate::assistant::redact(ctx);
    match crate::assistant::redact(&format!("{ctx}{head}")).strip_prefix(prefix.as_str()) {
        Some(masked) => out.push_str(masked),
        None => out.push_str(MASK),
    }
    let mut left = None;
    if !piece.is_empty() {
        let state = advance(None, piece);
        out.push_str(if state.masked { MASK } else { piece });
        left = Some(state);
    }
    let changed = out != raw;
    (out, changed, left)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Lines { start_line: u32, end_line: u32 }
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Covered { start_line: u32, end_line: u32, starts_mid_line: bool, ends_mid_line: bool }
#[derive(Serialize)]
struct Page<'a> { state: &'static str, requested: Lines, covered: Option<Covered>, text: &'a str, eof: bool, next: Option<&'a str>, coverage: &'static str, reason: Option<&'static str> }

/// Bytes `context::tool_text` will see: it escapes the closing tag of its own block, one byte longer each time.
fn wire(json: &str) -> usize { json.len() + json.matches("</tool_results").count() }
const SIZING_CURSOR: &str = "c-00000000000000000000000000000000";

struct Cand { body: usize, off: usize, last_line: u32, ends_mid: bool, next_line: u32, next_mid: bool, forced: bool }

/// One page of the range from `pos`, over the bytes read at that point. `bind` keeps the continuation and returns its id.
fn page(range: (u32, u32), pos: Pos, behind: &[u8], data: &[u8], budget: usize, bind: &dyn Fn(Pos) -> String) -> Result<String, Fail> {
    let (start, end) = range;
    let requested = || Lines { start_line: start, end_line: end };
    let json = |p: Page| serde_json::to_string(&p).expect("page serializes");
    let past_eof = || json(Page { state: "ok", requested: requested(), covered: None, text: "", eof: true, next: None, coverage: "complete", reason: None });
    let eof = data.len() <= SCAN_BYTES;
    let main = &data[..data.len().min(SCAN_BYTES)];
    if main.contains(&0) { return Err(Fail::NotText); }
    let mut valid = match std::str::from_utf8(main) {
        Ok(text) => text,
        Err(e) if e.error_len().is_none() && !eof => std::str::from_utf8(&main[..e.valid_up_to()]).expect("prefix is valid"),
        Err(_) => return Err(Fail::NotText),
    };
    let mut forced_tail = false;
    if !eof {
        // End the window after a delimiter so no token is split, and never between a CR and its LF.
        let cut = valid.char_indices().rev().find(|(_, c)| *c != '\r' && crate::assistant::is_delim(*c)).map(|(i, c)| i + c.len_utf8()).filter(|c| c * 2 >= valid.len());
        match cut { Some(c) => valid = &valid[..c], None => { forced_tail = true; valid = valid.strip_suffix('\r').unwrap_or(valid); } }
        if valid.is_empty() { return Err(Fail::Budget); }
    }
    let (mut at, mut line, mut mid) = (0usize, pos.line, pos.mid);
    while line < start {
        match valid[at..].find('\n') {
            Some(k) => { at += k + 1; line += 1; mid = false; }
            None => { if at < valid.len() { mid = true; } at = valid.len(); break; }
        }
    }
    let scan_budget = |line: u32, mid: bool| -> Result<String, Fail> {
        let run = forced_tail.then(|| {
            let tail = valid.char_indices().rev().find(|(_, c)| crate::assistant::is_delim(*c)).map_or(0, |(i, c)| i + c.len_utf8());
            advance(if tail == 0 { pos.run } else { None }, &valid[tail..])
        });
        let page = |next: &str| json(Page { state: "ok", requested: requested(), covered: None, text: "", eof: false, next: Some(next), coverage: "partial", reason: Some("scan_budget") });
        // Size first: a page that cannot fit must not leave a cursor behind.
        if wire(&page(SIZING_CURSOR)) > budget { return Err(Fail::Budget); }
        let id = bind(Pos { offset: pos.offset + valid.len() as u64, line, mid, run, pem: pem_track(pos.pem, valid) });
        Ok(page(&id))
    };
    let (first_at, pem_first) = (at, pem_track(pos.pem, &valid[..at]));
    if at >= valid.len() { return if eof { Ok(past_eof()) } else { scan_budget(line, mid) }; }

    let (first_line, first_mid) = (line, mid);
    let (mut body, mut cands, mut done) = (String::new(), Vec::<Cand>::new(), false);
    while at < valid.len() && line <= end {
        let rest = &valid[at..];
        let (seg, newline) = match rest.find('\n') { Some(k) => (&rest[..k], true), None => (rest, false) };
        let text = if newline { seg.strip_suffix('\r').unwrap_or(seg) } else { seg };
        for (i, ch) in text.char_indices() {
            if ch.is_control() && ch != '\t' { continue; }
            body.push(ch);
            let gap = body.len() - cands.last().map_or(0, |c| c.body);
            let delim = crate::assistant::is_delim(ch);
            if delim || gap >= FORCED_GAP {
                cands.push(Cand { body: body.len(), off: at + i + ch.len_utf8(), last_line: line, ends_mid: true, next_line: line, next_mid: true, forced: !delim });
            }
        }
        if newline {
            body.push('\n');
            at += seg.len() + 1;
            cands.push(Cand { body: body.len(), off: at, last_line: line, ends_mid: false, next_line: line + 1, next_mid: false, forced: false });
            if line == end { done = true; break; }
            line += 1;
        } else {
            at = valid.len();
            if body.len() > cands.last().map_or(0, |c| c.body) {
                cands.push(Cand { body: body.len(), off: at, last_line: line, ends_mid: !eof, next_line: line, next_mid: !eof, forced: !eof });
            }
            if let Some(last) = cands.last_mut().filter(|_| eof) { last.ends_mid = false; }
            break;
        }
    }
    if cands.is_empty() { return if eof { Ok(past_eof()) } else { Err(Fail::NotText) }; }
    done |= eof;

    let ctx = {
        let skip = behind.iter().take_while(|b| **b & 0xC0 == 0x80).count();
        cleaned(&String::from_utf8_lossy(&behind[skip..]))
    };
    let build = |index: usize, next: &str| {
        let c = &cands[index];
        let (text, changed, run) = render(&ctx, &body[..c.body], pem_first, pos.run, c.forced);
        let last = index + 1 == cands.len();
        let finished = last && done;
        let reason = if finished { changed.then_some("redacted") } else if last { Some("scan_budget") } else { Some("page_budget") };
        let covered = Covered { start_line: first_line, end_line: c.last_line, starts_mid_line: first_mid, ends_mid_line: c.ends_mid };
        let out = json(Page { state: "ok", requested: requested(), covered: Some(covered), text: &text, eof: finished && eof && c.off == valid.len(),
            next: (!finished).then_some(next), coverage: if reason.is_some() { "partial" } else { "complete" }, reason });
        (out, run)
    };
    let fits = |index: usize| wire(&build(index, SIZING_CURSOR).0) <= budget;
    if !fits(0) { return Err(Fail::Budget); }
    let (mut lo, mut hi) = (0, cands.len() - 1);
    while lo < hi { let mid_point = (lo + hi + 1) / 2; if fits(mid_point) { lo = mid_point; } else { hi = mid_point - 1; } }
    if cands[lo].forced { if let Some(j) = (0..lo).rev().find(|j| !cands[*j].forced) { lo = j; } }
    let finished = lo + 1 == cands.len() && done;
    let (_, run) = build(lo, SIZING_CURSOR);
    let id = if finished { String::new() } else {
        let c = &cands[lo];
        bind(Pos { offset: pos.offset + c.off as u64, line: c.next_line, mid: c.next_mid, run, pem: pem_track(pem_first, &valid[first_at..c.off]) })
    };
    Ok(build(lo, &id).0)
}

fn audit_lookup(memory: Option<&Memory>, folder: &str, path: &str, status: &str) {
    let Some(memory) = memory else { return };
    let _ = memory.audit_insert(&crate::persistence::AuditEntry {
        id: uuid::Uuid::new_v4().to_string(), timestamp: crate::collector::now_ms(), action_kind: "lookup".into(),
        target_session: Some(format!("read_file {}", clean(&format!("{folder} › {path}"), 160))), payload: String::new(),
        approved_by_user: false, execution_status: status.into(),
    });
}

/// `known`: the recognized project folders. `budget`: the bytes the whole JSON may take in the model's context.
pub(crate) fn run_ranged(args: &Value, known: &[String], budget: usize, cursors: &Cursors, memory: Option<&Memory>) -> Ranged {
    let budget = budget.min(JSON_CAP);
    let invalid = |reason: &str| Ranged { json: refusal("refused", reason), validated: false };
    let request = match parse(args) { Ok(request) => request, Err(reason) => return invalid(reason) };
    let (folder, path, held, range) = match request {
        Req::Range { folder, path, start, end } => (folder, path, None, (start, end)),
        Req::Resume { folder, path, cursor } => match cursors.find(&cursor) {
            Some(entry) => (folder, path, Some(entry.clone()), (entry.start, entry.end)),
            None => return invalid("invalid_cursor"),
        },
    };
    let done = |result: Result<String, Fail>, status: &str| match result {
        Ok(json) => Ranged { json, validated: true },
        Err(fail) => {
            if !matches!(fail, Fail::Unauthorized | Fail::Cursor | Fail::Stale) { audit_lookup(memory, &folder, &path, status); }
            Ranged { json: failure(&fail), validated: !matches!(fail, Fail::Cursor) }
        }
    };
    let mut located = match locate(&folder, &path, known) { Ok(located) => located, Err(fail) => return done(Err(fail), "refused") };
    let pos = match &held {
        Some(entry) if entry.root != located.root || entry.file != located.real => return done(Err(Fail::Cursor), "refused"),
        Some(entry) if (entry.size, entry.mtime) != (located.size, located.mtime) => return done(Err(Fail::Stale), "refused"),
        Some(entry) => entry.pos,
        None => Pos { offset: 0, line: 1, mid: false, run: None, pem: Pem::Out },
    };
    let (behind, data) = {
        use std::io::Read;
        let file = &mut located.file;
        let from = pos.offset.saturating_sub(BEHIND as u64);
        let mut behind = vec![0u8; (pos.offset - from) as usize];
        let mut data = Vec::with_capacity(SCAN_BYTES + 1);
        let read = file.seek(SeekFrom::Start(from)).and_then(|_| file.read_exact(&mut behind)).and_then(|_| file.by_ref().take(SCAN_BYTES as u64 + 1).read_to_end(&mut data));
        if read.is_err() { return done(Err(Fail::Io), "failed"); }
        (behind, data)
    };
    if fingerprint(&located.file) != Some((located.size, located.mtime)) { return done(Err(if held.is_some() { Fail::Stale } else { Fail::Io }), "failed"); }
    let bind = |pos: Pos| cursors.issue(Entry { id: String::new(), root: located.root.clone(), file: located.real.clone(), size: located.size,
        mtime: located.mtime, start: range.0, end: range.1, pos, at: Instant::now() });
    let result = page(range, pos, &behind, &data, budget, &bind);
    let status = if result.is_ok() { "ok" } else { "refused" };
    if result.is_ok() { audit_lookup(memory, &folder, &path, "ok"); }
    done(result, status)
}
