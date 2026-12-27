#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod giphy;
mod logo;
mod media;
mod settings;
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
    if std::env::args().any(|a| a == "--probe") {
        return probe();
    }
    // Two at once would fight over one login.
    if !settings::demo() && (!settings::alone() || tray::show_running()) {
        return Ok(());
    }
    let store = store::Store::open(&settings::data_dir())?;
    if settings::demo() {
        store::fill_demo(&store)?;
        media::fill_demo()?;
    }
    drop(store);
    Ok(ui::run()?)
}

/// Opens a throwaway session database to prove the WhatsApp library works here. No network.
fn probe() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::temp_dir().join(format!("waless-probe-{}.db", std::process::id()));
    let result = tokio::runtime::Runtime::new()?.block_on(async {
        whatsapp_rust::prelude::SqliteStore::open(&path.to_string_lossy()).await.map(drop)
    });
    let _ = std::fs::remove_file(&path);
    result?;
    println!("library ok");
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn library_opens_a_session_database() {
        super::probe().unwrap();
    }
}
