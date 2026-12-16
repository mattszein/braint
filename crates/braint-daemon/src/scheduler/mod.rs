//! Recurring task scheduler — checks templates at midnight and spawns daily instances.

use crate::server::state::DaemonState;
use braint_proto::{EntryChange, EntryKind, EntryLink, LinkType, PrincipalTag, TagSet};
use chrono::{Datelike, Local, Weekday};
use std::time::Duration;

/// Returns `true` if a recurring task with `schedule` should spawn today.
pub fn should_spawn(schedule: &str, today: Weekday) -> bool {
    match schedule {
        "daily" => true,
        "weekdays" => !matches!(today, Weekday::Sat | Weekday::Sun),
        "weekly" => today == Weekday::Mon,
        // monthly: always true; scheduler_state prevents duplicate spawns within same day.
        "monthly" => true,
        _ => false,
    }
}

/// Compute seconds until next local midnight.
fn secs_until_midnight() -> u64 {
    let now = Local::now();
    let tomorrow = (now.date_naive() + chrono::Duration::days(1))
        .and_hms_opt(0, 0, 0)
        .expect("valid midnight time");
    let tomorrow_local = tomorrow
        .and_local_timezone(Local)
        .single()
        .expect("unambiguous local time");
    tomorrow_local
        .signed_duration_since(now)
        .num_seconds()
        .max(1) as u64
}

/// Background task: sleep until next midnight, then check and spawn recurring entries.
pub async fn run(state: DaemonState) {
    loop {
        let sleep_secs = secs_until_midnight();
        tokio::time::sleep(Duration::from_secs(sleep_secs)).await;
        if let Err(e) = check_and_spawn(&state).await {
            tracing::warn!("scheduler error: {e}");
        }
    }
}

async fn check_and_spawn(state: &DaemonState) -> anyhow::Result<()> {
    let today = Local::now().date_naive();
    let today_str = today.format("%Y-%m-%d").to_string();
    let today_weekday = today.weekday();

    let templates = state
        .storage
        .lock()
        .await
        .list_recurring_templates()
        .map_err(|e| anyhow::anyhow!("storage error: {e}"))?;

    for template in templates {
        let schedule = template
            .tags
            .principal
            .iter()
            .find_map(|t| {
                if let PrincipalTag::Recurring(s) = t {
                    Some(s.clone())
                } else {
                    None
                }
            })
            .unwrap_or_default();

        if !should_spawn(&schedule, today_weekday) {
            continue;
        }

        let last_spawn = state
            .storage
            .lock()
            .await
            .get_last_spawn_date(template.id)
            .map_err(|e| anyhow::anyhow!("storage error: {e}"))?;

        if last_spawn.as_deref() == Some(&today_str) {
            continue;
        }

        let hlc = state.clock.now();
        let instance_id = braint_proto::EntryId::generate();

        let principal: Vec<PrincipalTag> = template
            .tags
            .principal
            .iter()
            .filter(|t| !matches!(t, PrincipalTag::Recurring(_)))
            .cloned()
            .chain([
                PrincipalTag::When("today".to_string()),
                PrincipalTag::Status("open".to_string()),
            ])
            .collect();

        let instance = braint_proto::Entry {
            id: instance_id,
            kind: EntryKind::Task,
            body: template.body.clone(),
            created_at: hlc,
            created_on_device: state.device_id,
            last_modified_at: hlc,
            last_modified_on_device: state.device_id,
            project: template.project.clone(),
            tags: TagSet {
                principal,
                free: template.tags.free.clone(),
            },
        };

        {
            let mut storage = state.storage.lock().await;
            storage
                .save(&instance)
                .map_err(|e| anyhow::anyhow!("save error: {e}"))?;
            storage
                .record_activity(EntryChange::Created, &instance)
                .map_err(|e| anyhow::anyhow!("activity error: {e}"))?;

            let created_at_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64;

            storage
                .save_link(&EntryLink {
                    from: template.id,
                    to: instance_id,
                    link_type: LinkType::ParentOf,
                    created_at_ms,
                })
                .map_err(|e| anyhow::anyhow!("link error: {e}"))?;

            storage
                .upsert_scheduler_state(template.id, &today_str)
                .map_err(|e| anyhow::anyhow!("scheduler state error: {e}"))?;
        }

        // Notify subscribers of the new instance.
        state.commit_change(EntryChange::Created, &instance).await;

        tracing::info!(
            "spawned recurring instance {} from template {} (schedule: {schedule})",
            instance_id,
            template.id
        );
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daily_always_spawns() {
        for wd in [
            Weekday::Mon,
            Weekday::Tue,
            Weekday::Wed,
            Weekday::Thu,
            Weekday::Fri,
            Weekday::Sat,
            Weekday::Sun,
        ] {
            assert!(should_spawn("daily", wd));
        }
    }

    #[test]
    fn weekdays_skips_weekend() {
        assert!(should_spawn("weekdays", Weekday::Mon));
        assert!(should_spawn("weekdays", Weekday::Fri));
        assert!(!should_spawn("weekdays", Weekday::Sat));
        assert!(!should_spawn("weekdays", Weekday::Sun));
    }

    #[test]
    fn weekly_only_monday() {
        assert!(should_spawn("weekly", Weekday::Mon));
        assert!(!should_spawn("weekly", Weekday::Tue));
        assert!(!should_spawn("weekly", Weekday::Sun));
    }

    #[test]
    fn unknown_schedule_no_spawn() {
        assert!(!should_spawn("biannually", Weekday::Mon));
    }
}
