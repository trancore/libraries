use super::{error, AppResult, EntryKind, IndexedEntry, Root};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use std::{
    collections::HashSet,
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
    pub entries: Vec<IndexedEntry>,
}

impl LibraryStore {
    pub(super) fn open(path: PathBuf) -> AppResult<(Self, SavedLibrary)> {
        let mut conn = open_db(&path)?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS settings (
                id INTEGER PRIMARY KEY CHECK(id = 1), root BLOB NOT NULL,
                volume TEXT, updated INTEGER
            );
            CREATE TABLE IF NOT EXISTS entries (
                path BLOB PRIMARY KEY NOT NULL, is_directory INTEGER NOT NULL DEFAULT 0,
                modified_at INTEGER
            ) WITHOUT ROWID;",
        )
        .map_err(error)?;
        migrate_entries(&mut conn)?;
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
        let entries = read_entries(&conn)?;
        Ok((
            Self { path },
            SavedLibrary {
                root,
                cached_at,
                entries,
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
        entries: &[IndexedEntry],
        updated: i64,
    ) -> AppResult<()> {
        let mut conn = open_db(&self.path)?;
        let tx = conn.transaction().map_err(error)?;
        tx.execute("DELETE FROM entries", []).map_err(error)?;
        {
            let mut insert = tx
                .prepare(
                    "INSERT INTO entries (path, is_directory, modified_at) VALUES (?1, ?2, ?3)",
                )
                .map_err(error)?;
            for entry in entries {
                insert
                    .execute(params![
                        encode_path(&entry.path),
                        entry.kind == EntryKind::Directory,
                        entry.modified_at
                    ])
                    .map_err(error)?;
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

fn migrate_entries(conn: &mut Connection) -> AppResult<()> {
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(error)?;
    let (has_directory_column, has_modified_column) = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('entries') WHERE name = 'is_directory'),
                    EXISTS(SELECT 1 FROM pragma_table_info('entries') WHERE name = 'modified_at')",
            [],
            |row| Ok((row.get::<_, bool>(0)?, row.get::<_, bool>(1)?)),
        )
        .map_err(error)?;
    if !has_modified_column {
        tx.execute("ALTER TABLE entries ADD COLUMN modified_at INTEGER", [])
            .map_err(error)?;
    }
    if has_directory_column {
        return tx.commit().map_err(error);
    }

    tx.execute(
        "ALTER TABLE entries ADD COLUMN is_directory INTEGER NOT NULL DEFAULT 0",
        [],
    )
    .map_err(error)?;
    // Recover folders with cached descendants before the next successful scan.
    let mut directories = HashSet::new();
    for entry in read_entries(&tx)? {
        directories.extend(
            entry
                .path
                .ancestors()
                .skip(1)
                .take_while(|path| !path.as_os_str().is_empty())
                .map(Path::to_path_buf),
        );
    }
    {
        let mut insert = tx
            .prepare("INSERT OR IGNORE INTO entries (path, is_directory) VALUES (?1, 1)")
            .map_err(error)?;
        for path in directories {
            insert.execute([encode_path(&path)]).map_err(error)?;
        }
    }
    tx.commit().map_err(error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restores_ancestor_folders_from_a_file_only_cache() {
        let directory = tempfile::tempdir().unwrap();
        let db = directory.path().join("old.sqlite3");
        let conn = open_db(&db).unwrap();
        conn.execute_batch("CREATE TABLE entries (path BLOB PRIMARY KEY NOT NULL) WITHOUT ROWID;")
            .unwrap();
        let nested = PathBuf::from("Projects").join("2026");
        let file = nested.join("notes.txt");
        conn.execute(
            "INSERT INTO entries (path) VALUES (?1)",
            [encode_path(&file)],
        )
        .unwrap();
        drop(conn);

        let (_, saved) = LibraryStore::open(db.clone()).unwrap();
        assert_eq!(
            saved.entries,
            [
                IndexedEntry {
                    path: "Projects".into(),
                    kind: EntryKind::Directory,
                    modified_at: None,
                },
                IndexedEntry {
                    path: nested,
                    kind: EntryKind::Directory,
                    modified_at: None,
                },
                IndexedEntry {
                    path: file,
                    kind: EntryKind::File,
                    modified_at: None,
                },
            ]
        );
        assert_eq!(LibraryStore::open(db).unwrap().1.entries, saved.entries);
    }

    #[test]
    fn keeps_existing_folders_and_persists_modified_dates() {
        let directory = tempfile::tempdir().unwrap();
        let db = directory.path().join("old.sqlite3");
        let conn = open_db(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE entries (
                path BLOB PRIMARY KEY NOT NULL, is_directory INTEGER NOT NULL DEFAULT 0
            ) WITHOUT ROWID;",
        )
        .unwrap();
        let folder = PathBuf::from("Empty");
        conn.execute(
            "INSERT INTO entries (path, is_directory) VALUES (?1, 1)",
            [encode_path(&folder)],
        )
        .unwrap();
        drop(conn);

        let (store, mut saved) = LibraryStore::open(db.clone()).unwrap();
        assert_eq!(
            saved.entries,
            [IndexedEntry {
                path: folder,
                kind: EntryKind::Directory,
                modified_at: None,
            }]
        );
        let root = Root {
            path: directory.path().into(),
            volume: None,
        };
        saved.entries[0].modified_at = Some(1234);
        store.set_root(&root).unwrap();
        store.save_snapshot(&root, &saved.entries, 5678).unwrap();
        assert_eq!(LibraryStore::open(db).unwrap().1.entries, saved.entries);
    }
}

fn read_entries(conn: &Connection) -> AppResult<Vec<IndexedEntry>> {
    let mut statement = conn
        .prepare("SELECT path, is_directory, modified_at FROM entries ORDER BY path")
        .map_err(error)?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, Vec<u8>>(0)?,
                row.get::<_, bool>(1)?,
                row.get(2)?,
            ))
        })
        .map_err(error)?;
    rows.map(|row| {
        let (bytes, is_directory, modified_at) = row.map_err(error)?;
        Ok(IndexedEntry {
            path: decode_path(bytes)?,
            kind: if is_directory {
                EntryKind::Directory
            } else {
                EntryKind::File
            },
            modified_at,
        })
    })
    .collect()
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
