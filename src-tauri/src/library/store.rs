use super::{error, AppResult, Root};
use rusqlite::{params, Connection, OptionalExtension};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    time::Duration,
};

pub(super) struct LibraryStore {
    path: PathBuf,
}

pub(super) struct SavedLibrary {
    pub root: Option<Root>,
    pub cached_at: Option<i64>,
    pub paths: Vec<PathBuf>,
}

impl LibraryStore {
    pub(super) fn open(path: PathBuf) -> AppResult<(Self, SavedLibrary)> {
        let conn = open_db(&path)?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS settings (
                id INTEGER PRIMARY KEY CHECK(id = 1), root BLOB NOT NULL,
                volume TEXT, updated INTEGER
            );
            CREATE TABLE IF NOT EXISTS entries (path BLOB PRIMARY KEY NOT NULL) WITHOUT ROWID;",
        )
        .map_err(error)?;
        let saved = conn
            .query_row(
                "SELECT root, volume, updated FROM settings WHERE id = 1",
                [],
                |row| Ok((row.get::<_, Vec<u8>>(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(error)?;
        let (root, cached_at) = match saved {
            Some((path, volume, updated)) => (
                Some(Root {
                    path: decode_path(path)?,
                    volume,
                }),
                updated,
            ),
            None => (None, None),
        };
        let paths = read_paths(&conn)?;
        Ok((
            Self { path },
            SavedLibrary {
                root,
                cached_at,
                paths,
            },
        ))
    }

    pub(super) fn set_root(&self, root: &Root) -> AppResult<()> {
        let mut conn = open_db(&self.path)?;
        let tx = conn.transaction().map_err(error)?;
        tx.execute("DELETE FROM entries", []).map_err(error)?;
        tx.execute(
            "INSERT OR REPLACE INTO settings (id, root, volume, updated) VALUES (1, ?1, ?2, NULL)",
            params![encode_path(&root.path), root.volume],
        )
        .map_err(error)?;
        tx.commit().map_err(error)
    }

    pub(super) fn save_snapshot(
        &self,
        root: &Root,
        paths: &[PathBuf],
        updated: i64,
    ) -> AppResult<()> {
        let mut conn = open_db(&self.path)?;
        let tx = conn.transaction().map_err(error)?;
        tx.execute("DELETE FROM entries", []).map_err(error)?;
        {
            let mut insert = tx
                .prepare("INSERT INTO entries (path) VALUES (?1)")
                .map_err(error)?;
            for path in paths {
                insert.execute([encode_path(path)]).map_err(error)?;
            }
        }
        tx.execute(
            "UPDATE settings SET volume = ?1, updated = ?2 WHERE id = 1",
            params![root.volume, updated],
        )
        .map_err(error)?;
        tx.commit().map_err(error)
    }
}

fn open_db(path: &Path) -> AppResult<Connection> {
    let conn = Connection::open(path).map_err(error)?;
    conn.busy_timeout(Duration::from_secs(3)).map_err(error)?;
    Ok(conn)
}

fn read_paths(conn: &Connection) -> AppResult<Vec<PathBuf>> {
    let mut statement = conn
        .prepare("SELECT path FROM entries ORDER BY path")
        .map_err(error)?;
    let rows = statement
        .query_map([], |row| row.get::<_, Vec<u8>>(0))
        .map_err(error)?;
    rows.map(|row| decode_path(row.map_err(error)?)).collect()
}

#[cfg(unix)]
fn encode_path(path: &Path) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    path.as_os_str().as_bytes().to_vec()
}

#[cfg(windows)]
fn encode_path(path: &Path) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str()
        .encode_wide()
        .flat_map(u16::to_le_bytes)
        .collect()
}

#[cfg(unix)]
fn decode_path(bytes: Vec<u8>) -> AppResult<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    Ok(OsString::from_vec(bytes).into())
}

#[cfg(windows)]
fn decode_path(bytes: Vec<u8>) -> AppResult<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    if !bytes.len().is_multiple_of(2) {
        return Err("保存済みのパスが壊れています。".into());
    }
    let wide = bytes
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect::<Vec<_>>();
    Ok(OsString::from_wide(&wide).into())
}
