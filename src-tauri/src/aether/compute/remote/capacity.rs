//! Slot accounting over immutable approved targets, not today's mutable registry aliases.

use super::{Capacity, Role, Target};
use crate::aether::compute::{continuity, machines, node, store::{Record, Store}, upload};
use rusqlite::Connection;

const INVALID: &str = "no se pudo validar la identidad guardada de un trabajo ocupado";

fn frozen_target(record: &Record) -> Result<Option<Target>, String> {
    let route = &record.plan.route;
    // A route predating the SSH binding is never reinterpreted as an
    // approval. It can only retain the conservative registry-based hold.
    if !["host", "port", "user", "role", "fingerprint", "machine", "wire_sha", "target"]
        .iter().any(|key| route.get(*key).is_some()) {
        return Ok(None);
    }
    let target = match record.plan.run.recipe.name.as_str() {
        "full" | "release" | aether_run::windows_release::RECIPE | crate::aether::compute::auto::delivery::RECIPE => {
            node::bound_target(record)?
        }
        "source-pack" => upload::bound_target(record)?,
        _ if record.agent().is_some() => continuity::bound_target(record)?,
        _ => return Err(INVALID.into()),
    };
    if !machines::alias_ok(&target.machine)
        || !machines::endpoint_ok(&target.host, &target.user, target.port)
        || !machines::identity_ok(&target.identity)
        || !machines::valid_fingerprint(&target.fingerprint)
    {
        return Err(INVALID.into());
    }
    Ok(Some(target))
}

fn frozen_blocks(current: &Target, candidate: &Target) -> bool {
    if current.machine == candidate.machine { return true; }
    let same_endpoint = current.port == candidate.port && current.host.eq_ignore_ascii_case(&candidate.host);
    let same_pin = current.fingerprint == candidate.fingerprint;
    (same_endpoint || same_pin)
        && (candidate.user == current.user || (current.role == Role::Build && candidate.role == Role::Build))
}

fn legacy_blocks(db: &Connection, id: &str, current: &Target) -> Result<bool, String> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM runs r JOIN compute_machines m ON r.destination=m.machine_id
            WHERE r.run_id=?1 AND m.fingerprint=?2
              AND (m.username=?3 OR (?4 AND EXISTS (
                SELECT 1 FROM compute_machine_roles mr WHERE mr.machine_id=m.machine_id AND mr.role='build'))))",
        rusqlite::params![id, current.fingerprint, current.user, current.role == Role::Build],
        |row| row.get(0),
    ).map_err(|_| INVALID.into())
}

pub(super) fn busy(db: &Connection, current: &Target) -> Result<bool, String> {
    Ok(!matches!(capacity(db, current, "")?, Capacity::Clear))
}

pub(super) fn capacity(db: &Connection, current: &Target, project: &str) -> Result<Capacity, String> {
    let agent_concurrent = current.role == Role::Agent
        && machines::has_cap(db, &current.machine, aether_run::agent::CONCURRENCY_CAPABILITY).unwrap_or(false);
    let build_queued = current.role == Role::Build
        && machines::has_cap(db, &current.machine, aether_run::BUILD_QUEUE_CAPABILITY).unwrap_or(false);
    let mut result = Capacity::Clear;
    Store::visit_occupied(db, |record| {
        if record.plan.run.recipe.name == "source-pack" && (agent_concurrent || build_queued) {
            return Ok(());
        }
        let blocked = match frozen_target(record)? {
            Some(target) => {
                if (agent_concurrent && target.role == Role::Agent)
                    || (build_queued && target.role == Role::Build)
                {
                    false
                } else {
                    frozen_blocks(current, &target)
                }
            }
            None => record.plan.run.destination == current.machine || legacy_blocks(db, record.id(), current)?,
        };
        if blocked {
            if record.plan.run.project == project {
                if !matches!(&result, Capacity::SameProject(_)) {
                    result = Capacity::SameProject(record.id().into());
                }
            } else if matches!(&result, Capacity::Clear) {
                result = Capacity::OtherProject;
            }
        }
        Ok(())
    }).map_err(|_| INVALID.to_string())?;
    Ok(result)
}

/// Count unresolved non-transfer runs currently tracked against the same physical target/role.
pub(super) fn active_count(db: &Connection, current: &Target) -> Result<usize, String> {
    let mut count = 0usize;
    Store::visit_occupied(db, |record| {
        if record.plan.run.recipe.name == "source-pack" {
            return Ok(());
        }
        let matches = match frozen_target(record)? {
            Some(target) => frozen_blocks(current, &target),
            None => record.plan.run.destination == current.machine || legacy_blocks(db, record.id(), current)?,
        };
        if matches {
            count += 1;
        }
        Ok(())
    }).map_err(|_| INVALID.to_string())?;
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(role: Role, host: &str, port: u16, user: &str, pin: &str) -> Target {
        Target {
            role,
            machine: "lab".into(),
            user: user.into(),
            host: host.into(),
            port,
            trust: machines::MachineTrust::Own,
            fingerprint: pin.into(),
            identity: "/key".into(),
            machine_revision: 1,
            grant_revision: 1,
            wire_sha: "a".repeat(64),
            profile: None,
            manual_window: None,
            stops_ms: None,
            registry: None,
            state_id: Some("b".repeat(64)),
        }
    }

    #[test]
    fn immutable_target_holds_survive_alias_pin_and_role_changes() {
        let original = target(
            Role::Build,
            "builder.invalid",
            22,
            "builder",
            "SHA256:aaaaaaaaaaaaaaaaaaaaaa",
        );
        let mut alias_same_pin = target(
            Role::Build,
            "builder.invalid",
            22,
            "builder",
            "SHA256:aaaaaaaaaaaaaaaaaaaaaa",
        );
        alias_same_pin.machine = "other-alias".into();
        let mut alias_rotated_pin = target(
            Role::Build,
            "builder.invalid",
            22,
            "builder",
            "SHA256:bbbbbbbbbbbbbbbbbbbbbb",
        );
        alias_rotated_pin.machine = "other-alias".into();
        let mut alias_rotated_role = target(
            Role::Agent,
            "builder.invalid",
            22,
            "builder",
            "SHA256:cccccccccccccccccccccc",
        );
        alias_rotated_role.machine = "other-alias".into();
        let mut same_pin_other_endpoint = target(
            Role::Build,
            "alternate.invalid",
            22,
            "builder",
            "SHA256:aaaaaaaaaaaaaaaaaaaaaa",
        );
        same_pin_other_endpoint.machine = "other-alias".into();
        assert!(frozen_blocks(&alias_same_pin, &original));
        assert!(frozen_blocks(&alias_rotated_pin, &original));
        assert!(frozen_blocks(&alias_rotated_role, &original));
        assert!(frozen_blocks(&same_pin_other_endpoint, &original));
    }

    #[test]
    fn different_agent_account_does_not_take_the_same_host_build_slot() {
        let current = target(
            Role::Agent,
            "builder.invalid",
            22,
            "agent",
            "SHA256:aaaaaaaaaaaaaaaaaaaaaa",
        );
        let mut build = target(
            Role::Build,
            "builder.invalid",
            22,
            "builder",
            "SHA256:bbbbbbbbbbbbbbbbbbbbbb",
        );
        build.machine = "other".into();
        assert!(!frozen_blocks(&current, &build));
        let same_user = target(
            Role::Build,
            "other.invalid",
            22,
            "agent",
            "SHA256:cccccccccccccccccccccc",
        );
        assert!(frozen_blocks(&current, &same_user));
    }
}
