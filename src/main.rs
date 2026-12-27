fn main() {
    let storage_dir = std::env::var("HOME")
        .map(|home| std::path::PathBuf::from(home).join(".lx-music-mobile-rs"))
        .unwrap_or_else(|_| std::env::temp_dir().join("lx-music-mobile-rs"));
    if let Err(err) = lx_music_mobile_rs::init_app_storage(storage_dir) {
        eprintln!("failed to initialize storage: {err}");
    }
    if let Err(err) = lx_music_mobile_rs::run_ui() {
        eprintln!("failed to run UI: {err}");
        std::process::exit(1);
    }
}