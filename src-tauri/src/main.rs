#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde::Serialize;
use std::{
    fs::{self, DirEntry},
    io,
    path::Path,
};
#[cfg(target_os = "macos")]
use tauri::{Manager, RunEvent, WebviewWindowBuilder};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PdfEntry {
    name: String,
    parent_path: String,
}

fn scan_pdf_entries(directory: &Path) -> io::Result<Vec<PdfEntry>> {
    let mut pending = vec![directory.to_path_buf()];
    let mut matches = Vec::new();

    while let Some(parent) = pending.pop() {
        let mut entries = fs::read_dir(&parent)?.collect::<io::Result<Vec<_>>>()?;
        entries.sort_by_cached_key(DirEntry::file_name);

        for entry in entries {
            if entry.file_type()?.is_dir() {
                pending.push(entry.path());
            }

            let file_name = entry.file_name();
            let name = file_name.to_string_lossy();
            if name.rsplit('.').next() == Some("pdf") {
                matches.push(PdfEntry {
                    name: name.into_owned(),
                    parent_path: parent.to_string_lossy().into_owned(),
                });
            }
        }
    }

    Ok(matches)
}

#[tauri::command]
async fn list_pdf_entries(directory_path: String) -> Result<Vec<PdfEntry>, String> {
    tauri::async_runtime::spawn_blocking(move || scan_pdf_entries(Path::new(&directory_path)))
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_clipboard_manager::init())
        .invoke_handler(tauri::generate_handler![list_pdf_entries])
        .build(tauri::generate_context!())
        .expect("failed to initialize Libraries")
        .run(|_app, _event| {
            #[cfg(target_os = "macos")]
            match _event {
                RunEvent::ExitRequested {
                    code: None, api, ..
                } => api.prevent_exit(),
                RunEvent::Reopen { .. } if _app.get_webview_window("main").is_none() => {
                    let config = &_app.config().app.windows[0];
                    if let Err(error) = WebviewWindowBuilder::from_config(_app, config)
                        .and_then(|window| window.build())
                    {
                        eprintln!("failed to reopen the main window: {error}");
                    }
                }
                _ => {}
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn finds_pdf_entries_in_root_and_nested_directories() {
        let root = tempdir().unwrap();
        let nested = root.path().join("日本語 フォルダ");
        fs::create_dir(&nested).unwrap();
        fs::write(root.path().join("root.pdf"), []).unwrap();
        fs::write(root.path().join("excluded.PDF"), []).unwrap();
        fs::write(root.path().join("excluded.txt"), []).unwrap();
        fs::write(nested.join("資料.pdf"), []).unwrap();

        let entries = scan_pdf_entries(root.path()).unwrap();
        let results: Vec<_> = entries
            .iter()
            .map(|entry| (entry.name.as_str(), Path::new(&entry.parent_path)))
            .collect();

        assert_eq!(
            results,
            [("root.pdf", root.path()), ("資料.pdf", nested.as_path())],
        );
    }

    #[test]
    fn distinguishes_an_empty_directory_from_a_missing_directory() {
        let root = tempdir().unwrap();

        assert!(scan_pdf_entries(root.path()).unwrap().is_empty());
        assert_eq!(
            scan_pdf_entries(&root.path().join("missing"))
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound,
        );
    }

    #[cfg(unix)]
    #[test]
    fn does_not_walk_symlinked_subdirectories() {
        let root = tempdir().unwrap();
        let target = tempdir().unwrap();
        fs::write(target.path().join("linked.pdf"), []).unwrap();
        std::os::unix::fs::symlink(target.path(), root.path().join("linked")).unwrap();

        assert!(scan_pdf_entries(root.path()).unwrap().is_empty());
    }
}
