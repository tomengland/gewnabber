use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub type Line = (String, Option<String>, String);
pub const BUFFER_LIMIT: usize = 200;
pub const BUFFER_BYTES: usize = 64 * 1024;

/// Identity of a room line for replay detection: when it was said, whether that
/// time is the server's delay stamp (exact) or our local receive clock, and a
/// hash of sender and body.
pub type Seen = (i64, bool, u64);

pub fn fingerprint(sender: &str, body: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (sender, body).hash(&mut hasher);
    hasher.finish()
}

pub fn line_bytes(line: &Line) -> usize {
    line.0.capacity()
        + line.1.as_ref().map_or(0, String::capacity)
        + line.2.capacity()
        + size_of::<Line>()
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Retention {
    Off,
    Last2000,
    Last5000,
    Everything,
}

impl Retention {
    fn count(self) -> Option<i64> {
        match self {
            Self::Last2000 => Some(2000),
            Self::Last5000 => Some(5000),
            _ => None,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Last2000 => "2,000 lines",
            Self::Last5000 => "5,000 lines",
            Self::Everything => "Everything",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogPolicy {
    pub retention: Retention,
    pub private: bool,
}
impl LogPolicy {
    pub fn logs(self, room: bool) -> bool {
        self.retention != Retention::Off && (room || self.private)
    }
}

#[derive(Serialize, Deserialize)]
pub struct Login {
    pub account: String,
    pub password: String,
    pub host: String,
    pub nick: String,
}

impl Login {
    fn entry() -> keyring::Result<keyring::Entry> {
        keyring::Entry::new("Gewnabber", "automatic-sign-in")
    }

    pub fn load() -> Result<Option<Self>> {
        Self::read_entry(&Self::entry()?)
    }
    fn read_entry(entry: &keyring::Entry) -> Result<Option<Self>> {
        match entry.get_password() {
            Ok(record) => Ok(Some(serde_json::from_str(&record)?)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(err.into()),
        }
    }

    pub fn save(&self) -> Result<()> {
        self.write_entry(&Self::entry()?)
    }
    fn write_entry(&self, entry: &keyring::Entry) -> Result<()> {
        entry.set_password(&serde_json::to_string(self)?)?;
        Ok(())
    }

    pub fn forget() -> Result<()> {
        match Self::entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(err.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires an unlocked native desktop credential store"]
    fn credential_store_round_trip() {
        let root = tempfile::tempdir().unwrap();
        let id = root.path().file_name().unwrap().to_str().unwrap();
        let entry = keyring::Entry::new("Gewnabber integration test", id).unwrap();
        let login = Login {
            account: "fixture@example.org".into(),
            password: "synthetic test value".into(),
            nick: "Fixture".into(),
            host: "example.org".into(),
        };
        login.write_entry(&entry).unwrap();
        let read = Login::read_entry(&entry);
        entry.delete_credential().unwrap();
        let restored = read.unwrap().unwrap();
        assert_eq!(restored.account, login.account);
        assert_eq!(restored.host, login.host);
        assert_eq!(restored.nick, login.nick);
        assert!(restored.password == login.password);
        assert!(Login::read_entry(&entry).unwrap().is_none());
    }

    #[test]
    fn changing_log_folders_preserves_the_old_archive() {
        let root = tempfile::tempdir().unwrap();
        let mut store = Storage::open(root.path()).unwrap();
        let default = store.folder.clone();
        let next = root.path().join("archive");
        store
            .append("pilot", "room", &("10:00".into(), None, "first".into()))
            .unwrap();
        store.change_folder(&next).unwrap();
        drop(store);
        let mut store = Storage::open(root.path()).unwrap();
        assert_eq!(store.folder, next);
        assert!(store.tail("pilot", "room").unwrap().0.is_empty());
        store.change_folder(&default).unwrap();
        assert_eq!(store.tail("pilot", "room").unwrap().0[0].2, "first");
    }

    #[test]
    fn upgrade_keeps_unlimited_room_logs_until_a_limit_is_chosen() {
        let root = tempfile::tempdir().unwrap();
        Connection::open(root.path().join("rooms.sqlite3")).unwrap();
        let store = Storage::open(root.path()).unwrap();
        assert!(matches!(store.policy.retention, Retention::Everything));
        assert!(!store.policy.logs(false));
    }

    #[test]
    fn retention_prunes_each_buffer_and_off_preserves_existing_rows() {
        let root = tempfile::tempdir().unwrap();
        let mut store = Storage::open(root.path()).unwrap();
        let line = ("12:00".into(), Some("Pilot".into()), "last".into());
        let count = |s: &Storage, key: &str| {
            s.logs
                .as_ref()
                .unwrap()
                .query_row(
                    "SELECT count(*) FROM messages WHERE account='a' AND room=?1",
                    [key],
                    |r| r.get::<_, i64>(0),
                )
                .unwrap()
        };
        for key in ["fleet", "/dm/fleet"] {
            store.logs.as_ref().unwrap().execute(
                "WITH RECURSIVE seq(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM seq WHERE i<5100)
                 INSERT INTO messages(account,room,received,clock,sender,body) SELECT 'a',?1,i,'12:00','Pilot','earlier' FROM seq",
                [key]).unwrap();
        }
        for (mode, limit) in [(Retention::Last5000, 5000), (Retention::Last2000, 2000)] {
            store
                .set_policy(LogPolicy {
                    retention: mode,
                    private: true,
                })
                .unwrap();
            store.append("a", "fleet", &line).unwrap();
            assert_eq!(count(&store, "fleet"), limit);
            assert_eq!(count(&store, "/dm/fleet"), limit);
        }
        store
            .set_policy(LogPolicy {
                retention: Retention::Everything,
                private: true,
            })
            .unwrap();
        store.append("a", "fleet", &line).unwrap();
        store
            .set_policy(LogPolicy {
                retention: Retention::Off,
                private: false,
            })
            .unwrap();
        store.append("a", "fleet", &line).unwrap();
        assert_eq!(count(&store, "fleet"), 2001);
        assert!(store.tail("a", "fleet").unwrap().0.is_empty());
        drop(store);
        assert!(matches!(
            Storage::open(root.path()).unwrap().policy.retention,
            Retention::Off
        ));
    }
}

pub struct Storage {
    state: Connection,
    logs: Option<Connection>,
    pub log_error: Option<String>,
    pub folder: PathBuf,
    pub policy: LogPolicy,
}

impl Storage {
    pub fn open(root: &Path) -> Result<Self> {
        Self::create_dir(root)?;
        let state_file = root.join("rooms.sqlite3");
        let upgrading = state_file.exists();
        let state = Connection::open(state_file)?;
        state.execute_batch(
            "CREATE TABLE IF NOT EXISTS rooms(account TEXT, room TEXT, PRIMARY KEY(account,room));
            CREATE TABLE IF NOT EXISTS settings(key TEXT PRIMARY KEY, value TEXT NOT NULL);",
        )?;
        use rusqlite::OptionalExtension;
        let policy: Option<String> = state
            .query_row("SELECT value FROM settings WHERE key='policy'", [], |r| {
                r.get(0)
            })
            .optional()?;
        let policy = match policy {
            Some(json) => serde_json::from_str(&json)?,
            None => {
                let policy = LogPolicy {
                    retention: if upgrading {
                        Retention::Everything
                    } else {
                        Retention::Last2000
                    },
                    private: false,
                };
                state.execute(
                    "INSERT INTO settings VALUES('policy',?1)",
                    [serde_json::to_string(&policy)?],
                )?;
                policy
            }
        };
        let folder: Option<String> = state
            .query_row("SELECT value FROM settings WHERE key='logs'", [], |r| {
                r.get(0)
            })
            .optional()?;
        let folder = folder
            .map(PathBuf::from)
            .unwrap_or_else(|| root.join("logs"));
        let (logs, log_error) = match Self::open_logs(&folder) {
            Ok(db) => (Some(db), None),
            Err(e) => (
                None,
                Some(format!(
                    "Channel logs unavailable: {e}. Choose a folder in Settings."
                )),
            ),
        };
        Ok(Self {
            state,
            logs,
            log_error,
            folder,
            policy,
        })
    }

    fn create_dir(path: &Path) -> std::io::Result<()> {
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.recursive(true).create(path)
    }

    fn open_logs(folder: &Path) -> Result<Connection> {
        if !folder.is_absolute() {
            return Err("Choose an absolute folder path.".into());
        }
        Self::create_dir(folder)?;
        let db = Connection::open(folder.join("channels.sqlite3"))?;
        db.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA cache_size=-1024; PRAGMA temp_store=FILE;
            CREATE TABLE IF NOT EXISTS messages(
            id INTEGER PRIMARY KEY, account TEXT NOT NULL, room TEXT NOT NULL,
            received INTEGER NOT NULL, clock TEXT NOT NULL, sender TEXT, body TEXT NOT NULL, stamp INTEGER);
            CREATE INDEX IF NOT EXISTS channel_tail ON messages(account, room, id);",
        )?;
        let stamped: i64 = db.query_row(
            "SELECT count(*) FROM pragma_table_info('messages') WHERE name='stamp'",
            [],
            |r| r.get(0),
        )?;
        if stamped == 0 {
            db.execute_batch("ALTER TABLE messages ADD COLUMN stamp INTEGER")?;
        }
        Ok(db)
    }

    fn trim_archive(db: &Connection, limit: i64) -> Result<()> {
        db.execute("DELETE FROM messages WHERE id IN (
            SELECT id FROM (SELECT id, row_number() OVER (PARTITION BY account,room ORDER BY id DESC) AS n FROM messages)
            WHERE n > ?1)", [limit])?;
        Ok(())
    }

    pub fn set_policy(&mut self, policy: LogPolicy) -> Result<()> {
        if policy.retention != self.policy.retention
            && let Some(limit) = policy.retention.count()
        {
            Self::trim_archive(self.logs.as_ref().ok_or("Log folder unavailable.")?, limit)?;
        }
        self.state.execute(
            "INSERT OR REPLACE INTO settings VALUES('policy',?1)",
            [serde_json::to_string(&policy)?],
        )?;
        self.policy = policy;
        Ok(())
    }

    pub fn change_folder(&mut self, folder: &Path) -> Result<()> {
        let logs = Self::open_logs(folder)?;
        self.state.execute(
            "INSERT OR REPLACE INTO settings VALUES('logs', ?1)",
            [folder.to_str().ok_or("Invalid path")?],
        )?;
        self.logs = Some(logs);
        self.log_error = None;
        self.folder = folder.into();
        Ok(())
    }

    pub fn set_joined(&self, account: &str, room: &str, joined: bool) -> Result<()> {
        let sql = if joined {
            "INSERT OR IGNORE INTO rooms VALUES(?1,?2)"
        } else {
            "DELETE FROM rooms WHERE account=?1 AND room=?2"
        };
        self.state.execute(sql, params![account, room])?;
        Ok(())
    }

    pub fn rooms(&self, account: &str) -> Result<Vec<String>> {
        let mut q = self
            .state
            .prepare("SELECT room FROM rooms WHERE account=?1 ORDER BY rowid LIMIT ?2")?;
        Ok(
            q.query_map(params![account, super::LIMIT as i64], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?,
        )
    }

    pub fn append(&self, account: &str, room: &str, line: &Line) -> Result<()> {
        self.append_stamped(account, room, line, None)
    }

    /// `stamp` is the server's delay stamp for replayed room history, kept so a
    /// later replay of the same line can be recognised after a restart.
    pub fn append_stamped(
        &self,
        account: &str,
        room: &str,
        line: &Line,
        stamp: Option<i64>,
    ) -> Result<()> {
        if self.policy.retention == Retention::Off {
            return Ok(());
        }
        let tx = self
            .logs
            .as_ref()
            .ok_or("Log folder unavailable. Check Settings.")?
            .unchecked_transaction()?;
        tx.execute("INSERT INTO messages(account,room,received,clock,sender,body,stamp) VALUES(?1,?2,?3,?4,?5,?6,?7)",
            params![account, room, chrono::Utc::now().timestamp_millis(), line.0, line.1, line.2, stamp])?;
        if let Some(limit) = self.policy.retention.count() {
            tx.execute("DELETE FROM messages WHERE account=?1 AND room=?2 AND id <= (
                SELECT id FROM messages WHERE account=?1 AND room=?2 ORDER BY id DESC LIMIT 1 OFFSET ?3)",
                params![account,room,limit])?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn tail(
        &self,
        account: &str,
        room: &str,
    ) -> Result<(VecDeque<Line>, Option<i64>, VecDeque<Seen>)> {
        if self.policy.retention == Retention::Off {
            return Ok(Default::default());
        }
        let mut q = self
            .logs
            .as_ref()
            .ok_or("Log folder unavailable. Check Settings.")?
            .prepare(
                "SELECT received,clock,sender,body,stamp FROM messages
            WHERE account=?1 AND room=?2 ORDER BY id DESC LIMIT ?3",
            )?;
        let mut rows = q.query(params![account, room, BUFFER_LIMIT as i64])?;
        let mut lines = VecDeque::new();
        let mut newest = None;
        let mut seen = VecDeque::new();
        let mut used = 0;
        while let Some(row) = rows.next()? {
            let line: Line = (row.get(1)?, row.get(2)?, row.get(3)?);
            used += line_bytes(&line);
            if used > BUFFER_BYTES {
                break;
            }
            let received: i64 = row.get(0)?;
            let stamp: Option<i64> = row.get(4)?;
            newest.get_or_insert(received);
            seen.push_front((
                stamp.unwrap_or(received),
                stamp.is_some(),
                fingerprint(line.1.as_deref().unwrap_or(""), &line.2),
            ));
            lines.push_front(line);
        }
        Ok((lines, newest, seen))
    }
}
