fn main() {
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(
        tauri_build::AppManifest::new().commands(&[
            "open_library",
            "choose_folder",
            "refresh_library",
            "check_folder",
            "file_preview",
            "open_video_preview",
            "close_video_preview",
            "delete_entry",
            "rename_video",
            "next_drop",
            "drag_files",
        ]),
    ))
    .expect("failed to build the Tauri application");
}
