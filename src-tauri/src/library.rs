use crate::platform;
mod edit;
mod scan;
mod store;

use self::{
    scan::{collect_entries, modified_at},
    store::{LibraryStore, SavedLibrary},
};
use serde::Serialize;
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::ipc::Channel;

pub(crate) use scan::verify_regular_file;

pub type AppResult<T> = Result<T, String>;
const BATCH_SIZE: usize = 1024;

#[derive(Clone)]
pub struct Root {
    pub path: PathBuf,
    pub volume: Option<String>,
}

impl Root {
    pub fn verified(&self) -> io::Result<Self> {
        Ok(Self {
            path: self.path.clone(),
            volume: Some(self.verify()?),
        })
    }

    pub fn verify(&self) -> io::Result<String> {
        let volume = platform::volume_identity(&self.path)?;
        if self
            .volume
            .as_ref()
            .is_some_and(|expected| *expected != volume)
        {
            return Err(io::Error::other(
                "接続先が変更されました。フォルダを選び直してください。",
            ));
        }
        if !fs::metadata(&self.path)?.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::NotADirectory,
                "フォルダを開けません",
            ));
        }
        Ok(volume)
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryInfo {
    root: Option<String>,
    pub epoch: u32,
    cached_at: Option<i64>,
    unreadable: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    id: u32,
    name: String,
    path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    navigation_path: Option<String>,
    kind: EntryKind,
    modified_at: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum EntryKind {
    File,
    Directory,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct IndexedEntry {
    path: PathBuf,
    kind: EntryKind,
    modified_at: Option<i64>,
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum SnapshotEvent {
    Verified,
    Start { revision: u32 },
    Batch { revision: u32, entries: Vec<Entry> },
    End { revision: u32 },
}

#[derive(Clone)]
struct Snapshot {
    revision: u32,
    entries: Vec<IndexedEntry>,
}

impl Snapshot {
    fn emit(&self, channel: &Channel<SnapshotEvent>) -> AppResult<()> {
        send(
            channel,
            SnapshotEvent::Start {
                revision: self.revision,
            },
        )?;
        for (index, entries) in self.entries.chunks(BATCH_SIZE).enumerate() {
            send_batch(channel, self.revision, index * BATCH_SIZE, entries)?;
        }
        send(
            channel,
            SnapshotEvent::End {
                revision: self.revision,
            },
        )
    }
}

struct Active {
    root: Option<Root>,
    epoch: u32,
    next_revision: u32,
    cached_at: Option<i64>,
    unreadable: usize,
    snapshot: Snapshot,
    staging: Option<Snapshot>,
    online: bool,
    scan: Option<u32>,
}

impl Active {
    fn info(&self) -> LibraryInfo {
        LibraryInfo {
            root: self
                .root
                .as_ref()
                .map(|root| root.path.to_string_lossy().into_owned()),
            epoch: self.epoch,
            cached_at: self.cached_at,
            unreadable: self.unreadable,
        }
    }

    fn next_revision(&mut self) -> u32 {
        self.next_revision += 1;
        self.next_revision
    }
}

pub struct Library {
    store: LibraryStore,
    active: Mutex<Active>,
}

impl Library {
    pub fn new(db: PathBuf) -> AppResult<Self> {
        let (
            store,
            SavedLibrary {
                root,
                cached_at,
                entries,
            },
        ) = LibraryStore::open(db)?;
        Ok(Self {
            store,
            active: Mutex::new(Active {
                root,
                epoch: 1,
                next_revision: 1,
                cached_at,
                unreadable: 0,
                snapshot: Snapshot {
                    revision: 1,
                    entries,
                },
                staging: None,
                online: false,
                scan: None,
            }),
        })
    }

    pub fn load(
        &self,
        legacy: Option<String>,
        channel: &Channel<SnapshotEvent>,
    ) -> AppResult<LibraryInfo> {
        if let Some(path) = legacy
            .filter(|path| !path.is_empty())
            .and_then(|path| std::path::absolute(path).ok())
        {
            let needs_migration = self.active.lock().unwrap().root.is_none();
            if needs_migration {
                // An old saved path may be on a drive that is currently disconnected.
                self.select_root(Root { path, volume: None }, true)?;
            }
        }
        let (info, snapshot) = {
            let active = self.active.lock().unwrap();
            (active.info(), active.snapshot.clone())
        };
        snapshot.emit(channel)?;
        Ok(info)
    }

    pub fn select_root(&self, root: Root, migration: bool) -> AppResult<LibraryInfo> {
        let mut active = self.active.lock().unwrap();
        if migration && active.root.is_some() {
            return Ok(active.info());
        }
        self.store.set_root(&root)?;
        active.root = Some(root);
        active.epoch += 1;
        active.cached_at = None;
        active.unreadable = 0;
        active.online = false;
        active.scan = None;
        active.staging = None;
        active.snapshot = Snapshot {
            revision: active.next_revision(),
            entries: Vec::new(),
        };
        Ok(active.info())
    }

    pub fn refresh(&self, epoch: u32, channel: &Channel<SnapshotEvent>) -> AppResult<LibraryInfo> {
        let (root, revision, cold) = {
            let mut active = self.active.lock().unwrap();
            if active.epoch != epoch || active.scan.is_some() {
                return Err("フォルダの更新が切り替わりました。".into());
            }
            let root = active.root.clone().ok_or("フォルダを選択してください。")?;
            let revision = active.next_revision();
            let cold = active.cached_at.is_none();
            active.scan = Some(revision);
            if cold {
                active.staging = Some(Snapshot {
                    revision,
                    entries: Vec::new(),
                });
            }
            (root, revision, cold)
        };
        let result = self.scan(&root, revision, cold, channel);
        let mut active = self.active.lock().unwrap();
        if active.scan == Some(revision) {
            active.scan = None;
            if result.is_err() {
                active.online = false;
            }
        }
        result
    }

    fn scan(
        &self,
        root: &Root,
        revision: u32,
        cold: bool,
        channel: &Channel<SnapshotEvent>,
    ) -> AppResult<LibraryInfo> {
        let root = root.verified().map_err(error)?;
        {
            let mut active = self.active.lock().unwrap();
            if active.scan != Some(revision) {
                return Err("フォルダが切り替わりました。".into());
            }
            active.online = true;
            active.root = Some(root.clone());
        }
        send(channel, SnapshotEvent::Verified)?;
        if cold {
            send(channel, SnapshotEvent::Start { revision })?;
        }
        let mut entries = Vec::new();
        let scan = collect_entries(&root.path, |next| {
            let mut active = self.active.lock().unwrap();
            if active.scan != Some(revision) {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "フォルダが切り替わりました。",
                ));
            }
            if let Some(staging) = &mut active.staging {
                let offset = staging.entries.len();
                staging.entries.extend_from_slice(next);
                send_batch(channel, revision, offset, next).map_err(io::Error::other)?;
            }
            entries.extend_from_slice(next);
            Ok(())
        });
        let blocked = match scan {
            Ok(blocked) => blocked,
            Err(failure) => {
                if cold {
                    let _ = send(channel, SnapshotEvent::End { revision });
                }
                return Err(error(failure));
            }
        };
        root.verify().map_err(error)?;
        let mut active = self.active.lock().unwrap();
        if active.scan != Some(revision) {
            return Err("フォルダが切り替わりました。".into());
        }
        if !blocked.is_empty() {
            entries.extend(
                active
                    .snapshot
                    .entries
                    .iter()
                    .filter(|entry| {
                        blocked.iter().any(|directory| {
                            entry.path != *directory && entry.path.starts_with(directory)
                        })
                    })
                    .cloned(),
            );
        }
        let updated = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as i64;
        self.store.save_snapshot(&root, &entries, updated)?;
        let snapshot = Snapshot { revision, entries };
        active.root = Some(root);
        active.cached_at = Some(updated);
        active.unreadable = blocked.len();
        active.online = true;
        active.staging = None;
        active.snapshot = snapshot;
        if cold {
            send(channel, SnapshotEvent::End { revision })?;
        } else {
            active.snapshot.emit(channel)?;
        }
        Ok(active.info())
    }

    pub fn check_root(&self, epoch: u32) -> AppResult<()> {
        let (root, last_revision) = {
            let active = self.active.lock().unwrap();
            if active.epoch != epoch {
                return Err("フォルダが切り替わりました。".into());
            }
            (
                active.root.clone().ok_or("フォルダを選択してください。")?,
                active.next_revision,
            )
        };
        let result = root.verify().map_err(error);
        let mut active = self.active.lock().unwrap();
        if active.epoch == epoch && active.next_revision == last_revision && result.is_err() {
            active.online = false;
        }
        result.map(|_| ())
    }

    pub fn root_for_epoch(&self, epoch: u32) -> AppResult<Root> {
        let active = self.active.lock().unwrap();
        if active.epoch != epoch {
            return Err("フォルダが切り替わりました。".into());
        }
        active
            .root
            .clone()
            .ok_or("フォルダを選択してください。".into())
    }

    pub fn is_current_root(&self, epoch: u32) -> bool {
        self.active.lock().unwrap().epoch == epoch
    }

    pub fn drop_epoch(&self) -> Option<u32> {
        let active = self.active.try_lock().ok()?;
        active.online.then_some(active.epoch)
    }

    pub fn file_path(
        &self,
        revision: u32,
        id: u32,
        require_online: bool,
    ) -> AppResult<(Root, PathBuf)> {
        let active = self.active.lock().unwrap();
        let root = active.root.clone().ok_or("フォルダを選択してください。")?;
        if require_online && !active.online {
            return Err("フォルダに接続できません。".into());
        }
        let snapshot = if active.snapshot.revision == revision {
            Some(&active.snapshot)
        } else {
            active
                .staging
                .as_ref()
                .filter(|snapshot| snapshot.revision == revision)
        };
        let entry = snapshot
            .and_then(|snapshot| snapshot.entries.get(id as usize))
            .filter(|entry| entry.kind == EntryKind::File)
            .ok_or("一覧が更新されました。")?;
        Ok((root.clone(), root.path.join(&entry.path)))
    }
}

fn send_batch(
    channel: &Channel<SnapshotEvent>,
    revision: u32,
    offset: usize,
    indexed: &[IndexedEntry],
) -> AppResult<()> {
    if indexed.is_empty() {
        return Ok(());
    }
    let entries = indexed
        .iter()
        .enumerate()
        .map(|(index, entry)| Entry {
            id: (offset + index) as u32,
            name: entry
                .path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            path: entry
                .path
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "/"),
            navigation_path: navigation_path(&entry.path),
            kind: entry.kind,
            modified_at: entry.modified_at,
        })
        .collect();
    send(channel, SnapshotEvent::Batch { revision, entries })
}

fn navigation_path(path: &Path) -> Option<String> {
    path.to_str().is_none().then(|| {
        path.iter()
            .map(|part| match part.to_str() {
                Some(part) => part.to_owned(),
                None => format!("\0{:?}", part.as_encoded_bytes()),
            })
            .collect::<Vec<_>>()
            .join("/")
    })
}

fn send(channel: &Channel<SnapshotEvent>, event: SnapshotEvent) -> AppResult<()> {
    channel.send(event).map_err(error)
}

pub fn error(message: impl std::fmt::Display) -> String {
    message.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use tauri::ipc::InvokeResponseBody;

    #[test]
    fn migrates_and_restores_the_last_successful_snapshot_when_disconnected() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("share");
        let moved = directory.path().join("disconnected");
        let db = directory.path().join("index.sqlite3");
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::create_dir(root.join("empty")).unwrap();
        fs::write(root.join("sub/日本語.txt"), b"example").unwrap();
        let messages = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&messages);
        let channel = Channel::new(move |message| {
            if let InvokeResponseBody::Json(json) = message {
                recorded.lock().unwrap().push(json);
            }
            Ok(())
        });
        let original = Library::new(db.clone()).unwrap();
        let legacy = root.to_string_lossy().into_owned();
        let info = original.load(Some(legacy), &channel).unwrap();
        let info = original.refresh(info.epoch, &channel).unwrap();
        let cached_at = info.cached_at.unwrap();

        fs::rename(&root, &moved).unwrap();
        drop(original);
        let reopened = Library::new(db).unwrap();
        messages.lock().unwrap().clear();
        let info = reopened.load(None, &channel).unwrap();
        assert_eq!(info.root.as_deref(), root.to_str());
        assert_eq!(info.cached_at, Some(cached_at));
        assert!(reopened.refresh(info.epoch, &channel).is_err());
        assert_eq!(reopened.drop_epoch(), None);
        assert_eq!(reopened.active.lock().unwrap().cached_at, Some(cached_at));
        let messages = messages.lock().unwrap();
        assert!(messages
            .iter()
            .any(|event| event.contains("sub/日本語.txt")));
        assert!(messages
            .iter()
            .any(|event| event.contains(r#""path":"empty","kind":"directory""#)));
    }
}
