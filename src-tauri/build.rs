fn main() {
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(
        tauri_build::AppManifest::new().commands(&[
            "open_library",
            "choose_folder",
            "refresh_library",
            "check_folder",
            "file_preview",
            "next_drop",
            "drag_files",
        ]),
    ))
    .expect("failed to build the Tauri application");
}
