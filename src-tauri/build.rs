fn main() {
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(&["list_pdf_entries"])),
    )
    .expect("failed to build the Tauri application");
}
