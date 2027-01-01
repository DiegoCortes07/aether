//! What Aether sent to the machines from every project, with its dates. It is in this PC: it is told also when they are off.
use super::*;

/// Finished rows without a period, and the most of any answer.
const LATEST: usize = 8;
const MOST: usize = 40;

/// One job or delivery: what goes on comes first, and then the newest.
struct Row { ended: bool, at: u64, text: String }

/// `only`: a project of the registry; without it, all of them. `visible`: whether this chat may look at a folder.
/// Empty when there is nothing to tell.
pub(super) fn dated(
    db: &Store, only: Option<&str>, hours: Option<u64>, visible: &dyn Fn(&Path) -> bool, followed: &[(String, String)],
) -> Result<Vec<String>, String> {
    let now = now_ms();
    let since = hours.map(|hours| now.saturating_sub(hours.min(24 * 365) * 3_600_000));
    let mut rows = Vec::new();
    let mut unseen = 0;
    let mut keep = |root: Option<&Path>, row: Row| {
        // What goes on is always told, however long ago it began.
        if row.ended && since.is_some_and(|since| row.at < since) { return; }
        if root.is_some_and(|root| !visible(root)) { unseen += 1; } else { rows.push(row); }
    };
    let project_of = |root: &Path| clean(crate::assistant::base_name(&root.to_string_lossy()), 60);
    for project in projects(db, only)? {
        for d in delivery::delivery_status(db, &project, None)? {
            let (ended, at) = (d.phase.is_terminal(), d.updated_ms);
            let text = if ended {
                format!("- {} · entrega · {} · {}", project_of(&d.repo_root), d.summary, db.day(at))
            } else {
                format!("- {} · entrega {:.8} de {} a {} · {} · empezó el {} · última noticia el {}", project_of(&d.repo_root), d.delivery_id,
                    d.branches.join(", "), d.target_branch, d.phase.label_es(), db.day(d.created_ms), db.day(at))
            };
            keep(Some(&d.repo_root), Row { ended, at, text });
        }
        let owned = delivery::delivery_owned_run_ids(db, &project)?;
        for r in jobs(db, Some(&project))? {
            if owned.contains(r.id()) { continue; }
            // A job that was not sent from the chat names no folder.
            let root = Origin::of(db, r.id()).map(|origin| origin.root);
            let name = root.as_deref().map_or_else(|| "enviado con /llevar o /compilar".into(), project_of);
            let (ended, at) = (r.phase == Phase::Ended, r.changed_ms);
            let progress = state(db, &r, find_followed(followed, &r), now);
            let when = if ended { db.day(at) } else { format!("empezó el {} · última noticia el {}", db.day(r.created_ms), db.day(at)) };
            keep(root.as_deref(), Row { ended, at, text: format!("- {name} · {:.8} · {} · {progress} · {when}", r.id(), what(&r)) });
        }
    }
    if rows.is_empty() && unseen == 0 && since.is_none() { return Ok(Vec::new()); }
    rows.sort_by_key(|row| (row.ended, std::cmp::Reverse(row.at)));
    let (going, all) = (rows.iter().filter(|row| !row.ended).count(), rows.len());
    rows.truncate(if since.is_some() { MOST } else { (going + LATEST).min(MOST) });
    let whose = if only.is_some() { "de este proyecto" } else { "de todos los proyectos" };
    let mut lines = vec![match hours {
        Some(hours) => format!("Trabajos y entregas {whose} en las últimas {hours} h: {all}"),
        None => format!("Trabajos y entregas {whose}: {going} en marcha y los últimos terminados"),
    }];
    let hidden = all - rows.len();
    lines.extend(rows.into_iter().map(|row| row.text));
    if hidden > 0 { lines.push(format!("Y {hidden} más: usa sinceHoursAgo o folder para verlos.")); }
    if unseen > 0 { lines.push(format!("Y {unseen} de carpetas que este chat no puede abrir.")); }
    Ok(lines)
}

fn projects(db: &Store, only: Option<&str>) -> Result<Vec<String>, String> {
    if let Some(project) = only { return Ok(vec![project.to_owned()]); }
    let failed = |e: rusqlite::Error| format!("registro de Compute: {e}");
    let mut all = db.conn.prepare("SELECT project_id FROM compute_projects ORDER BY project_id").map_err(failed)?;
    let rows = all.query_map([], |row| row.get(0)).map_err(failed)?;
    rows.collect::<Result<_, _>>().map_err(failed)
}
