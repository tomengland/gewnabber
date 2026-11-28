use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub type Line = (String, Option<String>, String);
pub const BUFFER_LIMIT: usize = 200;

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
}

pub struct Storage {
    state: Connection,
    logs: Option<Connection>,
    pub log_error: Option<String>,
    pub folder: PathBuf,
}

impl Storage {
    pub fn open(root: &Path) -> Result<Self> {
        Self::create_dir(root)?;
        let state = Connection::open(root.join("rooms.sqlite3"))?;
        state.execute_batch(
            "CREATE TABLE IF NOT EXISTS rooms(account TEXT, room TEXT, PRIMARY KEY(account,room));
            CREATE TABLE IF NOT EXISTS settings(key TEXT PRIMARY KEY, value TEXT NOT NULL);",
        )?;
        use rusqlite::OptionalExtension;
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
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;
            CREATE TABLE IF NOT EXISTS messages(
            id INTEGER PRIMARY KEY, account TEXT NOT NULL, room TEXT NOT NULL,
            received INTEGER NOT NULL, clock TEXT NOT NULL, sender TEXT, body TEXT NOT NULL);
            CREATE INDEX IF NOT EXISTS channel_tail ON messages(account, room, id);",
        )?;
        Ok(db)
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
        self.logs.as_ref().ok_or("Log folder unavailable. Check Settings.")?.execute("INSERT INTO messages(account,room,received,clock,sender,body) VALUES(?1,?2,?3,?4,?5,?6)",
            params![account, room, chrono::Utc::now().timestamp_millis(), line.0, line.1, line.2])?;
        Ok(())
    }

    pub fn tail(&self, account: &str, room: &str) -> Result<(VecDeque<Line>, Option<i64>)> {
        let mut q = self
            .logs
            .as_ref()
            .ok_or("Log folder unavailable. Check Settings.")?
            .prepare(
                "SELECT received,clock,sender,body FROM messages
            WHERE account=?1 AND room=?2 ORDER BY id DESC LIMIT ?3",
            )?;
        let mut rows = q.query(params![account, room, BUFFER_LIMIT as i64])?;
        let mut lines = VecDeque::new();
        let mut newest = None;
        while let Some(row) = rows.next()? {
            newest.get_or_insert(row.get(0)?);
            lines.push_front((row.get(1)?, row.get(2)?, row.get(3)?));
        }
        Ok((lines, newest))
    }
}
