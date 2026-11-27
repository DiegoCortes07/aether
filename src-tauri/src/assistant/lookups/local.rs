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
    fn search(&mut self,root: &Path,pattern: &str) -> Result<String,String> {
        let pattern=pattern.trim().to_lowercase();
        if !(3..=100).contains(&pattern.chars().count()) {return Err("el texto a buscar debe tener entre 3 y 100 caracteres".into());}
        let too_many=format!("se alcanzó el máximo de {SEARCH_FILES} entradas recorridas y quedaron carpetas sin revisar");
        let mut pending=vec![(root.to_path_buf(),0)];let mut hits=Vec::new();let mut entries=0;
        let (mut files,mut hit_chars,mut deep,mut stopped)=(0usize,0usize,0usize,None::<String>);
        let (mut large,mut not_text,mut unread)=(Vec::new(),Vec::new(),Vec::new());
        'walk: while let Some((dir,depth))=pending.pop() {
            if self.remaining_entries==0 {stopped=Some(too_many);break;}
            for path in self.list(&dir)? {
                entries+=1;if entries>SEARCH_FILES {stopped=Some(too_many);break 'walk;}
                let name=path.file_name().unwrap_or_default().to_string_lossy();
                let shown=path.strip_prefix(root).unwrap_or(&path).display().to_string();
                if path.is_dir() {
                    if SKIP_DIRS.contains(&name.as_ref()) {continue;}
                    if depth<SEARCH_DEPTH {pending.push((path,depth+1));} else {deep+=1;}
                    continue;
                }
                match std::fs::metadata(&path) {
                    Ok(m) if m.len()>SEARCH_FILE_BYTES=>{large.push(shown);continue;}
                    Ok(_)=>{}
                    Err(_)=>{unread.push(shown);continue;}
                }
                let text=match self.read(&path,SEARCH_FILE_BYTES) {
                    Ok((text,_))=>text,Err(why) if why=="auditoría no disponible"=>return Err(why),
                    Err(why)=>{if why==NOT_TEXT {not_text.push(shown);} else {unread.push(shown);}continue;}
                };
                files+=1;
                for (i,line) in text.lines().enumerate() {
                    if line.to_lowercase().contains(&pattern) {
                        let hit=format!("{shown}:{}: {}",i+1,fragment(line,&pattern));
                        hit_chars+=hit.chars().count()+1;
                        if hit_chars>HITS_CHARS {stopped=Some("el resultado llegó a su tamaño máximo y puede haber más aciertos".into());break 'walk;}
                        hits.push(hit);
                        if hits.len()>=SEARCH_HITS {stopped=Some(format!("se alcanzó el máximo de {SEARCH_HITS} aciertos y puede haber más"));break 'walk;}
                    }
                }
            }
        }
        // What was left out, with its reason: the answer may only call unread what is named here.
        let mut limits:Vec<String>=stopped.into_iter().collect();
        if deep>0 {limits.push(format!("{deep} carpeta(s) a más de {SEARCH_DEPTH} niveles sin revisar"));}
        for (paths,why) in [(&large,format!("sin revisar por pesar más de {} KiB",SEARCH_FILE_BYTES/1024)),
            (&not_text,"que no son texto y no se leyeron".to_owned()),(&unread,"que no se pudieron abrir".to_owned())] {
            if paths.is_empty() {continue;}
            let names=paths.iter().take(NAMED_FILES).map(|path|clean(path,60)).collect::<Vec<_>>().join(", ");
            limits.push(format!("{} archivo(s) {why}: {names}{}",paths.len(),if paths.len()>NAMED_FILES {" y otros"} else {""}));
        }
        let coverage=if limits.is_empty() {format!("búsqueda terminada: {files} archivo(s) de texto revisados, sin límites alcanzados")}
            else {format!("búsqueda acotada tras revisar {files} archivo(s) de texto: {}",limits.join("; "))};
        Ok(if hits.is_empty() {format!("sin coincidencias [{coverage}]")} else {
            format!("{}\n…[{coverage}. Cada acierto es solo un fragmento de su línea: para leer el párrafo completo usa read_file con ese archivo y \"line\" igual al número del acierto.]",hits.join("\n"))
        })
    }
}
/// Folders below the searched one that a search enters.
const SEARCH_DEPTH: usize = 8;
/// Files a search names for each reason it left some out.
const NAMED_FILES: usize = 3;
/// The hits of one search; the rest of `RESULT_CHARS` says what the search covered and how to read a hit.
const HITS_CHARS: usize = RESULT_CHARS - 1_200;
pub(crate) fn run(lookup: &RawLookup, known: &[String], memory: Option<&Memory>) -> Outcome {
    let mut known_project=known.iter().any(|root|root==&lookup.project) && !Path::new(&lookup.path).is_absolute();
    let known=known.iter().filter_map(|root|resolve_local(Path::new(root)).ok()).collect();
    let mut reader=Reader{known,memory,outside_reads:0,outside_audits:0,remaining_entries:SEARCH_FILES};
    let raw=Path::new(&lookup.path);
    let path=if raw.is_absolute() {raw.to_path_buf()} else {Path::new(&lookup.project).join(raw)};
    let result=resolve_local(&path).and_then(|path|{known_project=!reader.outside(&path);match lookup.kind.as_str() {
        // A file comes back masked and cut to its page, with the notice that continues it at the end.
        "read_file"=>reader.read(&path,READ_BYTES).and_then(|(text,bytes)|page(&text,lookup.line,lookup.offset,bytes)),
        "list_dir"=>reader.list(&path).map(|paths|{
            let mut text=paths.iter().take(LIST_ENTRIES).map(|path|
                format!("{}{}",path.file_name().unwrap_or_default().to_string_lossy(),if path.is_dir(){"/"}else{""})).collect::<Vec<_>>().join("\n");
            if paths.len()>LIST_ENTRIES || reader.remaining_entries==0 {text.push_str("\n…[enumeración acotada]");}sanitize(&text,RESULT_CHARS)
        }),
        "search"=>reader.search(&path,&lookup.pattern).map(|text|sanitize(&text,RESULT_CHARS)),_=>Err(REFUSED.into()),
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
