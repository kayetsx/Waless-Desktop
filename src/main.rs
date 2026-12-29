#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod giphy;
mod logo;
mod media;
mod settings;
mod sound;
mod store;
mod theme;
mod tray;
mod ui;
mod video;
mod wa;

fn main() {
    if let Err(problem) = start() {
        eprintln!("{problem}");
        // There is no window yet that could say so.
        tray::alarm(&format!("Waless could not start: {problem}"));
        std::process::exit(1);
    }
}

fn start() -> Result<(), Box<dyn std::error::Error>> {
    // Two at once would fight over one login.
    if !settings::demo() && (!settings::alone() || tray::show_running()) {
        return Ok(());
    }
    for id in settings::accounts(&settings::root()) {
        let store = store::Store::open(&settings::folder(id))?;
        if settings::demo() {
            store::fill_demo(&store)?;
            media::fill_demo()?;
        }
    }
    Ok(ui::run()?)
}

#[cfg(test)]
mod tests {
    #[test]
    fn library_opens_a_session_database() {
        let path = std::env::temp_dir().join(format!("waless-probe-{}.db", std::process::id()));
        let opened = tokio::runtime::Runtime::new().unwrap().block_on(async {
            whatsapp_rust::prelude::SqliteStore::open(&path.to_string_lossy()).await.map(drop)
        });
        let _ = std::fs::remove_file(&path);
        opened.unwrap();
    }
}
