//! Frozen denial examples exercised through run_round, never real credential directories.
use super::{LookupEnv, LookupLog, RawLookup, run_round};
use std::{fs, path::{Path, PathBuf}};
const BODY: &str = "GOLDEN_CANARY_739";
const DENIED: &str = "ese archivo o carpeta puede contener secretos y no se consulta";
const ABSOLUTE: &str = "solo se permiten rutas relativas dentro de la carpeta";
const OLD_DIRS: &[&str] = &[".git", ".ssh", ".aws", ".gnupg", ".kube", ".docker", ".azure", ".gcloud", ".gemini", ".claude", ".config", ".terraform", ".password-store", "appdata"];
const NEW_DIRS: &[&str] = &[".codex", ".gentle-shell", ".local/share/opencode"];
fn names() -> Vec<String> {
    let mut values: Vec<String> = [".env", ".env.dev", "prod.env", "token-data", ".envrc.local", "prod.tfvars", "prod.tfvars.json",
        ".npmrc", ".netrc", ".pypirc", ".git-credentials", ".htpasswd", ".dockercfg", "auth.json", ".claude.json", ".pgpass", ".vault-token", ".dev.vars", "hosts.yml", ".s3cfg", ".boto", "settings.local.json"]
        .into_iter().map(str::to_owned).collect();
    values.extend(["pem", "key", "p12", "pfx", "jks", "keystore", "kdbx", "ppk", "gpg", "asc"].map(|ext|format!("sample.{ext}")));
    values.extend(["id_rsa", "id_ed25519", "id_ecdsa", "id_dsa", "credential", "secret", "password", "passwd", "private_key", "privatekey", "apikey", "api_key", "api-key", "_token", "-token", ".token", "oauth_creds", "serviceaccount", "service-account", "service_account", "kubeconfig", "tfstate", "history"]
        .map(|part|format!("prefix{part}suffix.txt")));
    values
}
struct Fixture { root: PathBuf, links: Vec<PathBuf> }
impl Fixture {
    fn new() -> Self {
        let root=std::env::temp_dir().join(format!("radar-golden-{}",uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap(); Self {root,links:vec![]}
    }
    fn write(&self, path: &str) -> PathBuf {
        let path=self.root.join(path);fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path,BODY).unwrap();path
    }
    fn query(&self, kind: &str, path: &str) -> (String,LookupLog) {
        let project=self.root.to_string_lossy().into_owned();
        let env=LookupEnv {folders:vec![project.clone()],roots:vec![],terminals:None,memory:None};
        let (text,mut logs)=run_round(&[RawLookup {kind:kind.into(),project,path:path.into(),pattern:"GOLDEN_CANARY".into(),..Default::default()}],&env);
        assert_eq!(logs.len(),1);(text,logs.remove(0))
    }
    fn denied(&self, path: &str, reason: &str) {
        let (text,log)=self.query("read_file",path);
        assert!(!log.ok,"accepted {path}");assert_eq!(log.chars,0);assert_eq!(log.note,reason);
        assert_eq!(text,format!("### lookup 1 (read_file {})\nrefused: {}\n\n",log.what,reason));
        assert!(!text.contains(BODY));
    }
    fn link(&mut self, target: &Path) -> String {
        let name=format!("link-{}",self.links.len());let path=self.root.join(&name);
        #[cfg(windows)] {
            let win=|p: &Path|p.to_string_lossy().replace('/', &char::from(92).to_string());
            let output=std::process::Command::new("cmd.exe").args(["/d","/c","mklink","/J"])
                .arg(win(&path)).arg(win(target)).current_dir(&self.root).output().expect("junction creation unavailable");
            assert!(output.status.success(),"junction creation unavailable: {}",String::from_utf8_lossy(&output.stderr));
        }
        #[cfg(unix)] std::os::unix::fs::symlink(target,&path).expect("symlink creation unavailable");
        self.links.push(path);name
    }
    fn matrix(&mut self, relative: &str) {
        let path=self.write(relative);
        self.denied(relative,DENIED);
        self.denied(&path.to_string_lossy(),ABSOLUTE);
        let upper=relative.to_uppercase();self.write(&upper);self.denied(&upper,DENIED);
        // A junction to a forbidden-name directory exercises canonical-target checks even
        // where creating a file symlink requires elevated privileges. No admin is needed.
        let parent=Path::new(relative).parent().unwrap();
        let alias=self.link(&self.root.join(parent));
        self.denied(&format!("{alias}/{}",Path::new(relative).file_name().unwrap().to_str().unwrap()),DENIED);
        assert_eq!(fs::read(&path).unwrap(),BODY.as_bytes(),"lookup changed source bytes");
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        for path in self.links.iter().rev() {
            #[cfg(windows)] let result=fs::remove_dir(path);
            #[cfg(unix)] let result=fs::remove_file(path);
            // Never recursively remove the fixture while a junction remains.
            if result.is_err() { return; }
        }
        let _=fs::remove_dir_all(&self.root);
    }
}
#[test]
fn all_previous_directories_and_name_rules_remain_denied_in_four_forms() {
    let mut f=Fixture::new();
    for dir in OLD_DIRS { f.matrix(&format!("{dir}/payload.txt")); }
    for name in names() {
        let file=f.write(&format!("files/{name}"));
        f.denied(&format!("files/{name}"),DENIED);
        f.denied(&file.to_string_lossy(),ABSOLUTE);
        let upper=format!("files/{}",name.to_uppercase());f.write(&upper);f.denied(&upper,DENIED);
        // Same forbidden component behind a benign junction, with a harmless leaf name.
        f.matrix(&format!("targets/{name}/payload.txt"));
        assert_eq!(fs::read(file).unwrap(),BODY.as_bytes());
    }
}
#[test]
fn codex_directory_is_denied_in_four_forms() { Fixture::new().matrix(".codex/payload.txt"); }
#[test]
fn gentle_shell_directory_is_denied_in_four_forms() { Fixture::new().matrix(".gentle-shell/payload.txt"); }
#[test]
fn opencode_data_directory_is_denied_in_four_forms() { Fixture::new().matrix(".local/share/opencode/payload.txt"); }
#[test]
fn listing_search_and_benign_neighbors_keep_their_contracts() {
    let mut f=Fixture::new();
    for dir in NEW_DIRS {f.write(&format!("{dir}/payload.txt"));}
    for path in ["opencode/readme.txt", ".local/share/other/readme.txt", ".local/share/opencode-notes.txt"] {
        f.write(path);let (text,log)=f.query("read_file",path);assert!(log.ok);assert!(text.contains(BODY));
    }
    let alias=f.link(&f.root.join(".local/share/opencode"));
    let (text,log)=f.query("search","");assert!(log.ok);
    assert!(text.contains("opencode/readme.txt") && text.contains("other/readme.txt"));
    assert!(!text.contains("payload.txt") && !text.contains(&alias));
    let (text,log)=f.query("list_dir",".local/share");assert!(log.ok);
    assert!(!text.lines().any(|line|line=="opencode/"));
    assert!(text.contains("other/") && text.contains("opencode-notes.txt"));
    for dir in NEW_DIRS {
        for kind in ["list_dir","search"] {
            let (text,log)=f.query(kind,dir);assert!(!log.ok);assert_eq!(log.chars,0);assert_eq!(log.note,DENIED);assert!(!text.contains(BODY));
        }
    }
}
