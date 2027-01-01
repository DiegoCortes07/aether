//! The changes of an agent that is still in use, brought only because someone asked for them. Every pickup is a copy
//! of its own in a scratch store and a branch of its own: it never advances, replaces or marks the delivery of a
//! terminal visit or of the final result, and the agent and its terminal are not touched.
use super::{visit::{clean_at, fresh}, *};
use crate::aether::compute::{machines::Machine, store::private_dir};
use serde_json::Value;
use std::fs;

const UNSAFE: &str = private::UNSAFE;
const MISMATCH: &str = "la copia que llegó no es la que se pidió";

/// Removes the scratch store of one pickup, finished or not: nothing in it is a receipt.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

/// `open` is the open terminal visit, or `None` for an agent that is still working. The wire carries it only on the
/// offer; every pickup asks the node for a copy of its own with a fresh nonce, so a repeated request is a newer copy.
pub(in crate::aether::compute) fn pickup(
    db: &Store, repo: &Checkout<'_>, r: &Record, branch: Option<&str>, open: Option<u64>, io: &Io<'_>,
) -> Result<Report, String> {
    continuity::live_target(r)?;
    let who = r.agent_name();
    // A closing visit must be able to deliver during this download. The exclusive
    // scratch directory and fresh branch are independent of the delivery receipts.
    db.writable()?;
    if !private::safe_dir(&db.dir) { return Err(UNSAFE.into()); }
    let nonce = uuid::Uuid::new_v4().simple().to_string();
    let path = db.dir.join(format!("live-{}", &nonce[..12]));
    // Exclusive: a folder that already exists is never ours, so it is never removed.
    #[allow(unused_mut)]
    let mut made = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut made, 0o700);
    made.create(&path).map_err(|_| UNSAFE)?;
    let scratch = Scratch(path);
    // The same private-folder checks as every store folder.
    private_dir(&scratch.0)?;
    if !private::safe_dir(&scratch.0) { return Err(UNSAFE.into()); }
    // Authorization, project identity and host pins still come from runs.db.
    let mut scoped = Store::open(db.dir.parent().ok_or(UNSAFE)?)?;
    scoped.dir.clone_from(&scratch.0);
    let request = |_: &Path, machine: &Machine, body: &Value| -> Result<Value, String> {
        let mut body = body.clone();
        let op = body["op"].as_str().unwrap_or_default().to_owned();
        if matches!(op.as_str(), "agent_snapshot" | "agent_snapshot_recv") { body["snapshot"] = json!(nonce); }
        if let (Some(open), "agent_snapshot") = (open, op.as_str()) { body["visit"] = json!(open); }
        let mut reply = (io.request)(&db.dir, machine, &body)?;
        if op == "agent_snapshot_recv" && reply["ok"] == true {
            // The chunk repeats the nonce; what goes on is the ordinary chunk of a result.
            let chunk = reply["result"].as_object_mut().ok_or(MISMATCH)?;
            if chunk.remove("snapshot").as_ref().and_then(Value::as_str) != Some(nonce.as_str()) { return Err(MISMATCH.into()); }
        }
        Ok(reply)
    };
    (io.say)("trayendo una copia de los cambios actuales");
    let brought = results::bring_live(&scoped, repo, r, io.now, &request).map_err(|why| format!(
        "{why}. No se tocó al agente ni su terminal. \
         Si el nodo de la máquina es antiguo, actualízalo con el instalador; después puedes repetir la orden"))?;
    let base = &r.plan.run.source_sha;
    let Some(b) = brought else {
        return Ok(Report::new(true, format!("{who} sigue en uso y por ahora no tiene cambios respecto a la base {base:.8}. Puedes repetir la orden más tarde.")));
    };
    let task = continuity::summary(r)?;
    let plan = fresh(repo, r, branch, "copia")?;
    let path = plan.path.to_str().ok_or(UNSAFE)?;
    git(repo.runner, &plan.repo, &["worktree", "add", "--detach", path, base])?;
    let done = (|| {
        let tip = commit(repo.runner, &plan, r, &task, &b.patch)?;
        quarantine::reviewed_tree(&scoped, repo, &b.bundle, &b.pack, &tip)?;
        clean_at(repo.runner, &plan.path, &tip)?;
        git(repo.runner, &plan.path, &["switch", "-c", &plan.branch, &tip])
    })();
    if let Err(why) = done {
        // Never force removal, even of our own temporary checkout.
        let _ = git(repo.runner, &plan.repo, &["worktree", "remove", path]);
        return Err(format!("no pude dejar la copia de {who} en una rama: {why}"));
    }
    let files = match b.bundle.files { 1 => "1 archivo".into(), n => format!("{n} archivos") };
    let text = format!(
        "Copia de los cambios actuales de {who}, incluidos los no confirmados: {files}, en la rama {} y sin unir a nada. \
         Sigue en uso y no se interrumpió; esto no prueba que haya terminado. Para verla: /diff {}. Para otra copia más reciente, repite la orden.",
        plan.branch, plan.slug);
    let landed = Landed { plan, profile: r.agent().unwrap_or_default(), task };
    Ok(Report { landed: Some(landed), ..Report::new(true, text) })
}
