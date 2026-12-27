//! Plays a video inside the Waless window with the player that comes with Windows.
//! It draws in a small child window, so Waless itself never holds the frames.

use std::path::Path;

use windows::Win32::Foundation::{HWND, RECT, SIZE};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Error, GUID, HSTRING, Result, w};

use crate::media::{Frames, Pixels};

/// The room left for controls around the video, before scaling.
#[derive(Clone, Copy)]
pub struct Margins {
    pub top: f32,
    pub bottom: f32,
    pub side: f32,
}

pub struct Player {
    parent: HWND,
    child: HWND,
    player: Option<IMFPMediaPlayer>,
    margins: Margins,
    started: bool,
    fitted: bool,
}

pub enum Now {
    Loading,
    /// Position and length in milliseconds.
    At(u32, u32),
    Ended,
}

impl Player {
    /// `parent` is the main window. Call on the thread that owns it.
    pub fn open(parent: u64, path: &Path, margins: Margins, muted: bool) -> Result<Self> {
        let parent = HWND(parent as usize as *mut _);
        // SAFETY: the child belongs to a live window of this thread, and `Drop` ends both.
        unsafe {
            // Disabled, so clicks and keys keep going to the main window. Hidden until its size is known.
            let child = CreateWindowExW(WINDOW_EX_STYLE(0), w!("Static"), w!(""), WS_CHILD | WS_DISABLED, 0, 0, 16, 16, Some(parent), None, None, None)?;
            let mut it = Self { parent, child, player: None, margins, started: false, fitted: false };
            MFPCreateMediaPlayer(&HSTRING::from(path), true, MFP_OPTION_NONE, None, Some(child), Some(&mut it.player))?;
            it.mute(muted);
            Ok(it)
        }
    }

    pub fn now(&mut self) -> Now {
        let Some(player) = &self.player else { return Now::Loading };
        // SAFETY: plain calls on a live player; a time is stored as a 64-bit number.
        unsafe {
            let state = player.GetState().unwrap_or(MFP_MEDIAPLAYER_STATE_EMPTY);
            if state == MFP_MEDIAPLAYER_STATE_PLAYING {
                self.started = true;
            }
            if !self.started {
                return Now::Loading;
            }
            if state == MFP_MEDIAPLAYER_STATE_STOPPED {
                return Now::Ended;
            }
            let ms = |time: Result<PROPVARIANT>| time.map_or(0, |t| (t.Anonymous.Anonymous.Anonymous.uhVal / 10_000) as u32);
            let whole = GUID::zeroed(); // counts in 100 ns
            let times = (ms(player.GetPosition(&whole)), ms(player.GetDuration(&whole)));
            if !self.fitted {
                self.place();
            }
            Now::At(times.0, times.1)
        }
    }

    pub fn pause(&self, pause: bool) {
        if let Some(player) = &self.player {
            // SAFETY: a plain call on a live player.
            let _ = unsafe { if pause { player.Pause() } else { player.Play() } };
        }
    }

    pub fn mute(&self, mute: bool) {
        if let Some(player) = &self.player {
            // SAFETY: as above.
            let _ = unsafe { player.SetMute(mute) };
        }
    }

    /// Fits the video between the controls; again after every resize.
    pub fn place(&mut self) {
        let Some(player) = &self.player else { return };
        // SAFETY: both windows are alive and the out values are plain structures.
        unsafe {
            let (mut shape, mut room) = (SIZE::default(), RECT::default());
            if player.GetNativeVideoSize(None, Some(&mut shape)).is_err() || shape.cx <= 0 || shape.cy <= 0 {
                return;
            }
            let _ = GetClientRect(self.parent, &mut room);
            let scale = GetDpiForWindow(self.parent) as f32 / 96.0;
            let (x, y, width, height) = fit((shape.cx, shape.cy), (room.right, room.bottom), self.margins, scale);
            let _ = SetWindowPos(self.child, Some(HWND_TOP), x, y, width, height, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            let _ = player.UpdateVideo();
            self.fitted = true;
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        // SAFETY: the player goes first, because it draws in the child window.
        unsafe {
            if let Some(player) = self.player.take() {
                let _ = player.Shutdown();
            }
            let _ = DestroyWindow(self.child);
        }
    }
}

/// Up to `most` frames of a short silent video, made small, for playing it like a GIF.
pub fn frames(path: &Path, side: u32, most: usize) -> Vec<(Pixels, u32)> {
    let mut all = Frames::new(most);
    // SAFETY: every object is used on this thread only, and a buffer only while it is locked.
    let _ = unsafe { read_frames(path, side, &mut all, most == 1) };
    all.list
}

/// How long a video is.
pub fn seconds(path: &Path) -> Option<u32> {
    // SAFETY: the reader is used on this thread only; a length is stored as a 64-bit number.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_LITE).ok()?;
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path), None).ok()?;
        let length = reader.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION).ok()?;
        Some((length.Anonymous.Anonymous.Anonymous.uhVal / 10_000_000) as u32)
    }
}

unsafe fn read_frames(path: &Path, side: u32, all: &mut Frames, first: bool) -> Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
        let mut options = None;
        MFCreateAttributes(&mut options, 1)?;
        let options = options.ok_or_else(Error::empty)?;
        options.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path), &options)?;
        let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let want = MFCreateMediaType()?;
        want.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        want.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        reader.SetCurrentMediaType(stream, None, &want)?;
        let got = reader.GetCurrentMediaType(stream)?;
        let shape = got.GetUINT64(&MF_MT_FRAME_SIZE)?;
        let (width, height) = ((shape >> 32) as usize, shape as u32 as usize);
        // Negative when the rows are stored from the bottom up.
        let stride = got.GetUINT32(&MF_MT_DEFAULT_STRIDE).map_or(width as i32 * 4, |s| s as i32);
        let row = stride.unsigned_abs() as usize;
        if width == 0 || height == 0 || width > 4096 || height > 4096 || row < width * 4 {
            return Ok(());
        }
        let mut before = 0;
        loop {
            let (mut flags, mut time, mut sample) = (0, 0, None);
            reader.ReadSample(stream, 0, None, Some(&mut flags), Some(&mut time), Some(&mut sample))?;
            // Ten seconds are plenty for something that repeats.
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 || time > 100_000_000 {
                return Ok(());
            }
            let Some(sample): Option<IMFSample> = sample else { continue };
            let ms = sample.GetSampleDuration().map_or(40, |t| (t / 10_000) as u32).clamp(10, 1000);
            let buffer = sample.ConvertToContiguousBuffer()?;
            let (mut data, mut length) = (std::ptr::null_mut(), 0);
            buffer.Lock(&mut data, None, Some(&mut length))?;
            if length as usize >= row * height {
                let bytes = std::slice::from_raw_parts(data, row * height);
                all.push(ms, || {
                    let picture = image::RgbaImage::from_fn(width as u32, height as u32, |x, y| {
                        let y = if stride < 0 { height - 1 - y as usize } else { y as usize };
                        let at = y * row + x as usize * 4;
                        image::Rgba([bytes[at + 2], bytes[at + 1], bytes[at], 255])
                    });
                    let small = image::DynamicImage::ImageRgba8(picture).thumbnail(side, side).into_rgba8();
                    Pixels { width: small.width(), height: small.height(), rgba: small.into_raw() }
                });
            }
            buffer.Unlock()?;
            before += 1;
            if first || before > 600 {
                return Ok(());
            }
        }
    }
}

/// The largest centered place with the video's shape: x, y, width, height.
fn fit(shape: (i32, i32), room: (i32, i32), m: Margins, scale: f32) -> (i32, i32, i32, i32) {
    let width = (room.0 as f32 - 2.0 * m.side * scale).max(16.0);
    let height = (room.1 as f32 - (m.top + m.bottom) * scale).max(16.0);
    let (w, h) = (shape.0 as f32, shape.1 as f32);
    let zoom = (width / w).min(height / h);
    let (w, h) = (w * zoom, h * zoom);
    ((m.side * scale + (width - w) / 2.0) as i32, (m.top * scale + (height - h) / 2.0) as i32, w as i32, h as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_keeps_its_shape_between_the_controls() {
        let m = Margins { top: 100.0, bottom: 100.0, side: 50.0 };
        assert_eq!(fit((720, 1280), (1000, 840), m, 1.0), (320, 100, 360, 640));
        assert_eq!(fit((1920, 1080), (1060, 1000), m, 1.0), (50, 230, 960, 540));
    }
}
