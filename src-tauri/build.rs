fn main() {
    // Our own manifest (app.manifest): Tauri's Common Controls dependency
    // plus an explicit asInvoker level and supported Windows versions.
    println!("cargo:rerun-if-changed=app.manifest");
    let windows = tauri_build::WindowsAttributes::new().app_manifest(include_str!("app.manifest"));
    tauri_build::try_build(tauri_build::Attributes::new().windows_attributes(windows)).expect("failed to run tauri-build");
}
