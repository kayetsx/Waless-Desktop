//! The icon beside the clock, its notifications, and the Windows file picker.
//! The icon has its own thread, because Windows sends its clicks to the thread that made it.

use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

use futures::Stream;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use windows_sys::Win32::Foundation::{GlobalFree, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_NODEFAULT, SND_NOSTOP};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard, SetClipboardData};
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows_sys::Win32::UI::Controls::Dialogs::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::media::Pixels;
use crate::settings::demo;

/// An account, one of its chats, and maybe one message in it.
pub type Subject = (u32, String, Option<String>);

#[derive(Debug, Clone)]
pub enum Event {
    /// Show the window, and this chat of this account if there is one.
    Open(Option<Subject>),
    Quit,
}

const CLICKED: u32 = WM_APP + 1;
/// Sent by a second Waless before it leaves.
const SHOW: u32 = WM_APP + 2;
const MENU_OPEN: usize = 1;
const MENU_QUIT: usize = 2;

static EVENTS: OnceLock<UnboundedSender<Event>> = OnceLock::new();
static WINDOW: AtomicIsize = AtomicIsize::new(0);
/// Explorer announces with this that it restarted and lost every icon.
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
/// The chat the notification on screen is about.
static SUBJECT: Mutex<Option<Subject>> = Mutex::new(None);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Copies as many whole characters as fit, and always ends with a zero.
fn put(to: &mut [u16], s: &str) {
    to.fill(0);
    let (mut at, mut buffer) = (0, [0; 2]);
    for ch in s.chars() {
        let units = ch.encode_utf16(&mut buffer);
        if at + units.len() >= to.len() {
            break;
        }
        to[at..at + units.len()].copy_from_slice(units);
        at += units.len();
    }
}

fn class() -> Vec<u16> {
    wide(if demo() { "WalessTrayDemo" } else { "WalessTray" })
}

/// Tells one build from another. Read once at the start, before the file can be replaced.
fn build() -> &'static str {
    static BUILD: OnceLock<String> = OnceLock::new();
    BUILD.get_or_init(|| {
        let made = std::env::current_exe().and_then(|exe| exe.metadata()).and_then(|m| m.modified()).ok();
        format!("{:?}", made.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).unwrap_or_default())
    })
}

/// Shows the Waless that is already running, if there is one. A different build of it
/// is asked to quit instead, so opening a new version really opens the new version.
pub fn show_running() -> bool {
    // SAFETY: plain calls with a zero-ended name that outlives them, and a buffer of the length given.
    unsafe {
        let window = FindWindowW(class().as_ptr(), null());
        if window.is_null() {
            return false;
        }
        let mut title = [0u16; 64];
        let length = GetWindowTextW(window, title.as_mut_ptr(), title.len() as i32).max(0) as usize;
        if String::from_utf16_lossy(&title[..length]) != build() {
            PostMessageW(window, WM_COMMAND, MENU_QUIT, 0);
            // It saves its keys first, which takes up to four seconds.
            for _ in 0..80 {
                std::thread::sleep(std::time::Duration::from_millis(100));
                if FindWindowW(class().as_ptr(), null()).is_null() {
                    return false;
                }
            }
        }
        AllowSetForegroundWindow(ASFW_ANY);
        PostMessageW(window, SHOW, 0, 0) != 0
    }
}

/// Puts the icon beside the clock. Called once.
pub fn events() -> impl Stream<Item = Event> {
    let (tx, rx) = unbounded();
    if EVENTS.set(tx).is_ok() {
        std::thread::spawn(run);
    }
    rx
}

pub fn ready() -> bool {
    WINDOW.load(Ordering::Acquire) != 0
}

fn run() {
    // SAFETY: the window is made, used and pumped on this thread; every pointer outlives its call.
    unsafe {
        let (name, instance) = (class(), GetModuleHandleW(null()));
        TASKBAR_CREATED.store(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()), Ordering::Relaxed);
        let kind = WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: instance, lpszClassName: name.as_ptr(), ..std::mem::zeroed() };
        RegisterClassW(&kind);
        let window = CreateWindowExW(0, name.as_ptr(), wide(build()).as_ptr(), 0, 0, 0, 0, 0, null_mut(), null_mut(), instance, null());
        if window.is_null() || !add(window) {
            return; // without an icon, closing the window simply quits
        }
        WINDOW.store(window as isize, Ordering::Release);
        let mut message = std::mem::zeroed();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&message);
        }
    }
}

fn data(window: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: window, uID: 1, ..Default::default() }
}

fn add(window: HWND) -> bool {
    const SIDE: u32 = 32;
    // Windows wants blue first.
    let pixels: Vec<u8> = crate::logo::logo(SIDE).chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect();
    let mask = [0u8; (SIDE * SIDE / 8) as usize];
    let mut icon = data(window);
    icon.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    icon.uCallbackMessage = CLICKED;
    put(&mut icon.szTip, "Waless");
    // SAFETY: both buffers hold SIDE x SIDE pixels at the depth given.
    unsafe {
        icon.hIcon = CreateIcon(null_mut(), SIDE as i32, SIDE as i32, 1, 32, mask.as_ptr(), pixels.as_ptr());
        Shell_NotifyIconW(NIM_ADD, &icon) != 0
    }
}

/// Takes the icon away at once; otherwise it stays until the pointer passes over it.
pub fn remove() {
    let window = WINDOW.swap(0, Ordering::AcqRel) as HWND;
    if !window.is_null() {
        // SAFETY: `data` is a complete structure for our own icon.
        unsafe { Shell_NotifyIconW(NIM_DELETE, &data(window)) };
    }
}

/// The sound Windows has for chat messages. Played here, because Windows stays silent
/// along with the notification when those are turned off for the whole PC.
fn chime() -> bool {
    // SAFETY: the name is zero-ended, and Windows looks it up before the call returns.
    unsafe { PlaySoundW(wide("Notification.IM").as_ptr(), null_mut(), SND_ALIAS | SND_ASYNC | SND_NODEFAULT | SND_NOSTOP) != 0 }
}

pub fn notify(title: &str, body: &str, chat: Option<Subject>) {
    let window = WINDOW.load(Ordering::Acquire) as HWND;
    if window.is_null() {
        return;
    }
    if chat.is_some() {
        chime();
    }
    *SUBJECT.lock().unwrap_or_else(|e| e.into_inner()) = chat;
    let mut note = data(window);
    note.uFlags = NIF_INFO;
    note.dwInfoFlags = NIIF_NOSOUND | NIIF_RESPECT_QUIET_TIME;
    put(&mut note.szInfoTitle, title);
    // An empty text would remove the notification instead.
    put(&mut note.szInfo, if body.trim().is_empty() { "New message" } else { body });
    // SAFETY: as in `remove`.
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &note) };
}

fn tell(event: Event) {
    if let Some(events) = EVENTS.get() {
        let _ = events.unbounded_send(event);
    }
}

unsafe extern "system" fn on_message(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        CLICKED => match l as u32 {
            WM_LBUTTONUP => tell(Event::Open(None)),
            NIN_BALLOONUSERCLICK => tell(Event::Open(SUBJECT.lock().unwrap_or_else(|e| e.into_inner()).clone())),
            WM_RBUTTONUP => unsafe { menu(window) },
            _ => {}
        },
        SHOW => tell(Event::Open(None)),
        WM_COMMAND => match w & 0xffff {
            MENU_OPEN => tell(Event::Open(None)),
            MENU_QUIT => tell(Event::Quit),
            _ => {}
        },
        m if m != 0 && m == TASKBAR_CREATED.load(Ordering::Relaxed) => {
            add(window);
        }
        _ => return unsafe { DefWindowProcW(window, message, w, l) },
    }
    0
}

/// SAFETY: call on the thread that owns `window`.
unsafe fn menu(window: HWND) {
    unsafe {
        let menu = CreatePopupMenu();
        AppendMenuW(menu, MF_STRING, MENU_OPEN, wide("Open Waless").as_ptr());
        AppendMenuW(menu, MF_STRING, MENU_QUIT, wide("Quit").as_ptr());
        let mut at = POINT { x: 0, y: 0 };
        GetCursorPos(&mut at);
        // Without this the menu stays when clicking elsewhere.
        SetForegroundWindow(window);
        TrackPopupMenu(menu, TPM_RIGHTBUTTON, at.x, at.y, 0, window, null());
        DestroyMenu(menu);
    }
}

/// Opens a web address in the browser. `explorer` drops addresses with = in them and cuts others at a comma.
pub fn browse(url: &str) -> bool {
    // SAFETY: both texts are zero-ended and live until the call returns.
    unsafe { ShellExecuteW(null_mut(), wide("open").as_ptr(), wide(url).as_ptr(), null(), null(), SW_SHOWNORMAL) as isize > 32 }
}

/// Asks where to save a file. Blocks until the dialog closes.
pub fn pick_place(name: &str, ending: &str) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let filter = wide(&format!("{}\0*.{ending}\0", ending.to_uppercase()));
    let ending = wide(ending);
    let mut file = wide(name);
    file.resize(4096, 0);
    let mut ask = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: filter.as_ptr(),
        lpstrDefExt: ending.as_ptr(),
        lpstrFile: file.as_mut_ptr(),
        nMaxFile: file.len() as u32,
        Flags: OFN_EXPLORER | OFN_OVERWRITEPROMPT | OFN_NOCHANGEDIR | OFN_HIDEREADONLY | OFN_PATHMUSTEXIST,
        ..Default::default()
    };
    // SAFETY: the buffers above live until the call returns, and nMaxFile is the real length.
    if unsafe { GetSaveFileNameW(&mut ask) } == 0 {
        return None;
    }
    let end = file.iter().position(|&c| c == 0)?;
    Some(std::ffi::OsString::from_wide(&file[..end]).into())
}

/// A picture as Windows keeps it on the clipboard: a header, then rows from the bottom up.
fn bitmap(p: &Pixels) -> Vec<u8> {
    let mut out = Vec::with_capacity(40 + p.rgba.len());
    out.extend(40u32.to_le_bytes());
    out.extend(p.width.to_le_bytes());
    out.extend(p.height.to_le_bytes());
    out.extend([1, 0, 32, 0]); // one plane, 32 bits
    out.extend([0; 24]);
    for row in p.rgba.chunks_exact(p.width as usize * 4).rev() {
        out.extend(row.chunks_exact(4).flat_map(|c| [c[2], c[1], c[0], 255]));
    }
    out
}

pub enum Pasted {
    Files(Vec<PathBuf>),
    /// A picture as `bitmap` makes them.
    Picture(Vec<u8>),
}

/// Files or a picture from the clipboard. Nothing when it has words, which the text box pastes itself.
pub fn pasted() -> Option<Pasted> {
    use std::os::windows::ffi::OsStringExt;
    const CF_DIB: u32 = 8;
    const CF_UNICODETEXT: u32 = 13;
    const CF_HDROP: u32 = 15;
    // The text box may be reading it at the same moment.
    // SAFETY: a plain call.
    if !(0..20).any(|_| unsafe { OpenClipboard(null_mut()) } != 0 || { std::thread::sleep(std::time::Duration::from_millis(15)); false }) {
        return None;
    }
    // SAFETY: the clipboard is open, so its data stays alive until it is closed; lengths come from Windows.
    unsafe {
        let files = GetClipboardData(CF_HDROP);
        let mut found = None;
        if !files.is_null() {
            let count = DragQueryFileW(files, u32::MAX, null_mut(), 0);
            let name = |i| {
                let mut name = vec![0u16; DragQueryFileW(files, i, null_mut(), 0) as usize + 1];
                let length = DragQueryFileW(files, i, name.as_mut_ptr(), name.len() as u32);
                PathBuf::from(std::ffi::OsString::from_wide(&name[..length as usize]))
            };
            found = Some(Pasted::Files((0..count).map(name).collect()));
        } else if IsClipboardFormatAvailable(CF_UNICODETEXT) == 0 {
            let memory = GetClipboardData(CF_DIB);
            let data = if memory.is_null() { null_mut() } else { GlobalLock(memory) };
            if !data.is_null() {
                found = Some(Pasted::Picture(std::slice::from_raw_parts(data.cast::<u8>(), GlobalSize(memory)).to_vec()));
                GlobalUnlock(memory);
            }
        }
        CloseClipboard();
        found
    }
}

/// Puts a picture on the clipboard.
pub fn copy_picture(p: &Pixels) -> bool {
    const CF_DIB: u32 = 8;
    let data = bitmap(p);
    // SAFETY: the memory is ours until the clipboard takes it, and is freed here if it does not.
    unsafe {
        if OpenClipboard(null_mut()) == 0 {
            return false;
        }
        EmptyClipboard();
        let memory = GlobalAlloc(GMEM_MOVEABLE, data.len());
        let place = if memory.is_null() { null_mut() } else { GlobalLock(memory) };
        let mut done = false;
        if !place.is_null() {
            std::ptr::copy_nonoverlapping(data.as_ptr(), place.cast(), data.len());
            GlobalUnlock(memory);
            done = !SetClipboardData(CF_DIB, memory).is_null();
        }
        if !done && !memory.is_null() {
            GlobalFree(memory);
        }
        CloseClipboard();
        done
    }
}

/// What a file picker shows, and its title.
pub const PHOTO: (&str, &str) = ("Photos\0*.jpg;*.jpeg;*.png;*.webp;*.bmp\0", "Choose a photo");
pub const MEDIA: (&str, &str) = ("Photos and videos\0*.jpg;*.jpeg;*.png;*.webp;*.bmp;*.mp4\0", "Choose a photo or video");
pub const AUDIO: (&str, &str) = ("Audio\0*.mp3;*.m4a;*.aac;*.amr;*.ogg;*.opus\0", "Choose an audio file");
pub const ANY: (&str, &str) = ("All files\0*.*\0", "Choose a document");

/// Says something in a small Windows dialog and waits until it is closed.
pub fn alarm(words: &str) {
    // SAFETY: both texts are zero-ended and live until the call returns.
    unsafe { MessageBoxW(null_mut(), wide(words).as_ptr(), wide("Waless").as_ptr(), MB_OK | MB_ICONERROR) };
}

/// Opens the Camera app of Windows and waits for the first photo or video it saves.
pub fn camera() -> Option<PathBuf> {
    let mut place = null_mut();
    // SAFETY: Windows fills in a zero-ended text, which is read before it is given back.
    let folder = unsafe {
        if SHGetKnownFolderPath(&FOLDERID_CameraRoll, 0, null_mut(), &mut place) != 0 {
            return None;
        }
        let text = windows::core::PCWSTR(place).to_hstring();
        windows::Win32::System::Com::CoTaskMemFree(Some(place.cast()));
        PathBuf::from(text.to_os_string())
    };
    let shots = || -> Vec<PathBuf> {
        let files = std::fs::read_dir(&folder).into_iter().flatten().flatten().map(|f| f.path());
        files.filter(|f| f.extension().is_some_and(|e| ["jpg", "jpeg", "mp4"].iter().any(|known| e.eq_ignore_ascii_case(known)))).collect()
    };
    // Asked again, for this chat or another: only the last one gets the photo.
    static TURN: AtomicU32 = AtomicU32::new(0);
    let turn = TURN.fetch_add(1, Ordering::Relaxed) + 1;
    let before = shots();
    std::process::Command::new("explorer").arg("microsoft.windows.camera:").spawn().ok()?;
    // shortcut: only the first one within ten minutes, take several when someone asks.
    for _ in 0..1200 {
        std::thread::sleep(std::time::Duration::from_millis(500));
        if TURN.load(Ordering::Relaxed) != turn {
            return None;
        }
        let Some(new) = shots().into_iter().find(|f| !before.contains(f)) else { continue };
        // The Camera app keeps a video open until it is complete.
        let whole = std::fs::metadata(&new).is_ok_and(|m| m.len() > 0) && std::fs::OpenOptions::new().append(true).open(&new).is_ok();
        if whole {
            return Some(new);
        }
    }
    None
}

/// Asks for a photo. Blocks until the picker closes.
pub fn pick((filter, title): (&str, &str)) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let (filter, title) = (wide(filter), wide(title));
    let mut file = vec![0u16; 4096];
    let mut ask = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: filter.as_ptr(),
        lpstrTitle: title.as_ptr(),
        lpstrFile: file.as_mut_ptr(),
        nMaxFile: file.len() as u32,
        Flags: OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR | OFN_HIDEREADONLY,
        ..Default::default()
    };
    // SAFETY: the buffers above live until the call returns, and nMaxFile is the real length.
    if unsafe { GetOpenFileNameW(&mut ask) } == 0 {
        return None;
    }
    let end = file.iter().position(|&c| c == 0)?;
    Some(std::ffi::OsString::from_wide(&file[..end]).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copied_pictures_start_at_the_bottom_in_windows_colors() {
        let b = bitmap(&Pixels { width: 1, height: 2, rgba: vec![1, 2, 3, 255, 4, 5, 6, 255] });
        assert_eq!((b.len(), &b[40..]), (48, &[6, 5, 4, 255, 3, 2, 1, 255][..]));
        let back = crate::media::decode(&crate::media::from_clipboard(&b).unwrap(), 10).unwrap();
        assert_eq!((back.width, back.height, back.rgba), (1, 2, vec![1, 2, 3, 255, 4, 5, 6, 255]));
    }

    #[test]
    fn long_text_is_cut_between_characters() {
        let mut to = [9u16; 4];
        put(&mut to, "ab👋");
        assert_eq!(to, [97, 98, 0, 0]);
        put(&mut to, "a👋b");
        assert_eq!(String::from_utf16(&to[..3]).unwrap(), "a👋");
        assert_eq!(to[3], 0);
    }

    #[test]
    fn logo_has_clear_corners_and_a_solid_middle() {
        let pixels = crate::logo::logo(32);
        assert_eq!((pixels.len(), pixels[3], pixels[(16 * 32 + 3) * 4 + 3]), (4096, 0, 255));
    }
}
