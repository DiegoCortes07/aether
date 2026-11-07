//! Explicitly opt-in, read-only count reconciliation. Never prints IDs, paths or bodies.
use agent_radar_lib::native_transcript::{NativeSource, NativeTranscriptStore};
use serde_json::Value;
use std::{collections::BTreeMap, fs, io::Read, path::Path};
const MAX_BYTES: u64 = 16 * 1024 * 1024;
fn plain(path: &Path) -> bool {
    let Ok(m) = fs::symlink_metadata(path) else { return false; };
    if m.file_type().is_symlink() { return false; }
    #[cfg(windows)] {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 { return false; }
    }
    true
}
// Count independently from the extractor, including all records and malformed/incomplete lines.
fn counts(text: &str) -> [u64; 6] {
    let mut n = [0; 6];
    for line in text.trim_start_matches('\u{feff}').split_inclusive('\n') {
        if !line.ends_with('\n') { n[5] += 1; continue; }
        let Ok(v) = serde_json::from_str::<Value>(line) else { n[4] += 1; continue; };
        n[0] += 1;
        if v["step_index"].as_u64().is_none() { continue; }
        match v["status"].as_str() { Some("ERROR") => n[1]+=1,Some("DONE") => n[2]+=1,Some("RUNNING") => n[3]+=1,_=>() }
    }
    n
}
#[test]
#[ignore = "requires explicit scoped permission and AGY_COUNT_ROOT; no default external reads"]
fn retained_raw_and_filtered_counts_match() {
    let root = std::path::PathBuf::from(std::env::var("AGY_COUNT_ROOT").expect("scoped root required"));
    assert!(plain(&root), "root must be a plain directory");
    let canonical = root.canonicalize().expect("root unavailable");
    let mut files = BTreeMap::new();
    let mut limited = 0;
    for entry in fs::read_dir(&root).expect("root unavailable") {
        let entry = entry.expect("directory entry unavailable");
        let conversation = entry.path();
        let system = conversation.join(".system_generated");
        let logs = system.join("logs");
        let file = logs.join("transcript.jsonl");
        if ![&conversation,&system,&logs,&file].into_iter().all(|p|plain(p)) { continue; }
        assert!(file.canonicalize().expect("file unavailable").starts_with(&canonical));
        let metadata = fs::metadata(&file).expect("metadata unavailable");
        if metadata.len()>MAX_BYTES { limited+=1;continue; }
        let mut text = String::new();
        fs::File::open(&file).expect("source unavailable").take(MAX_BYTES+1).read_to_string(&mut text).expect("invalid source encoding");
        assert!(text.len() as u64 <= MAX_BYTES,"source grew beyond bound");
        files.insert(entry.file_name().into_string().expect("non-Unicode identity"),
            (file,metadata.len(),metadata.modified().expect("mtime unavailable"),counts(&text)));
    }
    let store = NativeTranscriptStore::new(vec![(NativeSource::Agy,root)]);
    let mut cursor = None;
    let mut totals = [0u64;6];
    let mut matched = 0;
    let mut changed = 0;
    let mut eof = false;
    for _ in 0..100 {
        let list = store.list("agy",cursor,50).expect("listing failed");
        assert!(list["state"]=="available" || list["state"]=="empty","listing incomplete");
        for session in list["sessions"].as_array().expect("session list absent") {
            let id = session["id"].as_str().expect("identity absent");
            let Some((path,len,mtime,raw)) = files.remove(id) else { continue; };
            let mut read_cursor = None;
            let mut filtered = String::new();
            let mut complete = false;
            for _ in 0..8192 {
                let page = store.read("agy",id,None,read_cursor,16384).expect("filtered read failed");
                assert_eq!(page["state"],"available","filtered source unavailable");
                filtered.push_str(page["content"].as_str().expect("content absent"));
                if page["eof"]==true { complete=true;break; }
                read_cursor = Some(page["next"].clone());
            }
            assert!(complete,"page bound exceeded");
            let after = fs::metadata(path).expect("source disappeared");
            if after.len()!=len || after.modified().expect("mtime unavailable")!=mtime { changed+=1;continue; }
            let filtered = counts(&filtered);
            assert_eq!(&filtered[..4],&raw[..4],"stable source count mismatch");
            assert_eq!(&filtered[4..],&[0,0],"reader emitted invalid lines");
            for i in 0..6 { totals[i]+=raw[i]; }
            matched+=1;
        }
        if list["next"].is_null() { eof=true;break; }
        cursor=Some(list["next"].clone());
    }
    assert!(eof && files.is_empty(),"listing did not cover raw sources");
    assert!(matched>0,"no stable sources compared");
    println!("AGY counts: matched={matched} limited={limited} changed={changed}; records={} ERROR={} DONE={} RUNNING={} malformed={} incomplete={}",
        totals[0],totals[1],totals[2],totals[3],totals[4],totals[5]);
}
