//! AETHER-only local reads. Legacy lookups and action/project confinement stay unchanged.
use super::*;
use std::{fs::{File, OpenOptions}, io::Read};
const REFUSED: &str = "lectura local no disponible o ruta no permitida";
pub(crate) struct Outcome {
    pub text: String, pub summary: String, pub ok: bool, pub outside_reads: u64,
    /// A failure's fixed cause (`diagnose`), for the tool history only: `text` keeps the public reason it always had.
    pub cause: Option<&'static str>,
    /// The relative path a failed call named, when that path passes the same name checks a read does.
    pub argument: Option<String>,
    pub stamp: Option<FileStamp>,
}
struct Reader<'a> { known: Vec<PathBuf>, memory: Option<&'a Memory>, outside_reads: u64, outside_audits: u64, remaining_entries: usize }

/// Accept only ordinary absolute local paths. Check names before and after canonicalization.
pub(super) fn permitted(path: &Path, internal: bool) -> bool {
    let raw=path.to_string_lossy();
    let text=if internal {raw.strip_prefix("\\\\?\\").filter(|s|s.as_bytes().get(1)==Some(&b':')).unwrap_or(&raw)} else {&raw};
    let normalized=text.replace('\\',"/");
    if !path.is_absolute() || normalized.starts_with("//") || text.chars().any(char::is_control) {return false;}
    if crate::platform_paths::is_unix_system_path(path) {return false;}
    #[cfg(windows)] {
        let bytes=text.as_bytes();
        if bytes.get(1)==Some(&b':') && crate::terminal::sys::is_remote_drive(bytes[0] as char) {return false;}
    }
    #[cfg(unix)]
    if crate::terminal::sys::is_remote_path(path) {return false;}
    let mut parts = normalized.split('/').enumerate().peekable();
    while let Some((i,name)) = parts.next() {
        if name.is_empty() || name=="." {continue;}
        if i==0 && name.len()==2 && name.as_bytes()[0].is_ascii_alphabetic() && name.ends_with(':') {continue;}
        if name==".." || name.contains(':') || name.trim_end_matches(['.',' '])!=name
            || secret_dir(name) || secretish_component(name, || {
                parts.peek().is_none() && path.symlink_metadata().is_ok_and(|m| m.is_file())
            }) {return false;}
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
    /// The text of the first `limit` bytes of the file, and its size on disk (0 for a document, whose text is whole
    /// or says itself where it was cut). A document (PDF, Word, spreadsheet) is read whole, through the same validated
    /// handle and audit, and extracted when `documents` holds; a search passes `false` and gets `DOCUMENT` instead.
    fn read(&mut self,path: &Path,limit: u64,documents: bool, stamp: Option<&mut Option<FileStamp>>) -> Result<(String,u64),String> {
        let mut options=OpenOptions::new();options.read(true);
        #[cfg(windows)] {use std::os::windows::fs::OpenOptionsExt;options.custom_flags(0x00200000).share_mode(3);}
        let mut file=options.open(path).map_err(|_|REFUSED)?;
        let Some(meta)=file.metadata().ok().filter(|m|m.is_file()) else {return Err(REFUSED.into());};
        let size = meta.len();
        let real=opened_path(&file,path)?;
        if !permitted(&real,true) || !plain(&real) {return Err(REFUSED.into());}
        let audit=self.audit(&real,"local_file")?;let outside=self.outside(&real);
        let before = (stamp.is_some() && !outside).then(|| fingerprint_metadata(&meta));
        let mut bytes=Vec::new();let mut result=file.by_ref().take(limit).read_to_end(&mut bytes).map(|_|());
        let kind=if result.is_ok() {super::documents::sniff(&bytes,&real)} else {None};
        if kind.is_some() && documents && size>limit && size<=super::documents::DOCUMENT_BYTES {
            result=super::documents::read_rest(std::mem::take(&mut bytes),&mut file).map(|all|bytes=all);
        }
        if outside && (result.is_ok() || !bytes.is_empty()) {self.outside_reads+=1;}
        self.finish(audit,result.is_ok())?;result.map_err(|_|REFUSED)?;
        if let (Some(stamp), Some((size, mtime))) = (stamp, before) {
            if mtime != 0 && fingerprint(&file) == before {
                *stamp = Some(FileStamp { real: real.clone(), size, mtime });
            }
        }
        if let Some(kind)=kind {
            if !documents {return Err(DOCUMENT.into());}
            if size>super::documents::DOCUMENT_BYTES {return Err(super::documents::too_large(kind,size));}
            return super::documents::extract(kind,bytes).map(|text|(text,0));
        }
        if bytes.starts_with(&[0xFF, 0xFE]) {
            return decode_utf16le_bom(&bytes).map(|text| (text, size)).ok_or_else(|| NOT_TEXT.into());
        }
        if looks_binary(&bytes) {return Err(NOT_TEXT.into());}
        Ok((String::from_utf8_lossy(&bytes).into_owned(),size))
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
    /// One page of a search below `root`: the walk is in path order, so `after` (the cursor an unfinished search
    /// names) resumes it exactly where it stopped. Nothing a search leaves out is silent: it is a later page or it is named.
    fn search(&mut self,root: &Path,pattern: &str,after: &str,room: usize) -> Result<String,String> {
        let pattern=pattern.trim().to_lowercase();
        if !(3..=100).contains(&pattern.chars().count()) {return Err("el texto a buscar debe tener entre 3 y 100 caracteres (texto literal, sin regex)".into());}
        let mut walk=Walk{root:root.to_path_buf(),pattern,after:cursor(after),room:room.saturating_sub(COVERAGE_BYTES),..Default::default()};
        self.visit(root,0,&mut walk)?;
        // What was not reviewed, with its reason: the answer may only call unread what is named here.
        let mut left=Vec::new();
        if walk.deep>0 {left.push(format!("{} carpeta(s) a más de {SEARCH_DEPTH} niveles",walk.deep));}
        for (paths,why) in [(&walk.large,format!("de más de {} MiB",SEARCH_FILE_BYTES/1024/1024)),
            (&walk.not_text,"que no son texto".to_owned()),(&walk.unread,"que no se pudieron abrir".to_owned()),
            (&walk.documents,"PDF, Word u hoja de cálculo, que la búsqueda no abre (léelos con read_file)".to_owned())] {
            if paths.is_empty() {continue;}
            let names=paths.iter().take(NAMED_FILES).map(|path|clean(path,60)).collect::<Vec<_>>().join(", ");
            left.push(format!("{} archivo(s) {why}: {names}{}",paths.len(),if paths.len()>NAMED_FILES {" y otros"} else {""}));
        }
        let left=if left.is_empty() {String::new()} else {format!("; no se revisaron {}",left.join("; "))};
        let files=walk.files;
        let coverage=match (&walk.stopped,&walk.last) {
            (Some(why),Some((path,line)))=>{
                let at=if *line==usize::MAX {slashes(path)} else {format!("{}:{line}",slashes(path))};
                format!("búsqueda sin terminar ({files} archivo(s) de texto revisados en esta página): {why}. Para seguir llama otra vez a search con la misma carpeta y el mismo patrón y \"after\": \"{at}\"{left}")
            }
            (Some(why),None)=>format!("búsqueda sin terminar: {why}{left}"),
            (None,_) if left.is_empty()=>format!("búsqueda terminada: {files} archivo(s) de texto revisados en esta página, sin límites alcanzados"),
            (None,_)=>format!("búsqueda terminada con omisiones: {files} archivo(s) de texto revisados en esta página{left}"),
        };
        Ok(if walk.hits.is_empty() {format!("sin coincidencias [{coverage}]")} else {
            format!("{}\n…[{coverage}. Cada acierto es solo un fragmento de su línea: para leer el párrafo completo usa read_file con ese archivo y \"line\" igual al número del acierto.]",walk.hits.join("\n"))
        })
    }
    /// `false` when the page is full or a limit of one call was reached: `walk.last` is then where the next one continues.
    fn visit(&mut self,dir: &Path,depth: usize,walk: &mut Walk) -> Result<bool,String> {
        let paths=self.list(dir)?;
        if self.remaining_entries==0 {walk.stopped=Some(format!("una carpeta tiene más de {LISTED_ENTRIES} entradas y no se listó entera"));return Ok(false);}
        for path in paths {
            let rel=path.strip_prefix(&walk.root).unwrap_or(&path).to_path_buf();
            let folder=path.is_dir();
            // Already covered by the pages before this one.
            let from=match &walk.after {
                Some((done,_)) if folder && (rel==*done || (rel<*done && !done.starts_with(&rel)))=>continue,
                Some((done,line)) if !folder && (rel<*done || (rel==*done && *line==usize::MAX))=>continue,
                Some((done,line)) if !folder && rel==*done=>*line,
                _=>0,
            };
            walk.entries+=1;
            if walk.entries>SEARCH_FILES {walk.stopped=Some(format!("se recorrieron {SEARCH_FILES} entradas, el máximo de una llamada"));return Ok(false);}
            let shown=slashes(&rel);
            if folder {
                let name=path.file_name().unwrap_or_default().to_string_lossy();
                if !skip_dir(&name) {
                    if depth>=SEARCH_DEPTH {walk.deep+=1;} else if !self.visit(&path,depth+1,walk)? {return Ok(false);}
                }
                walk.last=Some((rel,usize::MAX));
                continue;
            }
            let text=match std::fs::metadata(&path) {
                Ok(m) if m.len()>SEARCH_FILE_BYTES=>{walk.large.push(shown);None}
                Err(_)=>{walk.unread.push(shown);None}
                Ok(_)=>match self.read(&path,SEARCH_FILE_BYTES,false,None) {
                    Ok((text,_))=>Some(text),Err(why) if why=="auditoría no disponible"=>return Err(why),
                    Err(why)=>{match why.as_str() {NOT_TEXT=>walk.not_text.push(shown),DOCUMENT=>walk.documents.push(shown),_=>walk.unread.push(shown)}None}
                },
            };
            let Some(text)=text else {walk.last=Some((rel,usize::MAX));continue;};
            walk.files+=1;
            let shown=slashes(&rel);
            for (i,line) in text.lines().enumerate().skip(from) {
                if !line.to_lowercase().contains(&walk.pattern) {continue;}
                let hit=format!("{shown}:{}: {}",i+1,fragment(line,&walk.pattern));
                if !walk.hits.is_empty() && (walk.used+hit.len()+1>walk.room || walk.hits.len()>=PAGE_HITS) {
                    walk.stopped=Some(format!("esta página trae {} aciertos y hay más",walk.hits.len()));
                    return Ok(false);
                }
                walk.used+=hit.len()+1;walk.hits.push(hit);
                walk.last=Some((rel.clone(),i+1));
            }
            walk.last=Some((rel,usize::MAX));
        }
        Ok(true)
    }
}
/// A search in progress: what it looks for, where the pages before it stopped, and what this page found and left out.
#[derive(Default)]
struct Walk {
    root: PathBuf, pattern: String,
    /// Everything up to this file (and this line of it; `usize::MAX` = the whole entry) is already covered.
    after: Option<(PathBuf,usize)>,
    /// Bytes the hits of this page may take.
    room: usize, used: usize, hits: Vec<String>,
    entries: usize, files: usize, deep: usize,
    large: Vec<String>, not_text: Vec<String>, unread: Vec<String>,
    /// PDF, Word and spreadsheet files: a search does not extract them, `read_file` does.
    documents: Vec<String>,
    stopped: Option<String>,
    /// The last entry (and line) this page covered: the cursor of the next one.
    last: Option<(PathBuf,usize)>,
}
/// The cursor a result named: a relative path, with `:line` when the search stopped inside that file. It is only
/// compared with the paths the walk lists, never opened.
fn cursor(after: &str) -> Option<(PathBuf,usize)> {
    let after=after.trim();
    if after.is_empty() {return None;}
    Some(match after.rsplit_once(':').and_then(|(path,line)|Some((path,line.parse().ok()?))) {
        Some((path,line))=>(PathBuf::from(path),line),None=>(PathBuf::from(after),usize::MAX),
    })
}
/// A relative path as results show it: with `/`, so the model can copy it into a JSON string as it is.
fn slashes(path: &Path) -> String {path.to_string_lossy().replace('\\',"/")}
/// Folders below the searched one that a search enters.
const SEARCH_DEPTH: usize = 32;
/// Files a search names for each reason it left some out.
const NAMED_FILES: usize = 3;
/// Hits of one page of a search, when their bytes do not fill it first.
const PAGE_HITS: usize = 40;
/// What a search keeps of its result to say what it covered and how to continue.
const COVERAGE_BYTES: usize = 1_400;
/// Entries one call lists in all: a folder with more is reported, never shown as if it were whole.
const LISTED_ENTRIES: usize = 200_000;
/// The smallest result a local read is cut to, whatever the prompt has left: less than this is no page at all.
const MIN_RESULT_BYTES: usize = 2_000;
/// What the heading of a result (its kind and what it read) takes of its bytes.
const HEADING_BYTES: usize = 500;
/// One local read for AETHER, its result cut to `max_bytes`: a page that says how to ask for the next one.
pub(crate) fn run(lookup: &RawLookup, known: &[String], memory: Option<&Memory>, max_bytes: usize) -> Outcome {
    let room=max_bytes.max(MIN_RESULT_BYTES)-HEADING_BYTES;
    let mut known_project=known.iter().any(|root|root==&lookup.project) && !Path::new(&lookup.path).is_absolute();
    let known=known.iter().filter_map(|root|resolve_local(Path::new(root)).ok()).collect();
    let mut reader=Reader{known,memory,outside_reads:0,outside_audits:0,remaining_entries:LISTED_ENTRIES};
    let raw=Path::new(&lookup.path);
    let path=if raw.is_absolute() {raw.to_path_buf()} else {Path::new(&lookup.project).join(raw)};
    let mut stamp = None;
    let result=resolve_local(&path).and_then(|path|{known_project=!reader.outside(&path);match lookup.kind.as_str() {
        // A file comes back masked and cut to its page, with the notice that continues it at the end.
        "read_file"=>reader.read(&path,READ_BYTES,true,Some(&mut stamp)).and_then(|(text,bytes)|super::page(&text,lookup.line,lookup.offset,bytes,room)),
        "list_dir"=>reader.list(&path).map(|paths|{
            let names:Vec<String>=paths.iter().map(|path|format!("{}{}",path.file_name().unwrap_or_default().to_string_lossy(),if path.is_dir(){"/"}else{""})).collect();
            let skip=usize::try_from(lookup.skip).unwrap_or(usize::MAX).min(names.len());
            let (mut text,mut end)=(String::new(),skip);
            while end<names.len() && end-skip<LIST_ENTRIES && text.len()+names[end].len()+1<=room.saturating_sub(200) {text.push_str(&names[end]);text.push('\n');end+=1;}
            if skip>0 || end<names.len() {
                text.push_str(&format!("…[entradas {}–{end} de {}{}]",(skip+1).min(end),names.len(),
                    if end<names.len() {format!(": para ver las siguientes llama otra vez a list_dir con \"skip\": {end}")} else {String::new()}));
            }
            if reader.remaining_entries==0 {text.push_str(&format!("\n…[la carpeta tiene más de {LISTED_ENTRIES} entradas: no se listó entera]"));}
            sanitize(text.trim_end(),usize::MAX)
        }),
        "search"=>reader.search(&path,&lookup.pattern,&lookup.after,room).map(|text|sanitize(&text,usize::MAX)),_=>Err(REFUSED.into()),
    }});
    let cause=result.as_ref().err().map(|why|diagnose(&lookup.kind,&path,why));
    let argument=cause.and_then(|_|(!lookup.path.trim().is_empty() && !raw.is_absolute() && permitted(&path,false)).then(||lookup.path.clone()));
    let ok=result.is_ok();let body=match result {Ok(text)=>text,Err(why)=>format!("refused: {why}")};
    let what=if known_project && reader.outside_audits==0 {
        let what=if lookup.kind=="search" {clean(&format!("\"{}\" en {}",lookup.pattern,lookup.project),160)}
            else {clean(&format!("{}{}{}",lookup.project,if lookup.path.is_empty(){""}else{" › "},lookup.path),160)};
        if let Some(memory)=memory {let _=memory.audit_insert(&crate::persistence::AuditEntry{
            id:uuid::Uuid::new_v4().to_string(),timestamp:crate::collector::now_ms(),action_kind:"lookup".into(),
            target_session:Some(format!("{} {}",lookup.kind,what)),payload:String::new(),approved_by_user:false,
            execution_status:if ok {"ok".into()} else {"refused".into()},
        });}what
    } else {"local".into()};
    Outcome{text:format!("### lookup 1 ({} {what})\n{body}\n\n",lookup.kind),summary:clean(&what,120),ok,outside_reads:reader.outside_reads,cause,argument,stamp: if ok { stamp } else { None }}
}

/// Why a local read failed, as one fixed cause for the user's tool history (`/tools`), which later prompts also read.
/// It decides nothing: the read has already failed and the model keeps the same public reason as before. It looks again
/// only at the path the call named, and says no more than which kind of check stopped it: a protected name, a missing
/// entry, a link, or an entry of the wrong kind. Never a path, a size or the refusal's own words.
/// One cause for a missing entry, one it cannot be consulted, and one whose real path is protected: a name that passes
/// the name checks yet resolves to a protected entry (a Windows 8.3 alias such as `ENV~1`) must not reveal that it exists.
const MISSING: &str = "La ruta no existe o no está permitida";
pub(super) fn diagnose(kind: &str, path: &Path, why: &str) -> &'static str {
    match why {
        REFUSED => {}
        NOT_TEXT => return "No es un archivo de texto",
        DOCUMENT => return "Es un documento: solo read_file lo extrae",
        "auditoría no disponible" => return "Auditoría no disponible",
        _ if why.starts_with("el texto a buscar debe tener") => return "El texto a buscar debe tener entre 3 y 100 caracteres",
        _ if why.contains("solo se leen documentos de hasta") => return "Documento demasiado grande",
        _ if why.starts_with("es un documento") => return "Documento que no se puede extraer",
        _ if why.starts_with("esa línea no existe") => return "La línea pedida no existe",
        _ if why.starts_with("ese offset queda después del final") => return "El desplazamiento pasa del final",
        _ => return "No se pudo leer",
    }
    if !matches!(kind, "read_file" | "list_dir" | "search") { return "Herramienta local desconocida"; }
    if !permitted(path, false) { return "Ruta protegida o no válida"; }
    let mut prefix = PathBuf::new();
    for component in path.components() {
        prefix.push(component.as_os_str());
        if !matches!(component, Component::Normal(_)) { continue; }
        if std::fs::symlink_metadata(&prefix).is_err() { return MISSING; }
        if !plain(&prefix) { return "La ruta pasa por un enlace"; }
    }
    let Ok(real) = path.canonicalize() else { return MISSING };
    if !permitted(&real, true) { return MISSING; }
    match kind {
        "list_dir" | "search" if !real.is_dir() => "No es una carpeta",
        "read_file" if !real.is_file() => "No es un archivo",
        _ => "No se pudo abrir o leer",
    }
}

// ---- Ranged / cursor `read_file` (odd/tasks/aether-project-agent-copilot.md S3) ---------------------------------------
// Opt-in through `startLine`/`endLine`/`cursor`; the legacy `run` above is untouched. Files are read through the same
// validated handle, confined to a recognized root, and returned as one JSON object that always fits the caller's budget.
use serde::Serialize;
use serde_json::Value;
use std::{collections::VecDeque, io::{Seek, SeekFrom}, sync::Mutex, time::{Duration, Instant, UNIX_EPOCH}};

/// File bytes inspected per chunk: `SCAN_BYTES` + 1 EOF probe + `BEHIND` bytes of redaction context stay under 32 KiB.
pub(super) const SCAN_BYTES: usize = 31 * 1024;
/// Maximum file bytes stream-scanned per call before emitting a `scan_budget` cursor.
pub(super) const MAX_SCAN_BYTES: usize = 2 * 1024 * 1024;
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

/// `Document`: a PDF, Word or spreadsheet file, which only the plain `read_file` (without a range) extracts.
enum Fail { Unauthorized, Denied, NotText, Document, Io, Cursor, Stale, Budget }
fn refusal(state: &str, reason: &str) -> String { format!(r#"{{"state":"{state}","reason":"{reason}"}}"#) }
fn failure(fail: &Fail) -> String {
    match fail {
        Fail::Unauthorized | Fail::Denied => refusal("refused", "access_denied"),
        Fail::NotText => refusal("refused", "not_text"),
        Fail::Document => refusal("refused", "document"),
        Fail::Io => refusal("unavailable", "io_error"),
        Fail::Cursor => refusal("refused", "invalid_cursor"),
        Fail::Stale => refusal("refused", "stale_cursor"),
        Fail::Budget => refusal("unavailable", "page_budget"),
    }
}

/// A call asks for the ranged mode when any range key (`startLine`/`endLine`/`cursor`) is non-null,
/// or when a bare range key is passed as `null` without plain `read_file` context (`folder` + `path`
/// alongside `line`/`offset` or all three null range keys from a strict JSON schema).
pub(crate) fn is_ranged(args: &Value) -> bool {
    let Some(o) = args.as_object() else { return false };
    if !["startLine", "endLine", "cursor"].iter().any(|k| o.contains_key(*k)) {
        return false;
    }
    if ["startLine", "endLine", "cursor"].iter().any(|k| o.get(*k).is_some_and(|v| !v.is_null())) {
        return true;
    }
    let plain_with_nulls = o.get("folder").is_some_and(|v| !v.is_null())
        && o.get("path").is_some_and(|v| !v.is_null())
        && (o.contains_key("line")
            || o.contains_key("offset")
            || (o.contains_key("startLine") && o.contains_key("endLine") && o.contains_key("cursor")));
    !plain_with_nulls
}

enum Req { Range { folder: String, path: String, start: u32, end: u32 }, Resume { folder: String, path: String, cursor: String } }
fn line_number(value: &Value) -> Option<u32> { value.as_u64().filter(|n| (1..=MAX_LINE).contains(n)).map(|n| n as u32) }
/// Pure validation: nothing here touches the disk, the audit or the cursors. The error is the public reason.
/// Tolerates explicit JSON `null` on unused known `read_file` optional parameters emitted by strict tool schemas,
/// while still rejecting unknown keys or mixed active modes with the exact expected reason (`invalid_cursor` vs `invalid_range`).
fn parse(args: &Value) -> Result<Req, &'static str> {
    const KNOWN_KEYS: &[&str] = &["folder", "path", "line", "offset", "startLine", "endLine", "cursor"];
    let object = args.as_object().ok_or("invalid_range")?;
    let active_keys: Vec<&str> = object.iter().filter(|(_, v)| !v.is_null()).map(|(k, _)| k.as_str()).collect();
    let only_active = |keys: &[&str]| active_keys.len() == keys.len() && active_keys.iter().all(|k| keys.contains(k));
    let unknown_key = object.keys().any(|k| !KNOWN_KEYS.contains(&k.as_str()));
    let text = |key: &str| object.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
    let has_bounds = object.get("startLine").is_some_and(|v| !v.is_null())
        || object.get("endLine").is_some_and(|v| !v.is_null());
    let has_cursor = object.get("cursor").is_some_and(|v| !v.is_null());
    let cursor_mode = !has_bounds
        && (has_cursor || (object.contains_key("cursor") && !object.contains_key("startLine") && !object.contains_key("endLine")));
    if cursor_mode {
        if unknown_key || !only_active(&["folder", "path", "cursor"]) { return Err("invalid_cursor"); }
        let cursor = text("cursor").filter(|c| c.len() == 34 && c.starts_with("c-") && c[2..].bytes().all(|b| b.is_ascii_hexdigit())).ok_or("invalid_cursor")?;
        return Ok(Req::Resume { folder: text("folder").ok_or("invalid_cursor")?, path: text("path").ok_or("invalid_cursor")?, cursor });
    }
    if unknown_key || !only_active(&["folder", "path", "startLine", "endLine"]) { return Err("invalid_range"); }
    let (start, end) = (line_number(&object["startLine"]).ok_or("invalid_range")?, line_number(&object["endLine"]).ok_or("invalid_range")?);
    if end < start || (end - start) as u64 + 1 > MAX_WIDTH { return Err("invalid_range"); }
    Ok(Req::Range { folder: text("folder").ok_or("invalid_range")?, path: text("path").ok_or("invalid_range")?, start, end })
}

#[derive(PartialEq, Eq)]
pub(crate) struct FileStamp { real: PathBuf, size: u64, mtime: u128 }

/// Revalidate a completed plain read through the same guarded handle path as a ranged read.
/// Outside, ambiguous and unstampable reads always go through normal dispatch instead.
pub(crate) fn validated_stamp(folder: &str, path: &str, known: &[String]) -> Option<FileStamp> {
    let file = locate(folder, path, known).ok()?;
    (file.mtime != 0).then_some(FileStamp { real: file.real, size: file.size, mtime: file.mtime })
}

struct Located { root: PathBuf, file: File, real: PathBuf, size: u64, mtime: u128 }
fn fingerprint(file: &File) -> Option<(u64, u128)> {
    Some(fingerprint_metadata(&file.metadata().ok()?))
}
fn fingerprint_metadata(meta: &std::fs::Metadata) -> (u64, u128) {
    (meta.len(), meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos()))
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

/// Retain the exact last `BEHIND` bytes of `behind ++ bytes` for redaction context.
fn push_behind(behind: &mut Vec<u8>, bytes: &[u8]) {
    if bytes.len() >= BEHIND {
        behind.clear();
        behind.extend_from_slice(&bytes[bytes.len() - BEHIND..]);
    } else {
        let drop_n = (behind.len() + bytes.len()).saturating_sub(BEHIND);
        if drop_n > 0 { behind.drain(..drop_n); }
        behind.extend_from_slice(bytes);
    }
}

/// Validates one chunk read from disk (`SCAN_BYTES` + 1 EOF probe byte) and trims its tail to a safe UTF-8/delimiter boundary.
fn window(data: &[u8]) -> Result<(&str, bool, bool), Fail> {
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
    Ok((valid, eof, forced_tail))
}

/// One page of the range from `pos`, over the bytes read at that point. `bind` keeps the continuation and returns its id.
fn page(range: (u32, u32), pos: Pos, behind: &[u8], data: &[u8], budget: usize, bind: &dyn Fn(Pos) -> String) -> Result<String, Fail> {
    let (start, end) = range;
    let requested = || Lines { start_line: start, end_line: end };
    let json = |p: Page| serde_json::to_string(&p).expect("page serializes");
    let past_eof = || json(Page { state: "ok", requested: requested(), covered: None, text: "", eof: true, next: None, coverage: "complete", reason: None });
    let (valid, eof, forced_tail) = window(data)?;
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

    let mut behind_at;
    let behind_slice = if first_at == 0 {
        behind
    } else {
        behind_at = behind.to_vec();
        push_behind(&mut behind_at, &valid.as_bytes()[..first_at]);
        &behind_at
    };
    let carry = if first_at == 0 { pos.run } else { None };
    let ctx = {
        let skip = behind_slice.iter().take_while(|b| **b & 0xC0 == 0x80).count();
        cleaned(&String::from_utf8_lossy(&behind_slice[skip..]))
    };
    let build = |index: usize, next: &str| {
        let c = &cands[index];
        let (text, changed, run) = render(&ctx, &body[..c.body], pem_first, carry, c.forced);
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
    run_ranged_with_scan_limit(args, known, budget, cursors, memory, MAX_SCAN_BYTES)
}

/// Stream-scans in bounded `SCAN_BYTES` chunks up to `max_scan_bytes` per call before falling back to a `scan_budget` cursor.
pub(super) fn run_ranged_with_scan_limit(
    args: &Value,
    known: &[String],
    budget: usize,
    cursors: &Cursors,
    memory: Option<&Memory>,
    max_scan_bytes: usize,
) -> Ranged {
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
    let mut pos = match &held {
        Some(entry) if entry.root != located.root || entry.file != located.real => return done(Err(Fail::Cursor), "refused"),
        Some(entry) if (entry.size, entry.mtime) != (located.size, located.mtime) => return done(Err(Fail::Stale), "refused"),
        Some(entry) => entry.pos,
        None => Pos { offset: 0, line: 1, mid: false, run: None, pem: Pem::Out },
    };
    let from = pos.offset.saturating_sub(BEHIND as u64);
    let mut behind = vec![0u8; (pos.offset - from) as usize];
    if located.file.seek(SeekFrom::Start(from)).and_then(|_| located.file.read_exact(&mut behind)).is_err() {
        return done(Err(Fail::Io), "failed");
    }
    let bind = |pos: Pos| cursors.issue(Entry { id: String::new(), root: located.root.clone(), file: located.real.clone(), size: located.size,
        mtime: located.mtime, start: range.0, end: range.1, pos, at: Instant::now() });
    let max_scan = max_scan_bytes.max(SCAN_BYTES);
    let mut scanned = 0usize;
    let mut data = Vec::with_capacity(SCAN_BYTES + 1);
    let result = loop {
        data.clear();
        let read = located.file.seek(SeekFrom::Start(pos.offset))
            .and_then(|_| located.file.by_ref().take(SCAN_BYTES as u64 + 1).read_to_end(&mut data));
        if read.is_err() { break Err(Fail::Io); }
        if fingerprint(&located.file) != Some((located.size, located.mtime)) {
            break Err(if held.is_some() { Fail::Stale } else { Fail::Io });
        }
        if pos.offset == 0 && super::documents::sniff(&data, &located.real).is_some() {
            break Err(Fail::Document);
        }
        let (valid, eof, forced_tail) = match window(&data) {
            Ok(w) => w,
            Err(fail) => break Err(fail),
        };
        let (mut at, mut line, mut mid) = (0usize, pos.line, pos.mid);
        while line < range.0 {
            match valid[at..].find('\n') {
                Some(k) => { at += k + 1; line += 1; mid = false; }
                None => { if at < valid.len() { mid = true; } at = valid.len(); break; }
            }
        }
        if at >= valid.len() {
            if !eof && scanned + valid.len() + SCAN_BYTES <= max_scan {
                let run = forced_tail.then(|| {
                    let tail = valid.char_indices().rev().find(|(_, c)| crate::assistant::is_delim(*c)).map_or(0, |(i, c)| i + c.len_utf8());
                    advance(if tail == 0 { pos.run } else { None }, &valid[tail..])
                });
                push_behind(&mut behind, valid.as_bytes());
                pos = Pos { offset: pos.offset + valid.len() as u64, line, mid, run, pem: pem_track(pos.pem, valid) };
                scanned += valid.len();
                continue;
            }
            break page(range, pos, &behind, &data, budget, &bind);
        }
        if at > 0 && !eof {
            let needed = (range.1 - range.0) as usize + 1;
            let has_all = valid.as_bytes()[at..].iter().filter(|&&b| b == b'\n').take(needed).count() == needed;
            if !has_all && scanned + at + SCAN_BYTES <= max_scan {
                push_behind(&mut behind, &valid.as_bytes()[..at]);
                pos = Pos { offset: pos.offset + at as u64, line, mid: false, run: None, pem: pem_track(pos.pem, &valid[..at]) };
                scanned += at;
                continue;
            }
        }
        break page(range, pos, &behind, &data, budget, &bind);
    };
    let status = match &result {
        Ok(_) => "ok",
        Err(Fail::Io) => "failed",
        Err(_) => "refused",
    };
    if result.is_ok() { audit_lookup(memory, &folder, &path, "ok"); }
    done(result, status)
}
