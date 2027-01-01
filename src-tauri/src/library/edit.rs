use super::{error, modified_at, AppResult, EntryKind, IndexedEntry, Library, SnapshotEvent};
use crate::platform;
use std::{
    fs::{self, File},
    io,
    path::{Component, Path, PathBuf},
};
use tauri::ipc::Channel;

pub(crate) fn video_mime(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "mp4" | "m4v" => Some("video/mp4"),
        "mov" => Some("video/quicktime"),
        "webm" => Some("video/webm"),
        _ => None,
    }
}

impl Library {
    pub fn open_video(
        &self,
        epoch: u32,
        revision: u32,
        id: u32,
    ) -> AppResult<(File, &'static str)> {
        let active = self.active.lock().unwrap();
        let (entry, root) = active.edit_target(epoch, revision, id, false)?;
        let mime = video_mime(&entry.path)
            .filter(|_| entry.kind == EntryKind::File)
            .ok_or("動画ファイルを選択してください。")?;
        let path = checked_path(&root.path, entry).map_err(error)?;
        let file = File::open(path).map_err(error)?;
        Ok((file, mime))
    }

    pub fn delete_entry(
        &self,
        epoch: u32,
        revision: u32,
        id: u32,
        snapshots: &Channel<SnapshotEvent>,
    ) -> AppResult<()> {
        self.trash_entry_with(epoch, revision, id, snapshots, platform::move_to_trash)
    }

    fn trash_entry_with(
        &self,
        epoch: u32,
        revision: u32,
        id: u32,
        snapshots: &Channel<SnapshotEvent>,
        trash: impl FnOnce(&Path) -> io::Result<()>,
    ) -> AppResult<()> {
        let mut active = self.active.lock().unwrap();
        let (entry, root) = active.edit_target(epoch, revision, id, true)?;
        let relative = entry.path.clone();
        let path = checked_path(&root.path, entry).map_err(error)?;
        if platform::volume_identity(&path).map_err(error)? != root.verify().map_err(error)? {
            return Err("別のボリューム上にある項目はゴミ箱に移動できません。".into());
        }
        trash(&path).map_err(error)?;
        active
            .snapshot
            .entries
            .retain(|item| !item.path.starts_with(&relative));
        update_parent_date(&mut active, &relative);
        self.publish_edit(&mut active, snapshots)
    }

    pub fn rename_video(
        &self,
        epoch: u32,
        revision: u32,
        id: u32,
        name: &str,
        snapshots: &Channel<SnapshotEvent>,
    ) -> AppResult<()> {
        let mut active = self.active.lock().unwrap();
        let (entry, root) = active.edit_target(epoch, revision, id, true)?;
        if entry.kind != EntryKind::File || video_mime(&entry.path).is_none() {
            return Err("動画ファイルを選択してください。".into());
        }
        let path = checked_path(&root.path, entry).map_err(error)?;
        let next = renamed_path(&entry.path, name)?;
        if entry.path != next {
            platform::rename(&path, &root.path.join(&next), false).map_err(|failure| {
                if failure.kind() == io::ErrorKind::AlreadyExists {
                    "同じ名前のファイルまたはフォルダがあります。".into()
                } else {
                    error(failure)
                }
            })?;
            update_parent_date(&mut active, &next);
            active.snapshot.entries[id as usize].path = next;
            self.publish_edit(&mut active, snapshots)?;
        }
        Ok(())
    }

    fn publish_edit(
        &self,
        active: &mut super::Active,
        snapshots: &Channel<SnapshotEvent>,
    ) -> AppResult<()> {
        active.snapshot.revision = active.next_revision();
        let persisted = self.store.save_snapshot(
            active.root.as_ref().expect("checked edit root"),
            &active.snapshot.entries,
            active
                .cached_at
                .expect("an editable snapshot is already cached"),
        );
        active.snapshot.emit(snapshots)?;
        persisted.map_err(|failure| {
            format!("ファイル操作は完了しましたが、一覧を保存できませんでした。{failure}")
        })
    }
}

impl super::Active {
    fn edit_target(
        &self,
        epoch: u32,
        revision: u32,
        id: u32,
        writing: bool,
    ) -> AppResult<(&IndexedEntry, &super::Root)> {
        if self.epoch != epoch {
            return Err("フォルダが切り替わりました。".into());
        }
        if !self.online {
            return Err("フォルダに接続できません。".into());
        }
        if writing && self.scan.is_some() {
            return Err("一覧の更新が終わってから操作してください。".into());
        }
        let snapshot = if self.snapshot.revision == revision {
            Some(&self.snapshot)
        } else if !writing {
            self.staging
                .as_ref()
                .filter(|snapshot| snapshot.revision == revision)
        } else {
            None
        };
        let entry = snapshot
            .and_then(|snapshot| snapshot.entries.get(id as usize))
            .ok_or("一覧が更新されました。")?;
        let root = self.root.as_ref().ok_or("フォルダを選択してください。")?;
        root.verify().map_err(error)?;
        Ok((entry, root))
    }
}

fn update_parent_date(active: &mut super::Active, relative: &Path) {
    let Some(parent) = relative
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
    else {
        return;
    };
    let path = active
        .root
        .as_ref()
        .expect("checked edit root")
        .path
        .join(parent);
    if let Some(entry) = active
        .snapshot
        .entries
        .iter_mut()
        .find(|entry| entry.path == parent)
    {
        entry.modified_at = fs::symlink_metadata(path)
            .ok()
            .as_ref()
            .and_then(modified_at);
    }
}

fn checked_path(root: &Path, entry: &IndexedEntry) -> io::Result<PathBuf> {
    let mut components = entry.path.components().peekable();
    let mut path = root.to_path_buf();
    loop {
        let Some(Component::Normal(name)) = components.next() else {
            return Err(io::Error::other("対象のパスを確認できません。"));
        };
        path.push(name);
        let metadata = fs::symlink_metadata(&path)?;
        let last = components.peek().is_none();
        let is_directory = !last || entry.kind == EntryKind::Directory;
        if platform::is_link(&metadata)
            || if is_directory {
                !metadata.is_dir()
            } else {
                !metadata.is_file()
            }
        {
            return Err(io::Error::other("対象の種類が変更されました。"));
        }
        if last {
            if entry.modified_at.is_some() && modified_at(&metadata) != entry.modified_at {
                return Err(io::Error::other(
                    "対象が変更されました。一覧を更新してください。",
                ));
            }
            return Ok(path);
        }
    }
}

fn renamed_path(path: &Path, name: &str) -> AppResult<PathBuf> {
    let invalid = "ファイル名に使える名前を入力してください。";
    if name.trim().is_empty()
        || name.ends_with(['.', ' '])
        || name
            .chars()
            .any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c))
    {
        return Err(invalid.into());
    }
    let head = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    if matches!(
        head.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|prefix| {
        head.strip_prefix(prefix).is_some_and(|tail| {
            matches!(
                tail,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    }) {
        return Err(invalid.into());
    }
    let mut filename = std::ffi::OsString::from(name);
    filename.push(".");
    filename.push(path.extension().ok_or(invalid)?);
    Ok(path.with_file_name(filename))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::Root;

    #[test]
    fn edits_files_and_directories_and_persists_the_new_snapshot() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("library");
        let db = directory.path().join("index.sqlite3");
        fs::create_dir_all(root.join("nested/deeper")).unwrap();
        fs::write(root.join("nested/deeper/note.txt"), b"note").unwrap();
        fs::write(root.join("nested/original.MP4"), b"video").unwrap();
        fs::write(root.join("nested/existing.MP4"), b"existing").unwrap();
        let library = Library::new(db.clone()).unwrap();
        let channel = Channel::new(|_| Ok(()));
        let epoch = library
            .select_root(
                Root {
                    path: root.clone(),
                    volume: None,
                },
                false,
            )
            .unwrap()
            .epoch;
        library.refresh(epoch, &channel).unwrap();

        let target = |path: &str| {
            let state = library.active.lock().unwrap();
            let index = state
                .snapshot
                .entries
                .iter()
                .position(|entry| entry.path == Path::new(path))
                .unwrap();
            (state.snapshot.revision, index as u32)
        };
        let (revision, id) = target("nested/original.MP4");
        assert_eq!(
            library.open_video(epoch, revision, id).unwrap().1,
            "video/mp4"
        );
        assert!(library
            .rename_video(epoch, revision, id, "../outside", &channel)
            .is_err());
        assert!(library
            .rename_video(epoch, revision, id, "existing", &channel)
            .is_err());
        assert_eq!(
            fs::read(root.join("nested/existing.MP4")).unwrap(),
            b"existing"
        );
        library
            .rename_video(epoch, revision, id, "変更後", &channel)
            .unwrap();
        assert_eq!(fs::read(root.join("nested/変更後.MP4")).unwrap(), b"video");
        assert!(library.delete_entry(epoch, revision, id, &channel).is_err());

        let (revision, id) = target("nested/existing.MP4");
        assert!(library
            .delete_entry(epoch + 1, revision, id, &channel)
            .is_err());
        let fixture_trash = directory.path().join("trash");
        fs::create_dir(&fixture_trash).unwrap();
        let move_to_fixture_trash =
            |path: &Path| fs::rename(path, fixture_trash.join(path.file_name().unwrap()));
        assert!(library
            .trash_entry_with(epoch, revision, id, &channel, |_| {
                Err(io::Error::other("trash unavailable"))
            })
            .is_err());
        assert_eq!(target("nested/existing.MP4"), (revision, id));
        assert_eq!(
            fs::read(root.join("nested/existing.MP4")).unwrap(),
            b"existing"
        );
        library
            .trash_entry_with(epoch, revision, id, &channel, move_to_fixture_trash)
            .unwrap();
        let (revision, id) = target("nested/deeper");
        library
            .trash_entry_with(epoch, revision, id, &channel, move_to_fixture_trash)
            .unwrap();
        assert!(!root.join("nested/deeper").exists());
        assert_eq!(
            fs::read(fixture_trash.join("existing.MP4")).unwrap(),
            b"existing"
        );
        assert_eq!(
            fs::read(fixture_trash.join("deeper/note.txt")).unwrap(),
            b"note"
        );

        let restored = Library::new(db).unwrap();
        let restored = restored.active.lock().unwrap();
        assert_eq!(restored.snapshot.entries.len(), 2);
        assert!(restored
            .snapshot
            .entries
            .iter()
            .any(|entry| entry.path == Path::new("nested/変更後.MP4")));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn trash_target_rejects_paths_through_symbolic_links() {
        use std::os::unix::fs::symlink;

        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("library");
        let outside = directory.path().join("outside");
        let child = root.join("child");
        fs::create_dir_all(&child).unwrap();
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("keep.txt"), b"preserve").unwrap();
        symlink(&outside, child.join("link")).unwrap();

        let unsafe_entry = IndexedEntry {
            path: PathBuf::from("child/link/keep.txt"),
            kind: EntryKind::File,
            modified_at: None,
        };
        assert!(checked_path(&root, &unsafe_entry).is_err());
        assert_eq!(fs::read(outside.join("keep.txt")).unwrap(), b"preserve");
    }
}
