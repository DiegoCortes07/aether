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
    /// The text of the first `limit` bytes of the file, and its size on disk.
    fn read(&mut self,path: &Path,limit: u64) -> Result<(String,u64),String> {
        let mut options=OpenOptions::new();options.read(true);
        #[cfg(windows)] {use std::os::windows::fs::OpenOptionsExt;options.custom_flags(0x00200000).share_mode(3);}
        let file=options.open(path).map_err(|_|REFUSED)?;
        let Some(size)=file.metadata().ok().filter(|m|m.is_file()).map(|m|m.len()) else {return Err(REFUSED.into());};
        let real=opened_path(&file,path)?;
        if !permitted(&real,true) || !plain(&real) {return Err(REFUSED.into());}
        let audit=self.audit(&real,"local_file")?;let outside=self.outside(&real);
        let mut bytes=Vec::new();let result=file.take(limit).read_to_end(&mut bytes);
        if outside && (result.is_ok() || !bytes.is_empty()) {self.outside_reads+=1;}
        self.finish(audit,result.is_ok())?;result.map_err(|_|REFUSED)?;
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
        if !(3..=100).contains(&pattern.chars().count()) {return Err("el texto a buscar debe tener entre 3 y 100 caracteres".into());}
        let mut walk=Walk{root:root.to_path_buf(),pattern,after:cursor(after),room:room.saturating_sub(COVERAGE_BYTES),..Default::default()};
        self.visit(root,0,&mut walk)?;
        // What was not reviewed, with its reason: the answer may only call unread what is named here.
        let mut left=Vec::new();
        if walk.deep>0 {left.push(format!("{} carpeta(s) a más de {SEARCH_DEPTH} niveles",walk.deep));}
        for (paths,why) in [(&walk.large,format!("de más de {} MiB",SEARCH_FILE_BYTES/1024/1024)),
            (&walk.not_text,"que no son texto".to_owned()),(&walk.unread,"que no se pudieron abrir".to_owned())] {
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
                if !SKIP_DIRS.contains(&name.as_ref()) {
                    if depth>=SEARCH_DEPTH {walk.deep+=1;} else if !self.visit(&path,depth+1,walk)? {return Ok(false);}
                }
                walk.last=Some((rel,usize::MAX));
                continue;
            }
            let text=match std::fs::metadata(&path) {
                Ok(m) if m.len()>SEARCH_FILE_BYTES=>{walk.large.push(shown);None}
                Err(_)=>{walk.unread.push(shown);None}
                Ok(_)=>match self.read(&path,SEARCH_FILE_BYTES) {
                    Ok((text,_))=>Some(text),Err(why) if why=="auditoría no disponible"=>return Err(why),
                    Err(why)=>{if why==NOT_TEXT {walk.not_text.push(shown);} else {walk.unread.push(shown);}None}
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
    let result=resolve_local(&path).and_then(|path|{known_project=!reader.outside(&path);match lookup.kind.as_str() {
        // A file comes back masked and cut to its page, with the notice that continues it at the end.
        "read_file"=>reader.read(&path,READ_BYTES).and_then(|(text,bytes)|page(&text,lookup.line,lookup.offset,bytes,room)),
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
    Outcome{text:format!("### lookup 1 ({} {what})\n{body}\n\n",lookup.kind),summary:clean(&what,120),ok,outside_reads:reader.outside_reads}
}
