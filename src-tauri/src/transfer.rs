use crate::{
    library::{error, AppResult, Library, Root},
    platform,
};
use same_file::Handle;
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    ffi::OsString,
    fs::{self, FileTimes, Metadata, OpenOptions},
    io,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU32, Ordering},
        Mutex,
    },
    time::SystemTime,
};

pub const STAGING_PREFIX: &str = ".libraries-transfer-";

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Choice {
    Rename,
    Replace,
    Skip,
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Outcome {
    Conflict { name: String, replace: bool },
    Moved { name: String },
    Skipped { name: String },
    Copied { name: String, reason: String },
    Failed { name: String, reason: String },
    End,
}

#[derive(Serialize)]
pub struct DropStep {
    outcome: Outcome,
    remaining: usize,
}

struct Batch {
    id: u32,
    epoch: u32,
    paths: VecDeque<PathBuf>,
    conflict: Option<Collision>,
}

struct Collision {
    existing: Option<FileVersion>,
    source: FileVersion,
}

struct FileVersion {
    handle: Handle,
    len: u64,
    modified: Option<SystemTime>,
}

impl FileVersion {
    fn capture(path: &Path, metadata: &Metadata) -> io::Result<Self> {
        Ok(Self {
            handle: Handle::from_path(path)?,
            len: metadata.len(),
            modified: metadata.modified().ok(),
        })
    }

    fn matches(&self, path: &Path, metadata: &Metadata) -> io::Result<bool> {
        Ok(metadata.is_file()
            && !platform::is_link(metadata)
            && self.len == metadata.len()
            && self.modified == metadata.modified().ok()
            && self.handle == Handle::from_path(path)?)
    }
}

#[derive(Default)]
pub struct Drops {
    counter: AtomicU32,
    pending: Mutex<Option<Batch>>,
}

impl Drops {
    pub fn while_idle<T>(&self, task: impl FnOnce() -> AppResult<T>) -> AppResult<T> {
        let pending = self
            .pending
            .try_lock()
            .map_err(|_| "ファイルの移動中です。")?;
        if pending.is_some() {
            return Err("ファイルの移動中です。".into());
        }
        task()
    }

    pub fn begin(&self, epoch: u32, paths: Vec<PathBuf>) -> Option<u32> {
        if paths.is_empty() {
            return None;
        }
        let mut pending = self.pending.try_lock().ok()?;
        if pending.is_some() {
            return None;
        }
        let id = self.counter.fetch_add(1, Ordering::Relaxed) + 1;
        let mut seen = std::collections::HashSet::new();
        *pending = Some(Batch {
            id,
            epoch,
            paths: paths
                .into_iter()
                .filter(|path| seen.insert(path.clone()))
                .collect(),
            conflict: None,
        });
        Some(id)
    }

    #[cfg(target_os = "macos")]
    pub fn clear(&self) {
        if let Ok(mut pending) = self.pending.try_lock() {
            *pending = None;
        }
    }

    pub fn next(&self, library: &Library, id: u32, choice: Option<Choice>) -> AppResult<DropStep> {
        let mut pending = self.pending.lock().unwrap();
        let Some(batch) = pending.as_mut().filter(|batch| batch.id == id) else {
            return Ok(DropStep {
                outcome: Outcome::End,
                remaining: 0,
            });
        };
        let Some(source) = batch.paths.front() else {
            *pending = None;
            return Ok(DropStep {
                outcome: Outcome::End,
                remaining: 0,
            });
        };
        let name = display_name(source);
        let result = library.root_for_epoch(batch.epoch).and_then(|root| {
            // Bind the import to the selected volume, even if it vanishes during a prompt.
            let root = root.verified().map_err(error)?;
            move_file(&root, source, batch.conflict.take(), choice).map_err(error)
        });
        let outcome = match result {
            Ok(Move::Conflict(conflict)) => {
                let replace = conflict.existing.is_some();
                batch.conflict = Some(conflict);
                return Ok(DropStep {
                    outcome: Outcome::Conflict { name, replace },
                    remaining: batch.paths.len(),
                });
            }
            Ok(Move::Moved(path)) => Outcome::Moved {
                name: display_name(&path),
            },
            Ok(Move::Copied(path, reason)) => Outcome::Copied {
                name: display_name(&path),
                reason,
            },
            Ok(Move::Skipped) => Outcome::Skipped { name },
            Err(reason) => Outcome::Failed { name, reason },
        };
        batch.paths.pop_front();
        let remaining = batch.paths.len();
        if remaining == 0 {
            *pending = None;
        }
        Ok(DropStep { outcome, remaining })
    }
}

fn display_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

enum Move {
    Conflict(Collision),
    Moved(PathBuf),
    Copied(PathBuf, String),
    Skipped,
}

fn move_file(
    root: &Root,
    source: &Path,
    confirmed: Option<Collision>,
    choice: Option<Choice>,
) -> io::Result<Move> {
    if !source.is_absolute() {
        return Err(io::Error::other("ファイルの絶対パスが必要です。"));
    }
    let metadata = fs::symlink_metadata(source)?;
    if !metadata.is_file() || platform::is_link(&metadata) {
        return Err(io::Error::other("通常のファイルをドロップしてください。"));
    }
    if confirmed.is_some() && matches!(choice, Some(Choice::Skip)) {
        return Ok(Move::Skipped);
    }
    if let Some(collision) = &confirmed {
        check_version(source, &collision.source)?;
    }
    let original = root.path.join(
        source
            .file_name()
            .ok_or_else(|| io::Error::other("ファイル名がありません。"))?,
    );
    let source_version = FileVersion::capture(source, &metadata)?;
    let rename = confirmed.is_some() && matches!(choice, Some(Choice::Rename));
    let replacement = confirmed
        .as_ref()
        .filter(|_| matches!(choice, Some(Choice::Replace)))
        .and_then(|collision| collision.existing.as_ref());

    let mut counter = 1;
    loop {
        let destination = if rename {
            let candidate = numbered_path(&original, counter)?;
            counter += 1;
            candidate
        } else {
            original.clone()
        };
        if let Some(existing) = metadata_at(&destination)? {
            if !platform::is_link(&existing)
                && existing.is_file()
                && source_version.handle == Handle::from_path(&destination)?
            {
                return Ok(Move::Skipped);
            }
            if rename {
                continue;
            }
            let approved = replacement
                .map(|version| version.matches(&destination, &existing))
                .transpose()?
                .unwrap_or(false);
            if !approved {
                return Ok(Move::Conflict(collision_at(
                    &destination,
                    &existing,
                    source_version,
                )?));
            }
        } else if replacement.is_some() {
            // The old destination disappeared while the prompt was open.
            return Err(io::Error::other(
                "移動先が変更されました。もう一度ドロップしてください。",
            ));
        }
        match commit_move(root, source, &source_version, &destination, replacement) {
            Ok(result) => return Ok(result),
            Err(failure) if failure.kind() == io::ErrorKind::AlreadyExists => {
                if rename {
                    continue;
                }
                if let Some(metadata) = metadata_at(&destination)? {
                    return Ok(Move::Conflict(collision_at(
                        &destination,
                        &metadata,
                        source_version,
                    )?));
                }
                return Err(failure);
            }
            Err(failure) => return Err(failure),
        }
    }
}

fn metadata_at(path: &Path) -> io::Result<Option<Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(Some(metadata)),
        Err(failure) if failure.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(failure) => Err(failure),
    }
}

fn collision_at(path: &Path, metadata: &Metadata, source: FileVersion) -> io::Result<Collision> {
    let existing = if metadata.is_file() && !platform::is_link(metadata) {
        Some(FileVersion::capture(path, metadata)?)
    } else {
        None
    };
    Ok(Collision { existing, source })
}

fn numbered_path(path: &Path, number: u32) -> io::Result<PathBuf> {
    let mut name = OsString::from(
        path.file_stem()
            .ok_or_else(|| io::Error::other("ファイル名がありません。"))?,
    );
    name.push(format!(" ({number})"));
    if let Some(extension) = path.extension() {
        name.push(".");
        name.push(extension);
    }
    Ok(path.with_file_name(name))
}

fn commit_move(
    root: &Root,
    source: &Path,
    version: &FileVersion,
    destination: &Path,
    existing: Option<&FileVersion>,
) -> io::Result<Move> {
    root.verify()?;
    check_version(source, version)?;
    if let Some(existing) = existing {
        check_version(destination, existing)?;
    }
    match platform::rename(source, destination, existing.is_some()) {
        Ok(()) => return Ok(Move::Moved(destination.to_owned())),
        Err(failure)
            if matches!(
                failure.kind(),
                io::ErrorKind::CrossesDevices | io::ErrorKind::Unsupported
            ) => {}
        Err(failure) => return Err(failure),
    }
    copy_and_remove(root, source, version, destination, existing)
}

fn copy_and_remove(
    root: &Root,
    source: &Path,
    version: &FileVersion,
    destination: &Path,
    existing: Option<&FileVersion>,
) -> io::Result<Move> {
    let staging = tempfile::Builder::new()
        .prefix(STAGING_PREFIX)
        .tempdir_in(&root.path)?;
    let staged_file = staging.path().join("file");
    fs::copy(source, &staged_file)?;
    sync_file(&staged_file)?;
    check_version(source, version)?;
    root.verify()?;
    if let Some(existing) = existing {
        check_version(destination, existing)?;
    }
    match platform::rename(&staged_file, destination, existing.is_some()) {
        Ok(()) => {}
        Err(failure) if failure.kind() == io::ErrorKind::Unsupported && existing.is_none() => {
            copy_to_new_file(&staged_file, destination)?;
        }
        Err(failure) => return Err(failure),
    }
    match check_version(source, version).and_then(|()| fs::remove_file(source)) {
        Ok(()) => Ok(Move::Moved(destination.to_owned())),
        Err(failure) => Ok(Move::Copied(destination.to_owned(), failure.to_string())),
    }
}

fn check_version(path: &Path, version: &FileVersion) -> io::Result<()> {
    if version.matches(path, &fs::symlink_metadata(path)?)? {
        return Ok(());
    }
    Err(io::Error::other(
        "処理中にファイルが変更されました。もう一度ドロップしてください。",
    ))
}

fn sync_file(path: &Path) -> io::Result<()> {
    #[cfg(not(windows))]
    return fs::File::open(path)?.sync_all();
    #[cfg(windows)]
    {
        let permissions = fs::metadata(path)?.permissions();
        if permissions.readonly() {
            let mut writable = permissions.clone();
            writable.set_readonly(false);
            fs::set_permissions(path, writable)?;
        }
        let result = OpenOptions::new()
            .write(true)
            .open(path)
            .and_then(|file| file.sync_all());
        if permissions.readonly() {
            fs::set_permissions(path, permissions)?;
        }
        result
    }
}

fn copy_to_new_file(source: &Path, destination: &Path) -> io::Result<()> {
    let mut input = fs::File::open(source)?;
    let metadata = input.metadata()?;
    let mut output = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(destination)?;
    let result = (|| {
        io::copy(&mut input, &mut output)?;
        let mut times = FileTimes::new();
        if let Ok(modified) = metadata.modified() {
            times = times.set_modified(modified);
        }
        output.set_times(times)?;
        output.set_permissions(metadata.permissions())?;
        output.sync_all()
    })();
    drop(output);
    if result.is_err() {
        let _ = fs::remove_file(destination);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_with_explicit_collision_choices() {
        let directory = tempfile::tempdir().unwrap();
        let root = crate::library::Root {
            path: directory.path().join("root"),
            volume: None,
        };
        fs::create_dir(&root.path).unwrap();
        let source = directory.path().join("文書.txt");
        let target = root.path.join("文書.txt");
        fs::write(&source, b"new").unwrap();
        fs::write(&target, b"old").unwrap();
        let conflict = || match move_file(&root, &source, None, None).unwrap() {
            Move::Conflict(collision) => collision,
            _ => panic!("expected a collision"),
        };
        assert!(matches!(
            move_file(&root, &source, Some(conflict()), Some(Choice::Skip)).unwrap(),
            Move::Skipped
        ));
        assert_eq!(fs::read(&source).unwrap(), b"new");
        assert!(matches!(
            move_file(&root, &source, Some(conflict()), Some(Choice::Rename)).unwrap(),
            Move::Moved(_)
        ));
        assert_eq!(fs::read(&target).unwrap(), b"old");
        assert_eq!(fs::read(root.path.join("文書 (1).txt")).unwrap(), b"new");
        assert!(!source.exists());

        fs::write(&source, b"replacement").unwrap();
        let stale = conflict();
        fs::write(&target, b"changed").unwrap();
        assert!(matches!(
            move_file(&root, &source, Some(stale), Some(Choice::Replace)).unwrap(),
            Move::Conflict(_)
        ));
        assert_eq!(fs::read(&target).unwrap(), b"changed");
        assert_eq!(fs::read(&source).unwrap(), b"replacement");
        assert!(matches!(
            move_file(&root, &source, Some(conflict()), Some(Choice::Replace)).unwrap(),
            Move::Moved(_)
        ));
        assert_eq!(fs::read(&target).unwrap(), b"replacement");
        assert!(!source.exists());
    }

    #[test]
    fn write_failure_keeps_source() {
        let directory = tempfile::tempdir().unwrap();
        let root = crate::library::Root {
            path: directory.path().join("missing"),
            volume: None,
        };
        let source = directory.path().join("file");
        fs::write(&source, b"source data").unwrap();
        assert!(move_file(&root, &source, None, None).is_err());
        assert_eq!(fs::read(&source).unwrap(), b"source data");
    }

    #[test]
    fn staged_transfer_keeps_source_until_destination_is_committed() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("document.txt");
        fs::write(&source, b"source data").unwrap();
        let version = FileVersion::capture(&source, &fs::metadata(&source).unwrap()).unwrap();
        let root = crate::library::Root {
            path: directory.path().join("destination"),
            volume: Some("disconnected test volume".into()),
        };
        fs::create_dir(&root.path).unwrap();
        let target = root.path.join("document.txt");
        assert!(copy_and_remove(&root, &source, &version, &target, None).is_err());
        assert_eq!(fs::read(&source).unwrap(), b"source data");
        assert!(!target.exists());
        assert_eq!(fs::read_dir(&root.path).unwrap().count(), 0);

        let root = crate::library::Root {
            volume: None,
            ..root
        };
        assert!(matches!(
            copy_and_remove(&root, &source, &version, &target, None).unwrap(),
            Move::Moved(_)
        ));
        assert_eq!(fs::read(&target).unwrap(), b"source data");
        assert!(!source.exists());
    }
}
