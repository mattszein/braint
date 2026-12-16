use rusqlite::Connection;

const MIGRATIONS: &[(&str, &str)] = &[
    ("0001_entries", include_str!("0001_entries.sql")),
    ("0002_tags", include_str!("0002_tags.sql")),
    ("0003_activity", include_str!("0003_activity.sql")),
    (
        "0004_remove_capture",
        include_str!("0004_remove_capture.sql"),
    ),
    ("0005_todo_to_task", include_str!("0005_todo_to_task.sql")),
    ("0006_entry_links", include_str!("0006_entry_links.sql")),
    (
        "0007_scheduler_state",
        include_str!("0007_scheduler_state.sql"),
    ),
];

pub fn run(conn: &mut Connection) -> rusqlite::Result<()> {
    conn.execute_batch("CREATE TABLE IF NOT EXISTS __migrations (name TEXT PRIMARY KEY);")?;
    for (name, sql) in MIGRATIONS {
        let exists: bool = conn
            .query_row("SELECT 1 FROM __migrations WHERE name = ?1", [name], |_| {
                Ok(true)
            })
            .unwrap_or(false);
        if !exists {
            conn.execute_batch(sql)?;
            conn.execute("INSERT INTO __migrations (name) VALUES (?1)", [name])?;
        }
    }
    Ok(())
}
