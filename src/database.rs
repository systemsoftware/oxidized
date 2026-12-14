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

#[derive(Clone, Copy)]
pub(crate) enum SitePermission {
    Location,
    Microphone,
    Camera,
    Popups,
    JavaScript,
    Notifications,
}

impl SitePermission {
    pub(crate) const ALL: [Self; 6] = [
        Self::Location,
        Self::Microphone,
        Self::Camera,
        Self::Popups,
        Self::JavaScript,
        Self::Notifications,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Location => "Location",
            Self::Microphone => "Microphone",
            Self::Camera => "Camera",
            Self::Popups => "Pop-ups",
            Self::JavaScript => "JavaScript",
            Self::Notifications => "Notifications",
        }
    }

    pub(crate) fn is_supported(self) -> bool {
        #[cfg(target_os = "macos")]
        {
            return match self {
                Self::Camera | Self::Microphone => objc2::available!(macos = 12.0),
                Self::Location => objc2::available!(macos = 27.0),
                Self::JavaScript => objc2::available!(macos = 11.0),
                Self::Popups => true,
                Self::Notifications => false,
            };
        }
        #[cfg(not(target_os = "macos"))]
        false
    }

    fn key(self) -> &'static str {
        match self {
            Self::Location => "location",
            Self::Microphone => "microphone",
            Self::Camera => "camera",
            Self::Popups => "popups",
            Self::JavaScript => "javascript",
            Self::Notifications => "notifications",
        }
    }
}

fn open_permissions() -> rusqlite::Result<Connection> {
    let connection = open("permissions.db")?;
    connection.execute(
        "CREATE TABLE IF NOT EXISTS site_permissions (
            origin TEXT NOT NULL,
            permission TEXT NOT NULL,
            allowed INTEGER NOT NULL,
            PRIMARY KEY (origin, permission)
        )",
        [],
    )?;
    Ok(connection)
}

pub(crate) fn permissions_for(
    origin: &str,
) -> rusqlite::Result<Vec<(SitePermission, Option<bool>)>> {
    let connection = open_permissions()?;
    let mut statement =
        connection.prepare("SELECT permission, allowed FROM site_permissions WHERE origin = ?1")?;
    let stored = statement
        .query_map([origin], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<std::collections::HashMap<String, bool>>>()?;
    Ok(SitePermission::ALL
        .into_iter()
        .map(|permission| {
            let allowed = stored.get(permission.key()).copied().or_else(|| {
                matches!(
                    permission,
                    SitePermission::JavaScript | SitePermission::Popups
                )
                .then_some(true)
            });
            (permission, allowed)
        })
        .collect())
}

#[cfg(target_os = "macos")]
pub(crate) fn saved_permission(
    origin: &str,
    permission: SitePermission,
) -> rusqlite::Result<Option<bool>> {
    use rusqlite::OptionalExtension as _;
    open_permissions()?
        .query_row(
            "SELECT allowed FROM site_permissions WHERE origin = ?1 AND permission = ?2",
            rusqlite::params![origin, permission.key()],
            |row| row.get(0),
        )
        .optional()
}

pub(crate) fn set_permission(
    origin: &str,
    permission: SitePermission,
    allowed: bool,
) -> rusqlite::Result<()> {
    set_permissions(origin, &[permission], allowed)
}

pub(crate) fn set_permissions(
    origin: &str,
    permissions: &[SitePermission],
    allowed: bool,
) -> rusqlite::Result<()> {
    let mut connection = open_permissions()?;
    let transaction = connection.transaction()?;
    for permission in permissions {
        transaction.execute(
            "INSERT INTO site_permissions (origin, permission, allowed) VALUES (?1, ?2, ?3)
             ON CONFLICT (origin, permission) DO UPDATE SET allowed = excluded.allowed",
            rusqlite::params![origin, permission.key(), allowed],
        )?;
    }
    transaction.commit()
}

pub(crate) fn clear_permission(origin: &str, permission: SitePermission) -> rusqlite::Result<()> {
    open_permissions()?.execute(
        "DELETE FROM site_permissions WHERE origin = ?1 AND permission = ?2",
        rusqlite::params![origin, permission.key()],
    )?;
    Ok(())
}
