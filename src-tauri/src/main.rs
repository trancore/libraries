#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod library;
mod platform;
mod preview;
mod transfer;
mod video;

use library::{error, verify_regular_file, AppResult, Library, LibraryInfo, Root, SnapshotEvent};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use tauri::{
    ipc::{Channel, Response},
    AppHandle, DragDropEvent, Emitter, Manager, WebviewWindow, WindowEvent,
};
#[cfg(target_os = "macos")]
use tauri::{RunEvent, WebviewWindowBuilder};
use tauri_plugin_dialog::DialogExt;
use tokio::sync::Semaphore;
use transfer::{Choice, DropStep, Drops};
use video::VideoServer;

struct PreviewSlots(Semaphore);
#[derive(Default)]
struct Dragging(Arc<AtomicBool>);

async fn blocking<T: Send + 'static>(
    task: impl FnOnce() -> AppResult<T> + Send + 'static,
) -> AppResult<T> {
    tauri::async_runtime::spawn_blocking(task)
        .await
        .map_err(error)?
}

#[tauri::command]
async fn open_library(
    app: AppHandle,
    legacy: Option<String>,
    snapshots: Channel<SnapshotEvent>,
) -> AppResult<LibraryInfo> {
    blocking(move || app.state::<Library>().load(legacy, &snapshots)).await
}

#[tauri::command]
async fn choose_folder(window: WebviewWindow) -> AppResult<Option<LibraryInfo>> {
    blocking(move || {
        let app = window.app_handle();
        let choice = app
            .dialog()
            .file()
            .set_title("検索フォルダを選択")
            .set_parent(&window)
            .blocking_pick_folder();
        let Some(path) = choice else {
            return Ok(None);
        };
        let path = path.into_path().map_err(error)?;
        if !path.is_absolute() {
            return Err("絶対パスのフォルダを選択してください。".into());
        }
        let root = Root { path, volume: None }.verified().map_err(error)?;
        let result = app
            .state::<Drops>()
            .while_idle(|| app.state::<Library>().select_root(root, false))?;
        app.state::<VideoServer>().revoke_other_roots(result.epoch);
        Ok(Some(result))
    })
    .await
}

#[tauri::command]
async fn refresh_library(
    app: AppHandle,
    epoch: u32,
    snapshots: Channel<SnapshotEvent>,
) -> AppResult<LibraryInfo> {
    blocking(move || app.state::<Library>().refresh(epoch, &snapshots)).await
}

#[tauri::command]
async fn check_folder(app: AppHandle, epoch: u32) -> AppResult<()> {
    blocking(move || app.state::<Library>().check_root(epoch)).await
}

#[tauri::command]
async fn file_preview(
    app: AppHandle,
    revision: u32,
    id: u32,
    expanded: Option<bool>,
    page: Option<u32>,
) -> AppResult<Response> {
    let slots = app.state::<PreviewSlots>();
    let _slot = slots.0.acquire().await.map_err(error)?;
    let app = app.clone();
    blocking(move || {
        let (root, path) = app.state::<Library>().file_path(revision, id, false)?;
        let result = if verify_regular_file(&root, &path).is_ok() {
            preview::load(&path, expanded.unwrap_or(false), page.unwrap_or(1))
        } else {
            preview::Preview::Unavailable
        };
        Ok(Response::new(result.encode()))
    })
    .await
}

#[tauri::command]
async fn open_video_preview(
    app: AppHandle,
    epoch: u32,
    revision: u32,
    id: u32,
) -> AppResult<String> {
    blocking(move || {
        let library = app.state::<Library>();
        let (file, mime) = library.open_video(epoch, revision, id)?;
        let server = app.state::<VideoServer>();
        let url = server.open(epoch, file, mime)?;
        if !library.is_current_root(epoch) {
            server.close(&url);
            return Err("フォルダが切り替わりました。".into());
        }
        Ok(url)
    })
    .await
}

#[tauri::command]
fn close_video_preview(app: AppHandle, url: String) {
    app.state::<VideoServer>().close(&url);
}

#[tauri::command]
async fn delete_entry(
    app: AppHandle,
    epoch: u32,
    revision: u32,
    id: u32,
    snapshots: Channel<SnapshotEvent>,
) -> AppResult<()> {
    blocking(move || {
        app.state::<Drops>().while_idle(|| {
            app.state::<Library>()
                .delete_entry(epoch, revision, id, &snapshots)
        })
    })
    .await
}

#[tauri::command]
async fn rename_video(
    app: AppHandle,
    epoch: u32,
    revision: u32,
    id: u32,
    name: String,
    snapshots: Channel<SnapshotEvent>,
) -> AppResult<()> {
    blocking(move || {
        app.state::<Drops>().while_idle(|| {
            app.state::<Library>()
                .rename_video(epoch, revision, id, &name, &snapshots)
        })
    })
    .await
}

#[tauri::command]
async fn next_drop(app: AppHandle, id: u32, choice: Option<Choice>) -> AppResult<DropStep> {
    blocking(move || {
        app.state::<Drops>()
            .next(&app.state::<Library>(), id, choice)
    })
    .await
}

#[tauri::command]
async fn drag_files(window: WebviewWindow, revision: u32, ids: Vec<u32>) -> AppResult<()> {
    if ids.is_empty() {
        return Ok(());
    }
    let library = window.state::<Library>();
    let paths = ids
        .into_iter()
        .map(|id| library.file_path(revision, id, true).map(|(_, path)| path))
        .collect::<AppResult<Vec<_>>>()?;
    let active = window.state::<Dragging>().0.clone();
    if active.swap(true, Ordering::AcqRel) {
        return Ok(());
    }
    let (send, receive) = tokio::sync::oneshot::channel();
    let drag_window = window.clone();
    let on_main = active.clone();
    if let Err(failure) = window.run_on_main_thread(move || {
        let reset = on_main.clone();
        let outcome = platform::start_drag(&drag_window, paths, move || {
            reset.store(false, Ordering::Release)
        });
        if outcome.is_err() {
            on_main.store(false, Ordering::Release);
        }
        let _ = send.send(outcome);
    }) {
        active.store(false, Ordering::Release);
        return Err(error(failure));
    }
    receive.await.map_err(error)?
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .setup(|app| {
            let storage = app.path().app_local_data_dir()?;
            std::fs::create_dir_all(&storage)?;
            app.manage(
                Library::new(storage.join("library.sqlite3")).map_err(std::io::Error::other)?,
            );
            app.manage(Drops::default());
            app.manage(VideoServer::default());
            app.manage(Dragging::default());
            app.manage(PreviewSlots(Semaphore::new(4)));
            Ok(())
        })
        // Tauri routes file drops for the main webview through window events.
        .on_window_event(|window, event| {
            if window.label() != "main" {
                return;
            }
            if matches!(event, WindowEvent::Destroyed) {
                window.state::<VideoServer>().clear();
            }
            let WindowEvent::DragDrop(event) = event else {
                return;
            };
            let dragging = window.state::<Dragging>().0.load(Ordering::Acquire);
            match event {
                DragDropEvent::Enter { paths, .. } if !dragging && !paths.is_empty() => {
                    let _ = window.emit_to(window.label(), "library-drop-hover", true);
                }
                DragDropEvent::Leave => {
                    let _ = window.emit_to(window.label(), "library-drop-hover", false);
                }
                DragDropEvent::Drop { paths, .. } => {
                    let _ = window.emit_to(window.label(), "library-drop-hover", false);
                    let library = window.state::<Library>();
                    if !dragging {
                        if let Some(epoch) = library.drop_epoch() {
                            if let Some(id) = window.state::<Drops>().begin(epoch, paths.clone()) {
                                let _ = window.emit_to(window.label(), "library-drop", id);
                            }
                        }
                    }
                }
                _ => {}
            }
        })
        .invoke_handler(tauri::generate_handler![
            open_library,
            choose_folder,
            refresh_library,
            check_folder,
            file_preview,
            open_video_preview,
            close_video_preview,
            delete_entry,
            rename_video,
            next_drop,
            drag_files,
        ])
        .build(tauri::generate_context!())
        .expect("failed to initialize Libraries")
        .run(|_app, _event| {
            #[cfg(target_os = "macos")]
            match _event {
                RunEvent::ExitRequested {
                    code: None, api, ..
                } => api.prevent_exit(),
                RunEvent::Reopen { .. } if _app.get_webview_window("main").is_none() => {
                    _app.state::<Drops>().clear();
                    let config = &_app.config().app.windows[0];
                    if let Err(failure) = WebviewWindowBuilder::from_config(_app, config)
                        .and_then(|window| window.build())
                    {
                        eprintln!("failed to reopen the main window: {failure}");
                    }
                }
                _ => {}
            }
        });
}
