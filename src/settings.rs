//! What the user can change, kept in `%LOCALAPPDATA%\Waless\settings.json`.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::{fs, io};

use serde::{Deserialize, Serialize};

use crate::theme::{Theme, presets};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The colors in use, including edits not yet saved as a theme.
    pub theme: Theme,
    pub saved: Vec<Theme>,
    /// Interface size in percent.
    pub size: u16,
    pub notify: bool,
    /// The name of the file I chose as the sound of a new message; empty for the one of Windows.
    pub sound: String,
    /// Closing the window leaves Waless running beside the clock.
    pub tray: bool,
    /// My own key for searching GIFs on GIPHY; empty until I add one.
    pub giphy: String,
    /// The version whose news I have seen.
    pub seen: String,
    /// Saved texts: the word after the slash, and what it becomes.
    pub replies: Vec<(String, String)>,
    /// Until when only favorites may notify me; 0 when focus mode is off.
    pub focus: i64,
    /// Names and messages show only under the pointer.
    pub blur: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { theme: presets()[1].clone(), saved: Vec::new(), size: 100, notify: true, sound: String::new(), tray: true, giphy: String::new(), seen: String::new(), replies: Vec::new(), focus: 0, blur: false }
    }
}

/// `--demo` shows made-up chats in a throwaway folder and never connects.
pub fn demo() -> bool {
    std::env::args().any(|a| a == "--demo")
}

thread_local! {
    /// Whose files this thread works on. Every connection has threads of its own.
    static ACCOUNT: Cell<u32> = const { Cell::new(0) };
}

pub fn enter(account: u32) {
    ACCOUNT.set(account);
}

pub fn account() -> u32 {
    ACCOUNT.get()
}

/// Work for another thread, on the files of the account that asks for it now.
pub fn here<T>(work: impl FnOnce() -> T) -> impl Future<Output = T> {
    let id = account();
    async move {
        enter(id);
        work()
    }
}

/// The folder of the account this thread works for.
pub fn data_dir() -> PathBuf {
    folder(account())
}

/// The first account lives where the only one used to be.
pub fn folder(account: u32) -> PathBuf {
    if account == 0 { root() } else { root().join(format!("account-{account}")) }
}

/// The accounts in this folder. At least one, which may still have to be linked.
pub fn accounts(root: &Path) -> Vec<u32> {
    let mut ids = vec![0];
    for entry in fs::read_dir(root).into_iter().flatten().flatten() {
        let Some(id) = entry.file_name().to_str().and_then(|name| name.strip_prefix("account-")?.parse().ok()).filter(|id| *id > 0) else { continue };
        match fs::read_to_string(entry.path().join(RETIRED)) {
            // It never had chats, and nothing has it open yet.
            Ok(why) if why == EMPTY => drop(fs::remove_dir_all(entry.path())),
            Ok(_) => {}
            Err(_) => ids.push(id),
        }
    }
    if ids.len() > 1 && root.join(RETIRED).exists() {
        ids.remove(0);
    }
    ids.sort();
    ids
}

/// A number no account has or had.
pub fn free(root: &Path) -> u32 {
    (1..).find(|id| !root.join(format!("account-{id}")).exists()).unwrap_or(1)
}

const RETIRED: &str = "removed";
const EMPTY: &str = "empty";

/// Takes an account off the list. Its folder stays when it has chats.
pub fn retire(folder: &Path, chats: bool) -> io::Result<()> {
    fs::write(folder.join(RETIRED), if chats { "chats kept" } else { EMPTY })
}

/// What all accounts share: settings, the lock and pasted pictures.
pub fn root() -> PathBuf {
    if demo() {
        return std::env::temp_dir().join(format!("waless-demo-{}", std::process::id()));
    }
    std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from).join("Waless")
}

/// Makes this the only Waless on these chats, or shows the one that is running and returns false.
pub fn alone() -> bool {
    let dir = root();
    let _ = fs::create_dir_all(&dir);
    let Ok(file) = fs::File::create(dir.join("lock")) else { return true }; // opening the chats reports the real problem
    // The other one may still be starting, without its icon, or closing to make room for a new version.
    for _ in 0..100 {
        if !matches!(file.try_lock(), Err(fs::TryLockError::WouldBlock)) {
            std::mem::forget(file); // locked until the program ends
            return true;
        }
        if crate::tray::show_running() {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    false
}

impl Settings {
    /// Never fails: a broken file is set aside and the defaults are used.
    pub fn load(dir: &Path) -> Self {
        let path = dir.join("settings.json");
        let Ok(text) = fs::read_to_string(&path) else { return Self::default() };
        match serde_json::from_str::<Self>(&text) {
            Ok(mut settings) => {
                settings.size = settings.size.clamp(80, 150);
                settings
            }
            Err(_) => {
                let _ = fs::rename(&path, dir.join("settings.broken.json"));
                Self::default()
            }
        }
    }

    pub fn save(&self, dir: &Path) -> io::Result<()> {
        fs::create_dir_all(dir)?;
        // Write beside it and rename, so a crash cannot leave half a file.
        let temp = dir.join("settings.json.tmp");
        fs::write(&temp, serde_json::to_string_pretty(self)?)?;
        fs::rename(temp, dir.join("settings.json"))
    }

    /// The stored theme that the current colors started from.
    fn original(&self) -> Option<Theme> {
        self.themes().find(|t| t.name == self.theme.name)
    }

    /// Every theme, by its name.
    pub fn themes(&self) -> impl Iterator<Item = Theme> {
        presets().into_iter().chain(self.saved.iter().cloned())
    }

    /// Saves a text for `/name`, replacing one of that name.
    pub fn save_reply(&mut self, name: &str, words: &str) -> Result<(), &'static str> {
        let name = name.trim().trim_start_matches('/').to_lowercase();
        if name.is_empty() || name.contains(char::is_whitespace) {
            return Err("Use one word for the name, such as address.");
        }
        if words.trim().is_empty() {
            return Err("Type the text it stands for.");
        }
        self.replies.retain(|(n, _)| *n != name);
        self.replies.push((name, words.trim().into()));
        self.replies.sort();
        Ok(())
    }

    pub fn edited(&self) -> bool {
        self.original().is_none_or(|t| t != self.theme)
    }

    pub fn reset(&mut self) {
        self.theme = self.original().unwrap_or_else(|| Self::default().theme);
    }

    /// Saves the current colors under `name`, replacing a saved theme of that name.
    pub fn save_theme(&mut self, name: &str) -> Result<(), &'static str> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Type a name for the theme first.");
        }
        if name.chars().count() > 30 {
            return Err("Use a name of 30 letters or fewer.");
        }
        if presets().iter().any(|p| p.name.to_lowercase() == name.to_lowercase()) {
            return Err("That name belongs to a built-in theme. Pick another.");
        }
        self.theme.name = name.into();
        self.saved.retain(|t| t.name != name);
        self.saved.push(self.theme.clone());
        Ok(())
    }

    pub fn delete_theme(&mut self, name: &str) {
        self.saved.retain(|t| t.name != name);
        if self.theme.name == name {
            self.reset();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Hex;

    #[test]
    fn themes_save_reset_and_delete() {
        let mut s = Settings::default();
        assert!(!s.edited());
        s.theme.colors[0] = Hex(0x123456);
        assert!(s.edited());
        assert!(s.save_theme("  ").is_err());
        assert!(s.save_theme("dark").is_err());
        s.save_theme(" Mine ").unwrap();
        s.save_theme("Mine").unwrap();
        assert_eq!(s.saved.len(), 1);
        assert!(!s.edited());
        s.theme.colors[0] = Hex(0);
        s.reset();
        assert_eq!(s.theme.colors[0], Hex(0x123456));
        s.delete_theme("Mine");
        assert_eq!(s, Settings::default());
    }

    #[test]
    fn quick_replies_have_one_word_names() {
        let mut s = Settings::default();
        assert!(s.save_reply("my address", "x").is_err() && s.save_reply("/", "x").is_err() && s.save_reply("a", " ").is_err());
        s.save_reply(" /Address", "Street 1").unwrap();
        s.save_reply("address", "Street 2").unwrap();
        assert_eq!(s.replies, [("address".to_string(), "Street 2".to_string())]);
    }

    #[test]
    fn accounts_are_listed_added_and_removed() {
        let dir = std::env::temp_dir().join(format!("waless-list-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let add = || {
            let id = free(&dir);
            fs::create_dir_all(dir.join(format!("account-{id}"))).unwrap();
            id
        };
        assert_eq!(accounts(&dir), [0]);
        assert_eq!((add(), add(), add()), (1, 2, 3));
        retire(&dir.join("account-1"), true).unwrap();
        retire(&dir.join("account-2"), false).unwrap();
        assert_eq!(accounts(&dir), [0, 3]);
        assert!(dir.join("account-1").exists() && !dir.join("account-2").exists());
        // The first account shares its folder with the settings, so it is only hidden.
        retire(&dir, false).unwrap();
        assert_eq!(accounts(&dir), [3]);
        retire(&dir.join("account-3"), true).unwrap();
        assert_eq!(accounts(&dir), [0]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn work_elsewhere_keeps_its_account() {
        enter(7);
        let work = here(account);
        enter(0);
        assert_eq!(std::thread::spawn(|| futures::executor::block_on(work)).join().unwrap(), 7);
    }

    #[test]
    fn file_round_trips_and_broken_file_is_kept() {
        let dir = std::env::temp_dir().join(format!("waless-settings-{}", std::process::id()));
        let mut s = Settings::default();
        s.theme.colors[3] = Hex(0xabcdef);
        s.size = 120;
        s.save(&dir).unwrap();
        assert_eq!(Settings::load(&dir), s);
        fs::write(dir.join("settings.json"), "{ broken").unwrap();
        assert_eq!(Settings::load(&dir), Settings::default());
        assert_eq!(fs::read_to_string(dir.join("settings.broken.json")).unwrap(), "{ broken");
        fs::remove_dir_all(&dir).unwrap();
    }
}
