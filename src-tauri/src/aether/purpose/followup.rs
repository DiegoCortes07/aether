//! Autonomous cross-chat follow-up engine (S4, S11-S14, S19-S21).
//!
//! Runs inside `Lookout::check` every `5_000 ms` (before the empty-events early return)
//! so persisted purposes and watches catch up even when the live event ring is cold
//! after a restart. Every delivered notice is written via `projection::display`
//! (withheld from model context) and explicitly states non-action.
use super::conflicts;
use super::evidence::{normalized_claim_key, IntegrationCache, Link, Probe, Signal, SignalKind};
use super::triage::{self, TriageChoice, TriageLimiter, TriageRelation};
use super::{select, Aether};
use crate::aether::attention::compute_watch;
use crate::aether::attention::proactivity::{self, Budget, DeliveryAction, FocusState, Tier};
use crate::aether::attention::{goals, root, usable_id};
use crate::aether::read_progress;
use crate::assistant::{self, clean, short_session};
use crate::model::Kind;
use crate::persistence::goal_watches::{FollowupClaim, GoalWatch};
use crate::persistence::purposes::{Book, Purpose, Scope};
use crate::persistence::Memory;
use std::collections::{HashMap, HashSet};

pub(in crate::aether) const TICK_MS: u64 = 5_000;
const HOUR_MS: u64 = 3_600_000;
const DEEP_FOCUS_WINDOW_MS: u64 = 30 * 60_000;
const MAX_DIGEST_ITEMS: usize = 5;
pub(in crate::aether) const NON_ACTION_LINE: &str = "No ejecuté ni aprobé nada.";

#[derive(Clone, Debug)]
struct CandidateNotice {
    claim: FollowupClaim,
    tier: Tier,
    title: String,
    what: String,
    why: String,
    changed: String,
    next_step: String,
    finish_watch: Option<(String, GoalWatch)>,
}

impl CandidateNotice {
    fn single_message(&self) -> String {
        format!(
            "Seguimiento · «{}»: {}\nPor qué importa: {}\nQué cambió: {}\nSiguiente paso sugerido: {}\n{}",
            self.title, self.what, self.why, self.changed, self.next_step, NON_ACTION_LINE
        )
    }

    fn digest_line(&self, index: usize) -> String {
        format!(
            "{index}. [{}] «{}»: {} — {} {} Siguiente paso: {}",
            self.tier.label(), self.title, self.what, self.why, self.changed, self.next_step
        )
    }
}

/// Evaluates all open visible purposes and cross-chat watches in the current conversation
/// family. Returns `false` if the chat is busy (so startup catch-up retries on the next
/// idle tick without losing `is_first_tick`), or `true` once the scan completes.
pub(in crate::aether) fn tick(
    aether: &Aether,
    now: u64,
    integration_cache: &mut IntegrationCache,
    triage_limiter: &mut TriageLimiter,
    is_first_tick: bool,
) -> bool {
    let Some(db) = aether.assistant.memory() else { return true; };
    let Some((family, current_chat)) = aether.conversation.lock().unwrap()
        .as_ref().map(|b| (b.family.clone(), b.current.clone()))
    else { return true; };
    if db.purposes_excluded(&current_chat) { return true; }

    // Never interrupt an active turn, confirmation card, or queued backlog.
    let Ok(_turn) = aether.turn.try_lock() else { return false; };
    if aether.question_expires().is_some() || aether.backlog.lock().unwrap().is_some() {
        return false;
    }

    let current_project = aether.thread.destination(Some(&current_chat))
        .map(|d| assistant::norm(&d.worktree.to_string_lossy()));

    // Primary family overview scan (`project: None, overview: true`).
    let overview_scope = Scope {
        family: family.clone(),
        chat: current_chat.clone(),
        project: None,
        overview: true,
    };
    let Ok(Some(mut book)) = db.purpose_book(&overview_scope) else { return true; };

    // Also include `restricted=1` purposes explicitly scoped to `current_project` or owned by `current_chat`
    // (never leaking restricted purposes from other projects/chats).
    let mut seen_ids: HashSet<i64> = book.items.iter().map(|p| p.id).collect();
    if let Some(ref proj) = current_project {
        let proj_scope = Scope {
            family: family.clone(),
            chat: current_chat.clone(),
            project: Some(proj.clone()),
            overview: false,
        };
        if let Ok(Some(proj_book)) = db.purpose_book(&proj_scope) {
            for item in proj_book.items {
                if seen_ids.insert(item.id) {
                    book.items.push(item);
                }
            }
        }
    }
    if let Ok(owned) = db.purpose_owner_restricted(&family, &current_chat) {
        for item in owned {
            if seen_ids.insert(item.id) {
                book.items.push(item);
            }
        }
    }

    let events = aether.assistant.events();
    let probe = Probe::new(aether, &events, now);
    let notify_settings = db.notify_settings();
    let (mut routine_used, mut emergency_used) = db.followup_delivered_counts(&family, now.saturating_sub(HOUR_MS));
    let last_user_turn = db.context_turns(&current_chat, i64::MAX, 4)
        .into_iter().rev().find(|t| t.role == "user");

    let mut deliverables: Vec<CandidateNotice> = Vec::new();
    let mut seen_keys: HashSet<String> = HashSet::new();

    for item in &book.items {
        if item.forget || select::closed(item) || item.title.is_empty() {
            continue;
        }
        // Strict double-layer S19 confinement for `restricted=1` purposes.
        if !restricted_allowed(item, &current_chat, current_project.as_deref()) {
            continue;
        }
        let muted = item.get("mute").is_some();
        let Some(link) = item.get("wait").and_then(|body| serde_json::from_str::<Link>(body).ok()) else {
            continue;
        };
        let after = item.get("cursor")
            .and_then(|s| s.parse::<u64>().ok())
            .or_else(|| item.parts.get("wait").map(|p| p.at))
            .unwrap_or(item.started);
        let signals = probe.signals_cached(&link, after, integration_cache);
        if signals.is_empty() {
            continue;
        }
        let blocked = is_goal_blocked(item);
        let focus = focus_state_for(item, &book, current_project.as_deref(), last_user_turn.as_ref(), now);
        for sig in signals {
            if !seen_keys.insert(sig.key.clone()) {
                continue;
            }
            if matches!(db.followup_claim_state(&sig.key).as_deref(), Some("delivered" | "suppressed")) {
                continue;
            }
            let tier = proactivity::classify_signal(sig.kind, blocked, true);
            let budget = Budget {
                notify_enabled: notify_settings.enabled,
                per_hour: notify_settings.per_hour,
                routine_delivered_last_hour: routine_used,
                emergency_delivered_last_hour: emergency_used,
            };
            let action = proactivity::decide(tier, focus, budget, muted);
            let candidate = build_purpose_notice(&family, &current_chat, item, &sig, tier, blocked, now);
            match action {
                DeliveryAction::Suppress | DeliveryAction::PersistOnly => {
                    let mut c = candidate.claim;
                    c.state = "suppressed".into();
                    let _ = db.followup_record_claim(&c);
                }
                DeliveryAction::Defer => {
                    let mut c = candidate.claim;
                    c.state = "deferred".into();
                    let _ = db.followup_record_claim(&c);
                }
                DeliveryAction::DeliverNow => {
                    if tier == Tier::Relevant { routine_used += 1; }
                    if tier == Tier::Blocking { emergency_used += 1; }
                    deliverables.push(candidate);
                }
            }
        }
    }

    // Cross-chat family watch unification (S13) + interrupted/aborted session cleanup.
    collect_family_watch_candidates(
        aether,
        &db,
        &family,
        &current_chat,
        current_project.as_deref(),
        &book,
        &events,
        last_user_turn.as_ref(),
        notify_settings,
        &mut routine_used,
        &mut emergency_used,
        now,
        &mut seen_keys,
        &mut deliverables,
    );

    // Read-only Compute idle-VM & spend cutoff warnings (`runs.db` only if file exists).
    for alert in compute_watch::scan(&db, now) {
        if !seen_keys.insert(alert.claim_key.clone()) { continue; }
        if matches!(db.followup_claim_state(&alert.claim_key).as_deref(), Some("delivered" | "suppressed")) {
            continue;
        }
        let budget = Budget {
            notify_enabled: notify_settings.enabled,
            per_hour: notify_settings.per_hour,
            routine_delivered_last_hour: routine_used,
            emergency_delivered_last_hour: emergency_used,
        };
        let claim = FollowupClaim {
            claim_key: alert.claim_key,
            family: family.clone(),
            purpose_root: None,
            watch_turn: None,
            tier: alert.tier.as_str().into(),
            state: "delivered".into(),
            event_ts: alert.event_ts,
            claimed_ms: now,
            chat: Some(current_chat.clone()),
            summary: alert.summary,
        };
        match proactivity::decide(alert.tier, FocusState::AlignedOrIdle, budget, false) {
            DeliveryAction::DeliverNow => {
                if alert.tier == Tier::Relevant { routine_used += 1; }
                if alert.tier == Tier::Blocking { emergency_used += 1; }
                deliverables.push(CandidateNotice {
                    claim,
                    tier: alert.tier,
                    title: alert.title,
                    what: alert.what,
                    why: alert.why,
                    changed: alert.changed,
                    next_step: alert.next_step,
                    finish_watch: None,
                });
            }
            DeliveryAction::Defer => {
                let mut c = claim;
                c.state = "deferred".into();
                let _ = db.followup_record_claim(&c);
            }
            _ => {}
        }
    }

    // Cross-agent file collision / mission overlap and decision-invalidation warnings.
    let mut conflict_notices = conflicts::scan_collisions(aether, &book, &current_chat, current_project.as_deref(), now);
    conflict_notices.extend(conflicts::scan_decision_invalidations(aether, &book, &current_chat, current_project.as_deref(), now));
    for notice in conflict_notices {
        if !seen_keys.insert(notice.claim_key.clone()) { continue; }
        if matches!(db.followup_claim_state(&notice.claim_key).as_deref(), Some("delivered" | "suppressed")) {
            continue;
        }
        let budget = Budget {
            notify_enabled: notify_settings.enabled,
            per_hour: notify_settings.per_hour,
            routine_delivered_last_hour: routine_used,
            emergency_delivered_last_hour: emergency_used,
        };
        let claim = FollowupClaim {
            claim_key: notice.claim_key,
            family: family.clone(),
            purpose_root: notice.purpose_root,
            watch_turn: None,
            tier: notice.tier.as_str().into(),
            state: "delivered".into(),
            event_ts: notice.event_ts,
            claimed_ms: now,
            chat: Some(current_chat.clone()),
            summary: notice.summary,
        };
        match proactivity::decide(notice.tier, FocusState::UnrelatedFocus, budget, false) {
            DeliveryAction::DeliverNow => {
                if notice.tier == Tier::Blocking { emergency_used += 1; }
                deliverables.push(CandidateNotice {
                    claim,
                    tier: notice.tier,
                    title: notice.title,
                    what: notice.what,
                    why: notice.why,
                    changed: notice.changed,
                    next_step: notice.next_step,
                    finish_watch: None,
                });
            }
            DeliveryAction::Defer => {
                let mut c = claim;
                c.state = "deferred".into();
                let _ = db.followup_record_claim(&c);
            }
            _ => {}
        }
    }

    // Optional cheap-model `/triage` pass for unmatched recent session completions/asks (default Off).
    let triage_choice = db.triage_model();
    if triage_choice != TriageChoice::Off {
        collect_triage_candidates(
            aether,
            &db,
            &family,
            &current_chat,
            current_project.as_deref(),
            &book,
            &events,
            &triage_choice,
            triage_limiter,
            last_user_turn.as_ref(),
            notify_settings,
            &mut routine_used,
            &mut emergency_used,
            now,
            &mut seen_keys,
            &mut deliverables,
        );
    }

    if deliverables.is_empty() {
        return true;
    }

    // Prioritize highest tier first, then newest event timestamp, then stable key.
    deliverables.sort_by(|a, b| {
        b.tier.cmp(&a.tier)
            .then_with(|| b.claim.event_ts.cmp(&a.claim.event_ts))
            .then_with(|| a.claim.claim_key.cmp(&b.claim.claim_key))
    });

    let engine = aether.me.get().cloned().unwrap_or_default();

    // Startup catch-up coalescing: on first tick with >= 2 offline signals, emit ONE
    // prioritized digest and record all claim keys atomically in one Immediate transaction.
    if is_first_tick && deliverables.len() >= 2 {
        let digest = format_digest(&deliverables);
        let claims: Vec<FollowupClaim> = deliverables.iter().map(|d| d.claim.clone()).collect();
        if db.followup_commit_delivery(&family, &current_chat, &claims, &digest, now).unwrap_or(false) {
            for d in &deliverables {
                if let Some((ref wchat, ref watch)) = d.finish_watch {
                    let _ = db.finish_goal_watch(wchat, watch, true);
                }
            }
            Aether::emit_background_notice(&engine, &aether.sink, Some(&current_chat), digest);
        }
        return true;
    }

    for item in deliverables {
        let text = item.single_message();
        if db.followup_commit_delivery(&family, &current_chat, std::slice::from_ref(&item.claim), &text, now)
            .unwrap_or(false)
        {
            if let Some((ref wchat, ref watch)) = item.finish_watch {
                let _ = db.finish_goal_watch(wchat, watch, true);
            }
            Aether::emit_background_notice(&engine, &aether.sink, Some(&current_chat), text);
        }
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn collect_family_watch_candidates(
    aether: &Aether,
    db: &Memory,
    family: &str,
    current_chat: &str,
    current_project: Option<&str>,
    book: &Book,
    events: &[crate::model::AgentEvent],
    last_user_turn: Option<&crate::persistence::AetherTurn>,
    notify_settings: crate::persistence::NotifySettings,
    routine_used: &mut u32,
    emergency_used: &mut u32,
    now: u64,
    seen_keys: &mut HashSet<String>,
    deliverables: &mut Vec<CandidateNotice>,
) {
    let Ok(watches) = db.goal_watches_in_family(family) else { return; };
    if watches.is_empty() { return; }
    let hidden = aether.hidden_session_ids();
    let rows = assistant::session_rows(events);
    let mut by_id: HashMap<&str, Vec<&crate::model::AgentEvent>> = HashMap::new();
    for e in events.iter().filter(|e| root(e)) {
        by_id.entry(&e.session_id).or_default().push(e);
    }

    for (watch_chat, watch) in watches {
        // Same-chat watches without a linked purpose stay handled by `goals::notify`
        // unless we are handling cross-chat delivery (`watch_chat != current_chat`).
        if watch_chat == current_chat && watch.purpose_root.is_none() {
            continue;
        }
        if !usable_id(&watch.session)
            || hidden.contains(read_progress::bare_session_id(&watch.session))
        {
            continue;
        }
        let linked_purpose = match watch.purpose_root {
            Some(root) => match book.items.iter().find(|p| p.id == root) {
                Some(p) => Some(p),
                // Linked purpose is absent from `book.items` (for example a `restricted=1`
                // purpose confined to another chat/project, or already retired/forgotten).
                // Never leak or consume a watch whose linked purpose is not visible here.
                None => continue,
            },
            None => None,
        };
        if let Some(p) = linked_purpose {
            if p.forget || select::closed(p) || p.get("mute").is_some() {
                let _ = db.finish_goal_watch(&watch_chat, &watch, true);
                continue;
            }
            if !restricted_allowed(p, current_chat, current_project) {
                continue;
            }
        }
        let Some(row) = rows.iter().find(|r| r.id == watch.session && !r.spawned && r.parent.is_none()) else {
            continue;
        };
        if row.project.as_deref().is_some_and(|p| aether.assistant.internal_folder(p)) {
            continue;
        }
        let Some(sess_events) = by_id.get(row.id.as_str()) else { continue; };
        let own: Vec<_> = sess_events.iter().copied()
            .filter(|e| goals::origin(e) == Some(watch.source.as_str()))
            .collect();
        if own.is_empty() { continue; }
        let tag = short_session(&row.id);

        if row.state == "interrupted" && row.last_ts > watch.after && row.last_ts <= now {
            let key = normalized_claim_key(&watch.source, &watch.session, row.last_ts, "interrupted");
            if !seen_keys.insert(key.clone())
                || matches!(db.followup_claim_state(&key).as_deref(), Some("delivered" | "suppressed"))
            {
                let _ = db.finish_goal_watch(&watch_chat, &watch, true);
                continue;
            }
            let title = linked_purpose.map(|p| clean(&p.title, 100)).unwrap_or_else(|| format!("sesión #{tag}"));
            let tier = Tier::Relevant;
            let focus = linked_purpose
                .map(|p| focus_state_for(p, book, current_project, last_user_turn, now))
                .unwrap_or(FocusState::AlignedOrIdle);
            let budget = Budget {
                notify_enabled: notify_settings.enabled,
                per_hour: notify_settings.per_hour,
                routine_delivered_last_hour: *routine_used,
                emergency_delivered_last_hour: *emergency_used,
            };
            let claim = FollowupClaim {
                claim_key: key,
                family: family.to_owned(),
                purpose_root: watch.purpose_root,
                watch_turn: Some(watch.turn),
                tier: tier.as_str().into(),
                state: "delivered".into(),
                event_ts: row.last_ts,
                claimed_ms: now,
                chat: Some(current_chat.to_owned()),
                summary: clean(&format!("«{title}»: sesión #{tag} interrumpida antes de entregar informe"), 180),
            };
            match proactivity::decide(tier, focus, budget, false) {
                DeliveryAction::DeliverNow => {
                    *routine_used += 1;
                    deliverables.push(CandidateNotice {
                        claim,
                        tier,
                        title: title.clone(),
                        what: format!("La sesión #{tag} se interrumpió antes de entregar un informe."),
                        why: format!("Importa porque el seguimiento de «{title}» dependía de esa sesión y ya no avanza sola."),
                        changed: "La sesión pasó a estado interrumpido y se cerró el aviso pendiente para evitar avisos obsoletos.".into(),
                        next_step: format!("Revisa la terminal de #{tag} o reanúdala manualmente si quieres continuar."),
                        finish_watch: Some((watch_chat, watch)),
                    });
                }
                DeliveryAction::Defer => {
                    let mut c = claim;
                    c.state = "deferred".into();
                    let _ = db.followup_record_claim(&c);
                    let _ = db.finish_goal_watch(&watch_chat, &watch, true);
                }
                _ => {
                    let _ = db.finish_goal_watch(&watch_chat, &watch, true);
                }
            }
            continue;
        }

        if watch_chat != current_chat && goals::reported(&own, watch.after, now) {
            let report_ts = own.iter().copied().rev()
                .find(|e| root(e) && !assistant::pi_metadata(e) && e.declares_roster_work_done())
                .map_or(row.last_ts, |e| e.ts);
            let key = normalized_claim_key(&watch.source, &watch.session, report_ts, SignalKind::Reported.slug());
            if !seen_keys.insert(key.clone())
                || matches!(db.followup_claim_state(&key).as_deref(), Some("delivered" | "suppressed"))
            {
                let _ = db.finish_goal_watch(&watch_chat, &watch, true);
                continue;
            }
            let title = linked_purpose.map(|p| clean(&p.title, 100)).unwrap_or_else(|| format!("sesión #{tag}"));
            let blocked = linked_purpose.is_some_and(is_goal_blocked);
            let tier = proactivity::classify_signal(SignalKind::Reported, blocked, true);
            let focus = linked_purpose
                .map(|p| focus_state_for(p, book, current_project, last_user_turn, now))
                .unwrap_or(FocusState::AlignedOrIdle);
            let budget = Budget {
                notify_enabled: notify_settings.enabled,
                per_hour: notify_settings.per_hour,
                routine_delivered_last_hour: *routine_used,
                emergency_delivered_last_hour: *emergency_used,
            };
            let claim = FollowupClaim {
                claim_key: key,
                family: family.to_owned(),
                purpose_root: watch.purpose_root,
                watch_turn: Some(watch.turn),
                tier: tier.as_str().into(),
                state: "delivered".into(),
                event_ts: report_ts,
                claimed_ms: now,
                chat: Some(current_chat.to_owned()),
                summary: clean(&format!("«{title}»: #{tag} entregó informe (sin verificar)"), 180),
            };
            match proactivity::decide(tier, focus, budget, false) {
                DeliveryAction::DeliverNow => {
                    if tier == Tier::Relevant { *routine_used += 1; }
                    deliverables.push(CandidateNotice {
                        claim,
                        tier,
                        title: title.clone(),
                        what: format!("La sesión #{tag} entregó su informe de cierre (sin verificar todavía)."),
                        why: if blocked {
                            format!("Importa porque puede desbloquear «{title}» una vez que revises y verifiques el resultado.")
                        } else {
                            format!("Importa para revisar el resultado de «{title}» y decidir el siguiente paso.")
                        },
                        changed: "Pasó de en curso a tener un informe entregado; aún no hay recibo de verificación ni integración.".into(),
                        next_step: format!("Revisa el diff o la salida de #{tag} y ejecuta las pruebas antes de darlo por válido."),
                        finish_watch: Some((watch_chat, watch)),
                    });
                }
                DeliveryAction::Defer => {
                    let mut c = claim;
                    c.state = "deferred".into();
                    let _ = db.followup_record_claim(&c);
                }
                _ => {}
            }
        }
    }
}

/// Renders compact deferred-inbox lines for `<purpose_index>` on user check-in,
/// strictly filtered to purposes already visible in `book` (honoring S19 isolation).
pub(super) fn deferred_inbox_lines(db: &Memory, family: &str, book: &Book) -> Vec<String> {
    let visible_roots: HashSet<i64> = book.items.iter()
        .filter(|p| !p.forget && !select::closed(p) && p.get("mute").is_none())
        .map(|p| p.id)
        .collect();
    if visible_roots.is_empty() {
        return Vec::new();
    }
    db.followup_deferred_inbox(family, 8)
        .into_iter()
        .filter(|c| c.purpose_root.is_some_and(|r| visible_roots.contains(&r)))
        .take(3)
        .map(|c| {
            let safe = clean(&c.summary, 140).replace('<', "‹").replace('>', "›");
            format!("#{} · {safe}", c.purpose_root.unwrap_or_default())
        })
        .collect()
}

fn restricted_allowed(item: &Purpose, current_chat: &str, current_project: Option<&str>) -> bool {
    if !item.restricted {
        return true;
    }
    if item.owner == current_chat {
        return true;
    }
    match (item.project.as_deref(), current_project) {
        (Some(p), Some(cur)) => assistant::norm(p) == assistant::norm(cur),
        _ => false,
    }
}

fn is_goal_blocked(item: &Purpose) -> bool {
    item.status == "blocked"
        || item.get("block").is_some()
        || item.entries.iter().any(|e| e.status == "active" && e.entry_type == "blocker")
}

fn active_blocker_hint(item: &Purpose) -> Option<String> {
    item.entries.iter()
        .filter(|e| e.status == "active" && e.entry_type == "blocker")
        .max_by_key(|e| (e.updated_at, e.id))
        .map(|e| clean(&e.summary, 90))
        .or_else(|| item.get("block").map(|b| clean(b, 90)))
}

fn focus_state_for(
    item: &Purpose,
    book: &Book,
    current_project: Option<&str>,
    last_user_turn: Option<&crate::persistence::AetherTurn>,
    now: u64,
) -> FocusState {
    if book.focus == Some(item.id) {
        return FocusState::AlignedOrIdle;
    }
    let Some(turn) = last_user_turn else {
        return FocusState::AlignedOrIdle;
    };
    if now.saturating_sub(turn.ts) > DEEP_FOCUS_WINDOW_MS {
        return FocusState::AlignedOrIdle;
    }
    if let Some(focused_id) = book.focus {
        if focused_id != item.id {
            return FocusState::UnrelatedFocus;
        }
    }
    let turn_terms = select::terms(&turn.text);
    let goal_terms = select::terms(&item.title);
    let same_project = match (item.project.as_deref(), current_project) {
        (Some(p), Some(cur)) => assistant::norm(p) == assistant::norm(cur),
        _ => false,
    };
    if !turn_terms.is_empty() && turn_terms.is_disjoint(&goal_terms) && !same_project {
        return FocusState::UnrelatedFocus;
    }
    FocusState::AlignedOrIdle
}

fn build_purpose_notice(
    family: &str,
    current_chat: &str,
    item: &Purpose,
    sig: &Signal,
    tier: Tier,
    blocked: bool,
    now: u64,
) -> CandidateNotice {
    let title = clean(&item.title, 100);
    let blocker_hint = active_blocker_hint(item);
    let what = clean(&sig.detail, 220);

    let (why, changed, next_step) = match sig.kind {
        SignalKind::Reported => (
            if blocked {
                match &blocker_hint {
                    Some(b) => format!("Puede ayudar a destrabar «{title}» (bloqueo actual: {b}), pero sigue sin verificarse."),
                    None => format!("Puede ayudar a destrabar «{title}», aunque el informe del agente no equivale a verificación."),
                }
            } else {
                format!("Permite revisar el avance de «{title}» antes de continuar.")
            },
            "Pasó de esperar al agente a tener un informe entregado; falta comprobar el resultado y las pruebas.".into(),
            "Revisa los cambios entregados y ejecuta la verificación correspondiente antes de integrar.".into(),
        ),
        SignalKind::VerificationPassed => (
            if blocked {
                match &blocker_hint {
                    Some(b) => format!("Desbloquea «{title}» con evidencia local verificada (bloqueo previo: {b})."),
                    None => format!("Desbloquea «{title}» con un recibo local de verificación aprobada."),
                }
            } else {
                format!("Acredita con recibo local la revisión probada de «{title}».")
            },
            "Ahora existe un recibo local `verify_run` aprobado para esa revisión concreta (aún no acredita integración ni binario instalado).".into(),
            "Decide si ya quieres integrar esa rama o retomar el siguiente paso del objetivo.".into(),
        ),
        SignalKind::VerificationFailed => (
            format!("Impide avanzar en «{title}» porque la verificación registrada falló."),
            "El último recibo local `verify_run` cambió a estado fallido.".into(),
            "Revisa el fallo de verificación antes de intentar integrar o continuar.".into(),
        ),
        SignalKind::Integrated => (
            if blocked {
                format!("Confirma que la corrección que bloqueaba «{title}» ya fue integrada en `main`.")
            } else {
                format!("Confirma en Git y auditoría que el cambio de «{title}» ya está en `main`.")
            },
            if sig.detail.contains("falta recompilar/reiniciar") {
                "Está integrado en `main`, pero tu binario actual es anterior al commit y todavía necesita recompilar/reiniciar.".into()
            } else if sig.detail.contains("disponible en tu binario actual") {
                "Está integrado en `main` y disponible en tu binario actual.".into()
            } else {
                "Confirmado en `main` mediante auditoría aprobada y Git.".into()
            },
            if sig.detail.contains("falta recompilar/reiniciar") {
                "Recompila o reinicia Aether si necesitas ejecutar esa corrección antes de retomar el objetivo.".into()
            } else {
                "Ya puedes retomar el objetivo desde el punto donde quedó.".into()
            },
        ),
        SignalKind::NeedsInput | SignalKind::Permission => (
            format!("El trabajo vinculado a «{title}» no puede avanzar hasta que decidas o respondas."),
            "La sesión quedó detenida esperando permiso o respuesta humana.".into(),
            "Revisa la terminal del agente para aprobar, rechazar o responder directamente.".into(),
        ),
        SignalKind::Collision => (
            format!("Afecta directamente a «{title}» por riesgo de sobrescribir cambios entre agentes."),
            "El monitor registró una posible colisión de archivos.".into(),
            "Coordina o revisa los diffs antes de seguir editando o integrar.".into(),
        ),
        SignalKind::RepeatedFailure => (
            format!("Detiene el avance de «{title}» con un bucle de fallos repetidos."),
            "El monitor detectó fallos consecutivos en la ejecución.".into(),
            "Revisa el último error y decide si conviene intervenir o detener el agente.".into(),
        ),
        SignalKind::Stalled => (
            format!("El seguimiento de «{title}» lleva tiempo sin progreso observado."),
            "El monitor marcó la sesión como detenida o en pausa prolongada.".into(),
            "Comprueba si la terminal necesita entrada tuya o si conviene reiniciarla.".into(),
        ),
        SignalKind::Reopened => (
            format!("Actualiza el estado interno de «{title}»."),
            "La sesión volvió a abrir actividad posterior.".into(),
            "Sin acción requerida.".into(),
        ),
    };

    let summary = clean(&format!("«{title}»: {what}"), 180);
    let claim = FollowupClaim {
        claim_key: sig.key.clone(),
        family: family.to_owned(),
        purpose_root: Some(item.id),
        watch_turn: None,
        tier: tier.as_str().into(),
        state: "delivered".into(),
        event_ts: sig.at,
        claimed_ms: now,
        chat: Some(current_chat.to_owned()),
        summary,
    };

    CandidateNotice {
        claim,
        tier,
        title,
        what,
        why,
        changed,
        next_step,
        finish_watch: None,
    }
}

fn format_digest(items: &[CandidateNotice]) -> String {
    let mut out = format!(
        "Novedades pendientes tras reiniciar ({} actualizaciones):\n",
        items.len()
    );
    for (i, item) in items.iter().take(MAX_DIGEST_ITEMS).enumerate() {
        out.push_str(&item.digest_line(i + 1));
        out.push('\n');
    }
    if items.len() > MAX_DIGEST_ITEMS {
        out.push_str(&format!(
            "(+{} novedades más registradas en memoria)\n",
            items.len() - MAX_DIGEST_ITEMS
        ));
    }
    out.push_str(NON_ACTION_LINE);
    out
}

#[allow(clippy::too_many_arguments)]
fn collect_triage_candidates(
    aether: &Aether,
    db: &Memory,
    family: &str,
    current_chat: &str,
    current_project: Option<&str>,
    book: &Book,
    events: &[crate::model::AgentEvent],
    choice: &TriageChoice,
    limiter: &mut TriageLimiter,
    last_user_turn: Option<&crate::persistence::AetherTurn>,
    notify_settings: crate::persistence::NotifySettings,
    routine_used: &mut u32,
    emergency_used: &mut u32,
    now: u64,
    seen_keys: &mut HashSet<String>,
    deliverables: &mut Vec<CandidateNotice>,
) {
    let open_goals: Vec<&Purpose> = book.items.iter()
        .filter(|p| !p.forget && !select::closed(p) && !p.title.is_empty() && p.get("mute").is_none())
        .filter(|p| restricted_allowed(p, current_chat, current_project))
        .collect();
    if open_goals.is_empty() { return; }

    let bound_sessions: HashSet<String> = open_goals.iter()
        .filter_map(|p| p.get("wait").and_then(|b| serde_json::from_str::<Link>(b).ok()))
        .filter_map(|l| match l { Link::Session { id, .. } => Some(id), Link::Mission { .. } => None })
        .collect();
    let hidden = aether.hidden_session_ids();
    let foreground = aether.assistant.engine_info().effective;
    let snapshot = aether.assistant.engine_snapshot();
    let Some((_, provider)) = triage::resolve_provider(&aether.assistant, &snapshot, choice, foreground) else {
        return;
    };

    // Inspect at most one new unmatched root completion/question per tick (rate limiter enforces 1/60s & 20/hr).
    for ev in events.iter().rev() {
        if !root(ev) || assistant::pi_metadata(ev) || !usable_id(&ev.session_id) { continue; }
        if bound_sessions.contains(&ev.session_id)
            || hidden.contains(read_progress::bare_session_id(&ev.session_id))
            || ev.project.as_deref().is_some_and(|p| aether.assistant.internal_folder(p))
        {
            continue;
        }
        let noteworthy = (ev.kind == Kind::Message && (ev.declares_roster_work_done() || ev.asks))
            || ev.kind == Kind::PermissionRequest;
        if !noteworthy { continue; }
        let source = goals::origin(ev).unwrap_or("agent");
        let fp = format!("triage:{source}:{}:{}", ev.session_id, ev.ts);
        if limiter.has_seen(&fp) {
            continue;
        }
        if !limiter.within_rate_limit(now) {
            break;
        }
        let claim_key = format!("triage:{}:{}:{}", source, ev.session_id, ev.ts);
        if !seen_keys.insert(claim_key.clone())
            || matches!(db.followup_claim_state(&claim_key).as_deref(), Some("delivered" | "suppressed"))
        {
            continue;
        }
        let proj = ev.project.as_deref().map(assistant::base_name).unwrap_or("-");
        let tag = short_session(&ev.session_id);
        let summary = format!(
            "source={source} session=#{tag} project={proj} kind={:?} text={}",
            ev.kind,
            clean(ev.text.as_deref().unwrap_or(""), 220)
        );
        let Some(verdict) = triage::run_with_provider(
            provider.as_ref(), limiter, &fp, &summary, &open_goals, &aether.stop, now,
        ) else {
            break;
        };
        let Some(goal) = open_goals.iter().copied().find(|g| g.id == verdict.goal_id) else {
            break;
        };
        let title = clean(&goal.title, 100);
        let focus = focus_state_for(goal, book, current_project, last_user_turn, now);
        let budget = Budget {
            notify_enabled: notify_settings.enabled,
            per_hour: notify_settings.per_hour,
            routine_delivered_last_hour: *routine_used,
            emergency_delivered_last_hour: *emergency_used,
        };
        let relation_label = match verdict.relation {
            TriageRelation::Unblocks => "posible desbloqueo",
            TriageRelation::Invalidates => "posible invalidación de trabajo previo",
            TriageRelation::Conflicts => "posible conflicto entre tareas",
            TriageRelation::Relevant => "novedad relacionada",
            TriageRelation::Unrelated => break,
        };
        let claim = FollowupClaim {
            claim_key,
            family: family.to_owned(),
            purpose_root: Some(goal.id),
            watch_turn: None,
            tier: verdict.tier.as_str().into(),
            state: "delivered".into(),
            event_ts: ev.ts,
            claimed_ms: now,
            chat: Some(current_chat.to_owned()),
            summary: clean(&format!("«{title}» ({relation_label}): {}", verdict.reason), 180),
        };
        match proactivity::decide(verdict.tier, focus, budget, false) {
            DeliveryAction::DeliverNow => {
                if verdict.tier == Tier::Relevant { *routine_used += 1; }
                if verdict.tier == Tier::Blocking { *emergency_used += 1; }
                deliverables.push(CandidateNotice {
                    claim,
                    tier: verdict.tier,
                    title: title.clone(),
                    what: format!("Triaje auxiliar ({relation_label}) sobre sesión #{tag}: {}", verdict.reason),
                    why: format!("Podría relacionarse con «{title}» (clasificación auxiliar no verificada)."),
                    changed: format!("Se observó actividad nueva en #{tag} sin vínculo explícito previo."),
                    next_step: format!("Comprueba #{tag} y decide si aplica a «{title}»."),
                    finish_watch: None,
                });
            }
            DeliveryAction::Defer => {
                let mut c = claim;
                c.state = "deferred".into();
                let _ = db.followup_record_claim(&c);
            }
            _ => {}
        }
        break;
    }
}
