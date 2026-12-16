//! WAL-mode read-only SQLite connection pool for concurrent queries.

use crate::error::Result;
use rusqlite::{Connection, OpenFlags};
use std::ops::{Deref, DerefMut};
use std::path::PathBuf;
use std::sync::Mutex;

/// Lightweight pool of read-only WAL SQLite connections.
///
/// Uses `std::sync::Mutex` only to pop/push idle connections (never held across I/O
/// or async awaits).
pub struct ReadPool {
    db_path: PathBuf,
    conns: Mutex<Vec<Connection>>,
    max_idle: usize,
}

impl ReadPool {
    pub fn new(db_path: PathBuf, max_idle: usize) -> Self {
        Self {
            db_path,
            conns: Mutex::new(Vec::new()),
            max_idle,
        }
    }

    /// Borrow a read-only SQLite connection from the pool (or open a new one).
    pub fn get(&self) -> Result<PooledConn<'_>> {
        let maybe_conn = self
            .conns
            .lock()
            .map_err(|_| crate::error::StorageError::ChannelClosed)?
            .pop();

        let conn = match maybe_conn {
            Some(c) => c,
            None => open_readonly(&self.db_path)?,
        };
        Ok(PooledConn {
            pool: self,
            conn: Some(conn),
        })
    }

    fn put_back(&self, conn: Connection) {
        if let Ok(mut guard) = self.conns.lock()
            && guard.len() < self.max_idle
        {
            guard.push(conn);
        }
    }
}

fn open_readonly(path: &PathBuf) -> Result<Connection> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.execute_batch(
        "PRAGMA query_only = ON;
         PRAGMA busy_timeout = 5000;",
    )?;
    Ok(conn)
}

/// RAII handle returning a borrowed read-only connection to its [`ReadPool`] on drop.
pub struct PooledConn<'a> {
    pool: &'a ReadPool,
    conn: Option<Connection>,
}

impl Deref for PooledConn<'_> {
    type Target = Connection;

    fn deref(&self) -> &Self::Target {
        self.conn.as_ref().expect("connection present until Drop")
    }
}

impl DerefMut for PooledConn<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.conn.as_mut().expect("connection present until Drop")
    }
}

impl Drop for PooledConn<'_> {
    fn drop(&mut self) {
        if let Some(conn) = self.conn.take() {
            self.pool.put_back(conn);
        }
    }
}
