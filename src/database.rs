use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::OnceLock,
};

use rusqlite::{Connection, MAIN_DB, OpenFlags, backup::NO_PROGRESS};

fn data_dir() -> &'static Path {
    static DATA_DIR: OnceLock<PathBuf> = OnceLock::new();
    DATA_DIR.get_or_init(|| {
        dirs::data_dir()
            .expect("Failed to locate application data directory")
            .join("com.systemsoftware.oxidized")
    })
}

pub(crate) fn open(name: &str) -> rusqlite::Result<Connection> {
    Connection::open(data_dir().join(name))
}

pub(crate) fn initialize() -> Result<(), Box<dyn std::error::Error>> {
    let data_dir = data_dir();
    fs::create_dir_all(data_dir)?;
    for name in ["history.db", "bookmarks.db"] {
        migrate(Path::new(name), &data_dir.join(name))?;
    }
    open("bookmarks.db")?.execute(
        "CREATE TABLE IF NOT EXISTS bookmarks (id INTEGER PRIMARY KEY AUTOINCREMENT, title TEXT NOT NULL, url TEXT NOT NULL, ts DATETIME DEFAULT CURRENT_TIMESTAMP)",
        [],
    )?;
    Ok(())
}

fn migrate(legacy: &Path, destination: &Path) -> Result<(), Box<dyn std::error::Error>> {
    if destination.try_exists()? || !legacy.try_exists()? {
        return Ok(());
    }

    // SQLite includes committed WAL data in the backup. Publish only a completed copy.
    let backup = tempfile::NamedTempFile::new_in(destination.parent().unwrap())?;
    let source = Connection::open_with_flags(legacy, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    source.backup(MAIN_DB, backup.path(), NO_PROGRESS)?;
    match backup.persist_noclobber(destination) {
        Ok(_) => Ok(()),
        Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_copies_committed_wal_data_and_preserves_an_existing_destination() {
        let dir = tempfile::tempdir().unwrap();
        let legacy = dir.path().join("legacy.db");
        let destination = dir.path().join("destination.db");
        let source = Connection::open(&legacy).unwrap();
        source
            .execute_batch(
                "PRAGMA journal_mode = WAL;
             CREATE TABLE entries (title TEXT);
             INSERT INTO entries VALUES ('Legacy');",
            )
            .unwrap();

        migrate(&legacy, &destination).unwrap();
        let migrated = Connection::open(&destination).unwrap();
        let title: String = migrated
            .query_row("SELECT title FROM entries", [], |row| row.get(0))
            .unwrap();
        assert_eq!(title, "Legacy");

        migrated
            .execute("UPDATE entries SET title = 'Current'", [])
            .unwrap();
        migrate(&legacy, &destination).unwrap();
        let title: String = migrated
            .query_row("SELECT title FROM entries", [], |row| row.get(0))
            .unwrap();
        assert_eq!(title, "Current");
    }
}
