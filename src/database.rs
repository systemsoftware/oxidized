use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::OnceLock,
};

use rusqlite::{Connection, OpenFlags};

const SAVED_SESSION: &str = "saved.db";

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

pub(crate) fn saved_tabs() -> Result<Option<Vec<String>>, Box<dyn std::error::Error>> {
    let path = data_dir().join(SAVED_SESSION);
    if !path.try_exists()? {
        return Ok(None);
    }

    let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut statement = connection.prepare("SELECT url FROM tabs ORDER BY id")?;
    let rows = statement.query_map([], |row| row.get(0))?;
    Ok(Some(rows.collect::<rusqlite::Result<_>>()?))
}

pub(crate) fn delete_saved_tabs() -> io::Result<()> {
    fs::remove_file(data_dir().join(SAVED_SESSION))
}

pub(crate) fn save_tabs(urls: &[String]) -> rusqlite::Result<()> {
    let mut connection = open(SAVED_SESSION)?;
    let transaction = connection.transaction()?;
    transaction.execute(
        "CREATE TABLE IF NOT EXISTS tabs (id INTEGER PRIMARY KEY AUTOINCREMENT, url TEXT NOT NULL)",
        [],
    )?;
    {
        let mut insert = transaction.prepare("INSERT INTO tabs (url) VALUES (?1)")?;
        for url in urls {
            insert.execute([url])?;
        }
    }
    transaction.commit()
}
