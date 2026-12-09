//! The bell's count (notifications.sh): notifications delivered since the
//! user last clicked the bell, from macOS's notification database. Reading it
//! needs Full Disk Access (MinBar.app's grant, which the daemon holds).
//!
//! The database is opened per call, read-only, and closed: usernoted can
//! replace the file under a long-lived handle, and at one call every 10 s
//! (30 s on mini) the open costs nothing that matters.

use std::path::PathBuf;
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};

/// Seconds between the Unix epoch and the Cocoa reference date (2001-01-01).
const COCOA_EPOCH: i64 = 978_307_200;

/// `~/Library/Group Containers/group.com.apple.usernoted/db2/db`.
pub fn db_path() -> PathBuf {
    mb_home().join("Library/Group Containers/group.com.apple.usernoted/db2/db")
}

fn mb_home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// Seconds since 2001-01-01 (Cocoa reference date), notifications.sh `now`.
pub fn cocoa_now() -> i64 {
    crate::clock::unix_now() - COCOA_EPOCH
}

fn open() -> Option<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
        | OpenFlags::SQLITE_OPEN_URI
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let c = Connection::open_with_flags(uri(&db_path().to_string_lossy()), flags).ok()?;
    let _ = c.busy_timeout(Duration::from_millis(250));
    Some(c)
}

/// `file:<path>?mode=ro`, the path escaped where a URI needs it.
fn uri(path: &str) -> String {
    let mut s = String::from("file:");
    for ch in path.chars() {
        match ch {
            '%' => s.push_str("%25"),
            '?' => s.push_str("%3f"),
            '#' => s.push_str("%23"),
            ' ' => s.push_str("%20"),
            c => s.push(c),
        }
    }
    s.push_str("?mode=ro");
    s
}

/// `select count(*) from record where delivered_date > seen`, read-only.
/// None without Full Disk Access or a database.
pub fn count_since(seen: i64) -> Option<u64> {
    let c = open()?;
    let n: i64 = c
        .query_row(
            "select count(*) from record where delivered_date > ?1",
            [seen],
            |r| r.get(0),
        )
        .ok()?;
    Some(n.max(0) as u64)
}

/// Can this process read the database (probe.sh's `select 1`)?
pub fn readable() -> bool {
    open().is_some_and(|c| c.query_row("select 1", [], |r| r.get::<_, i64>(0)).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_uri() {
        assert_eq!(uri("/a b/c?d#e%f"), "file:/a%20b/c%3fd%23e%25f?mode=ro");
    }

    #[test]
    fn epoch() {
        assert!(cocoa_now() > 800_000_000);
    }

    #[test]
    fn missing_db_is_none() {
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI;
        assert!(Connection::open_with_flags(uri("/no/such/dir/db"), flags).is_err());
    }
}
