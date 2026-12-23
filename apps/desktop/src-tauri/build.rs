fn main() {
    // `api` is the only app command; capabilities/main.json grants it to the main window.
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(&["api"])),
    )
    .expect("tauri build script");
}
