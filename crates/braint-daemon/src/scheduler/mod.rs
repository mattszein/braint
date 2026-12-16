//! Recurring task scheduler — runs on startup and every 5 minutes using configured timezone.

use crate::server::state::DaemonState;
use braint_core::recurrence::should_spawn;
use braint_proto::{EntryId, WsEvent};
use chrono::{Local, NaiveDate, Utc};
use std::time::Duration;
use uuid::Uuid;

/// Fixed UUIDv5 namespace for deterministic recurring instance IDs (`template_id + YYYY-MM-DD`).
const RECURRING_SPAWN_NAMESPACE: Uuid = Uuid::from_bytes([
    0x7b, 0x3f, 0x84, 0x12, 0x90, 0x4e, 0x4c, 0x11, 0x9a, 0x22, 0x5f, 0x99, 0x01, 0x34, 0x8e, 0x02,
]);

/// Derive a deterministic UUIDv5 [`EntryId`] from `(template_id, YYYY-MM-DD)` so offline peers
/// spawning the same occurrence merge cleanly into one task during sync.
pub fn deterministic_spawn_id(template_id: EntryId, spawn_date: &str) -> EntryId {
    let key = format!("{}:{spawn_date}", template_id.0);
    EntryId(Uuid::new_v5(&RECURRING_SPAWN_NAMESPACE, key.as_bytes()))
}

/// Compute today's calendar date in the user's configured IANA timezone (or local system time).
pub fn today_in_timezone(tz_name: Option<&str>) -> NaiveDate {
    if let Some(raw) = tz_name
        && let Ok(tz) = raw.parse::<chrono_tz::Tz>()
    {
        return Utc::now().with_timezone(&tz).date_naive();
    }
    Local::now().date_naive()
}

/// Background loop: check immediately on daemon startup, then every 5 minutes.
pub async fn run(state: DaemonState) {
    let mut ticker = tokio::time::interval(Duration::from_secs(300));
    loop {
        ticker.tick().await;
        if let Err(e) = check_and_spawn(&state).await {
            tracing::warn!("scheduler error: {e}");
        }
    }
}

/// Evaluate all recurring templates against today's date in `state.config.timezone`.
pub async fn check_and_spawn(state: &DaemonState) -> anyhow::Result<usize> {
    let today = today_in_timezone(state.config.timezone.as_deref());
    check_and_spawn_for_date(state, today).await
}

/// Evaluate all recurring templates against an explicit `today` date and spawn due tasks once
/// atomically (single SQLite transaction: task + `parent_of` link + `scheduler_state` + `activity_log` + `sync_ops`).
pub async fn check_and_spawn_for_date(
    state: &DaemonState,
    today: NaiveDate,
) -> anyhow::Result<usize> {
    let today_str = today.format("%Y-%m-%d").to_string();
    let templates = state.storage.list_recurring_templates()?;
    let mut spawned = 0usize;

    for template in templates {
        let Some(raw_repeat) = template.tag_value("repeat") else {
            continue;
        };

        let last_spawn_str = state.storage.get_last_spawn_date(template.id)?;
        let last_spawn_date = last_spawn_str
            .as_deref()
            .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok());

        if !should_spawn(raw_repeat, today, last_spawn_date) {
            continue;
        }

        let instance_id = deterministic_spawn_id(template.id, &today_str);
        let entry = state
            .storage
            .spawn_recurring_instance(template.id, &today_str, instance_id)
            .await?;

        state.publish(WsEvent::EntryCreated {
            entry: entry.clone(),
        });
        state.publish_latest_activity();
        spawned += 1;

        tracing::info!(
            "spawned recurring instance {} from template {} (rule: {raw_repeat})",
            entry.id,
            template.id
        );
    }

    Ok(spawned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_id_is_stable_across_calls() {
        let template_id = EntryId(Uuid::nil());
        let a = deterministic_spawn_id(template_id, "2026-12-16");
        let b = deterministic_spawn_id(template_id, "2026-12-16");
        let c = deterministic_spawn_id(template_id, "2026-12-17");
        assert_eq!(a, b);
        assert_ne!(a, c);
    }

    #[test]
    fn timezone_date_parses_iana() {
        let _ = today_in_timezone(Some("America/Argentina/Buenos_Aires"));
        let _ = today_in_timezone(Some("UTC"));
        let _ = today_in_timezone(None);
    }
}
