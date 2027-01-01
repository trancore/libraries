use super::{EntryKind, IndexedEntry, Root, BATCH_SIZE};
use crate::{platform, transfer::STAGING_PREFIX};
use std::{
    fs::{self, Metadata},
    io,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

pub(crate) fn verify_regular_file(root: &Root, path: &Path) -> io::Result<()> {
    root.verify()?;
    let relative = path.strip_prefix(&root.path).map_err(io::Error::other)?;
    let mut checked = root.path.clone();
    let mut components = relative.components().peekable();
    while let Some(component) = components.next() {
        checked.push(component);
        let metadata = fs::symlink_metadata(&checked)?;
        if platform::is_link(&metadata)
            || if components.peek().is_none() {
                !metadata.is_file()
            } else {
                !metadata.is_dir()
            }
        {
            return Err(io::Error::other("ファイルの種類が変更されました。"));
        }
    }
    Ok(())
}

pub(super) fn collect_entries(
    root: &Path,
    mut consume: impl FnMut(&[IndexedEntry]) -> io::Result<()>,
) -> io::Result<Vec<PathBuf>> {
    let mut dirs = vec![root.to_path_buf()];
    let mut batch = Vec::with_capacity(BATCH_SIZE);
    let mut blocked = Vec::new();
    while let Some(dir) = dirs.pop() {
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(failure) if dir != root && failure.kind() == io::ErrorKind::NotFound => continue,
            Err(failure) if dir != root && failure.kind() == io::ErrorKind::PermissionDenied => {
                blocked.push(dir.strip_prefix(root).map_err(io::Error::other)?.to_owned());
                continue;
            }
            Err(failure) => {
                if !batch.is_empty() {
                    consume(&batch)?;
                }
                return Err(failure);
            }
        };
        for entry in entries {
            let entry = match entry {
                Err(failure) if failure.kind() == io::ErrorKind::NotFound => continue,
                entry => entry?,
            };
            let file_type = match entry.file_type() {
                Err(failure) if failure.kind() == io::ErrorKind::NotFound => continue,
                file_type => file_type?,
            };
            if file_type.is_symlink() {
                continue;
            }
            let path = entry.path();
            let (kind, metadata) = if file_type.is_dir() {
                if dir == root
                    && entry
                        .file_name()
                        .to_string_lossy()
                        .starts_with(STAGING_PREFIX)
                {
                    continue;
                }
                let metadata = match entry.metadata() {
                    Err(failure) if failure.kind() == io::ErrorKind::NotFound => continue,
                    metadata => metadata?,
                };
                if platform::is_link(&metadata) {
                    continue;
                }
                dirs.push(path.clone());
                (EntryKind::Directory, Some(metadata))
            } else if file_type.is_file() {
                (EntryKind::File, entry.metadata().ok())
            } else {
                continue;
            };
            batch.push(IndexedEntry {
                path: path
                    .strip_prefix(root)
                    .map_err(io::Error::other)?
                    .to_path_buf(),
                kind,
                modified_at: metadata.as_ref().and_then(modified_at),
            });
            if batch.len() == BATCH_SIZE {
                consume(&batch)?;
                batch.clear();
            }
        }
        // Publish the first small folder without waiting for the rest of the tree.
        if !batch.is_empty() {
            consume(&batch)?;
            batch.clear();
        }
    }
    Ok(blocked)
}

pub(super) fn modified_at(metadata: &Metadata) -> Option<i64> {
    match metadata.modified().ok()?.duration_since(UNIX_EPOCH) {
        Ok(elapsed) => i64::try_from(elapsed.as_millis()).ok(),
        Err(before_epoch) => i64::try_from(before_epoch.duration().as_millis())
            .ok()
            .map(|ms| -ms),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn walks_real_files_in_subfolders_without_following_symlinks() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("root");
        let outside = directory.path().join("outside");
        fs::create_dir_all(root.join("actual")).unwrap();
        fs::create_dir(root.join("empty")).unwrap();
        fs::create_dir(&outside).unwrap();
        let file = root.join("actual/file");
        fs::write(&file, b"listed").unwrap();
        fs::File::open(&file)
            .unwrap()
            .set_times(
                fs::FileTimes::new()
                    .set_modified(UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000)),
            )
            .unwrap();
        fs::write(outside.join("not-listed.pdf"), b"outside").unwrap();
        std::os::unix::fs::symlink(&outside, root.join("alias")).unwrap();
        let mut entries = Vec::new();
        collect_entries(&root, |batch| {
            entries.extend_from_slice(batch);
            Ok(())
        })
        .unwrap();
        entries.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        assert_eq!(
            entries,
            [
                IndexedEntry {
                    path: "actual".into(),
                    kind: EntryKind::Directory,
                    modified_at: modified_at(&fs::metadata(root.join("actual")).unwrap()),
                },
                IndexedEntry {
                    path: PathBuf::from("actual").join("file"),
                    kind: EntryKind::File,
                    modified_at: Some(1_700_000_000_000),
                },
                IndexedEntry {
                    path: "empty".into(),
                    kind: EntryKind::Directory,
                    modified_at: modified_at(&fs::metadata(root.join("empty")).unwrap()),
                },
            ]
        );
    }
}
