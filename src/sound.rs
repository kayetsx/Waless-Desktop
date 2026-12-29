//! The sound of a new message: the one Windows has for chats, or a file I chose.
//! Played here, because Windows stays silent along with its notifications when those are
//! turned off for the whole PC.

use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};

use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_NODEFAULT, SND_SYNC};
use windows_sys::Win32::Media::Multimedia::mciSendStringW;

use crate::settings::root;
use crate::tray::wide;

/// What the player that comes with Windows can open without anything extra installed.
const ENDINGS: [&str; 3] = ["mp3", "wav", "wma"];
/// A whole song would be too much for a message.
const LONGEST: u32 = 10_000;

/// Where the copy of a sound with this name is kept.
fn place(name: &str, dir: &Path) -> Option<PathBuf> {
    let ending = Path::new(name).extension()?.to_str()?.to_lowercase();
    ENDINGS.contains(&ending.as_str()).then(|| dir.join(format!("sound.{ending}")))
}

/// Copies a sound, so it still plays when the original is moved or deleted. Returns its name.
pub fn keep(file: &Path, dir: &Path) -> Result<String, &'static str> {
    const UNREADABLE: &str = "Could not copy that file. Try again in a moment.";
    let name = file.file_name().ok_or(UNREADABLE)?.to_string_lossy().into_owned();
    let to = place(&name, dir).ok_or("Choose an MP3, WAV or WMA file.")?;
    if std::fs::metadata(file).map_err(|_| UNREADABLE)?.len() > 20 << 20 {
        return Err("Choose a sound smaller than 20 MB.");
    }
    // Tried first, so a broken file does not replace a sound that works.
    let new = to.with_file_name(format!("new-{}", to.file_name().unwrap_or_default().to_string_lossy()));
    std::fs::copy(file, &new).map_err(|_| UNREADABLE)?;
    let done = if Song::open(&new, "try").is_none() {
        Err("Windows cannot play that file. Try another MP3 or WAV.")
    } else {
        std::fs::rename(&new, &to).map_err(|_| UNREADABLE)
    };
    if done.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    done.map(|()| name)
}

/// Plays the sound with this name; the one of Windows when it is empty or does not play.
/// Does nothing while one is playing, so many messages at once make one sound.
pub fn play(name: &str) {
    static PLAYING: AtomicBool = AtomicBool::new(false);
    if PLAYING.swap(true, Ordering::AcqRel) {
        return;
    }
    let file = place(name, &root());
    std::thread::spawn(move || {
        let played = file.and_then(|file| Song::open(&file, "message")).is_some_and(|song| song.play());
        if !played {
            // SAFETY: the name is zero-ended and lives until the call returns.
            unsafe { PlaySoundW(wide("Notification.IM").as_ptr(), null_mut(), SND_ALIAS | SND_SYNC | SND_NODEFAULT) };
        }
        PLAYING.store(false, Ordering::Release);
    });
}

/// Gives the Windows player an order. Returns its answer.
fn tell(order: &str) -> Option<String> {
    let mut answer = [0u16; 64];
    // SAFETY: the order is zero-ended, and the length is that of the buffer.
    let failed = unsafe { mciSendStringW(wide(order).as_ptr(), answer.as_mut_ptr(), answer.len() as u32, null_mut()) };
    let end = answer.iter().position(|&c| c == 0).unwrap_or(answer.len());
    (failed == 0).then(|| String::from_utf16_lossy(&answer[..end]))
}

/// An opened sound. It belongs to the thread that opened it.
struct Song {
    alias: &'static str,
    /// In milliseconds.
    length: u32,
}

impl Song {
    fn open(file: &Path, alias: &'static str) -> Option<Self> {
        tell(&format!("open \"{}\" type mpegvideo alias {alias}", file.display()))?;
        let mut song = Self { alias, length: 0 };
        tell(&format!("set {alias} time format milliseconds"))?;
        song.length = tell(&format!("status {alias} length"))?.parse().ok()?;
        (song.length > 0).then_some(song)
    }

    /// Returns when it has ended.
    fn play(&self) -> bool {
        tell(&format!("play {} from 0 to {} wait", self.alias, self.length.min(LONGEST))).is_some()
    }
}

impl Drop for Song {
    fn drop(&mut self) {
        tell(&format!("close {}", self.alias));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chosen_sound_is_copied_only_if_it_plays() {
        let dir = std::env::temp_dir().join(format!("waless-sound-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Half a second of silence.
        let mut wav = b"RIFF".to_vec();
        wav.extend(4036u32.to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend([1, 0, 1, 0]);
        wav.extend(8000u32.to_le_bytes());
        wav.extend(8000u32.to_le_bytes());
        wav.extend([1, 0, 8, 0]);
        wav.extend(b"data");
        wav.extend(4000u32.to_le_bytes());
        wav.resize(wav.len() + 4000, 128);
        let (good, bad, other) = (dir.join("My ding.WAV"), dir.join("broken.wav"), dir.join("ding.ogg"));
        std::fs::write(&good, &wav).unwrap();
        std::fs::write(&bad, "not a sound").unwrap();
        std::fs::write(&other, "x").unwrap();
        assert_eq!(keep(&good, &dir).as_deref(), Ok("My ding.WAV"));
        assert!(keep(&bad, &dir).is_err() && keep(&other, &dir).is_err());
        let kept = place("My ding.WAV", &dir).unwrap();
        assert_eq!(std::fs::read(&kept).unwrap(), wav, "a broken file does not replace a good one");
        assert!(!dir.join("new-sound.wav").exists());
        assert_eq!(Song::open(&kept, "test").unwrap().length, 500);
        assert_eq!(place("", &dir), None);
        let _ = std::fs::remove_dir_all(dir);
    }
}
