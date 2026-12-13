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
    open("bookmarks.db")?.execute(
        "CREATE TABLE IF NOT EXISTS bookmarks (id INTEGER PRIMARY KEY AUTOINCREMENT, title TEXT NOT NULL, url TEXT NOT NULL, ts DATETIME DEFAULT CURRENT_TIMESTAMP)",
        [],
    )?;
    Ok(())
}