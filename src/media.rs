//! Profile photos, pictures and stickers: where they are kept, and decoding them for the window.

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use crate::settings::{data_dir, root};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Pic {
    Avatar(String),
    Media { chat: String, id: String },
    /// A sticker from my collection, by the hash of its file.
    Sticker(String),
    /// Opened in the PC's own video player.
    Video { chat: String, id: String },
    /// The same file, played inside its bubble as a GIF.
    Loop { chat: String, id: String },
    /// A document or sound, opened in the program Windows uses for it.
    File { chat: String, id: String },
    /// A preview in the GIF tab.
    Gif { id: String, url: String },
}

/// Previews from GIPHY; emptied at every start.
pub fn gifs_dir() -> PathBuf {
    root().join("gifs")
}

/// Frames in a row, each with how long it shows in ms. Long ones lose every other frame, so
/// one sticker cannot take much memory.
pub struct Frames {
    pub list: Vec<(Pixels, u32)>,
    most: usize,
    every: usize,
    seen: usize,
}

impl Frames {
    pub fn new(most: usize) -> Self {
        Self { list: Vec::new(), most, every: 1, seen: 0 }
    }

    pub fn push(&mut self, ms: u32, picture: impl FnOnce() -> Pixels) {
        if self.seen.is_multiple_of(self.every) {
            if self.list.len() == self.most {
                let mut i = 0;
                self.list.retain(|_| { i += 1; i % 2 == 1 });
                self.list.iter_mut().for_each(|frame| frame.1 *= 2);
                self.every *= 2;
            }
            if self.seen.is_multiple_of(self.every) {
                self.list.push((picture(), 0));
            }
        }
        if let Some(last) = self.list.last_mut() {
            last.1 += ms;
        }
        self.seen += 1;
    }
}

pub const MOST: usize = 48;

/// The frames of a moving WebP picture; none for any other file.
pub fn frames(bytes: &[u8], side: u32) -> Vec<(Pixels, u32)> {
    use image::AnimationDecoder;
    let mut all = Frames::new(MOST);
    let Ok(mut decoder) = image::codecs::webp::WebPDecoder::new(std::io::Cursor::new(bytes)) else { return all.list };
    let (width, height) = image::ImageDecoder::dimensions(&decoder);
    if !decoder.has_animation() || width > 2000 || height > 2000 {
        return all.list;
    }
    let _ = decoder.set_background_color(image::Rgba([0; 4]));
    for frame in decoder.into_frames().take(600).map_while(Result::ok) {
        let (ms, part) = frame.delay().numer_denom_ms();
        all.push((ms / part.max(1)).max(20), || {
            let small = image::DynamicImage::ImageRgba8(frame.into_buffer()).thumbnail(side, side).into_rgba8();
            Pixels { width: small.width(), height: small.height(), rgba: small.into_raw() }
        });
    }
    all.list
}

pub enum Cached {
    Yes,
    /// Asked before: this person or message has no picture for us.
    Nothing,
    No,
}

/// Ids come from other people, so nothing but letters and digits reaches the disk.
fn safe(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).take(80).collect()
}

/// Where a document or sound is kept. `ending` is one of `TYPES`, never the sender's own.
pub fn file_path(chat: &str, id: &str, ending: &str) -> PathBuf {
    data_dir().join("media").join(format!("{}-{}-file.{ending}", safe(chat), safe(id)))
}

impl Pic {
    pub fn path(&self) -> PathBuf {
        match self {
            Pic::Avatar(jid) => data_dir().join("avatars").join(format!("{}.img", safe(jid))),
            Pic::Media { chat, id } => data_dir().join("media").join(format!("{}-{}.img", safe(chat), safe(id))),
            Pic::Sticker(hash) => data_dir().join("media").join(format!("sticker-{}.img", safe(hash))),
            Pic::File { chat, id } => {
                let at = |ending: &str| file_path(chat, id, ending);
                TYPES.iter().map(|(ending, _)| at(ending)).find(|path| path.exists()).unwrap_or_else(|| at("none"))
            }
            Pic::Gif { id, .. } => gifs_dir().join(format!("{}.img", safe(id))),
            Pic::Video { chat, id } | Pic::Loop { chat, id } => data_dir().join("media").join(format!("{}-{}.mp4", safe(chat), safe(id))),
        }
    }

    pub fn cached(&self) -> Cached {
        let Ok(file) = fs::metadata(self.path()) else { return Cached::No };
        let age = file.modified().ok().and_then(|t| t.elapsed().ok()).unwrap_or_default();
        let days = |n: u64| Duration::from_secs(n * 86_400);
        match self {
            Pic::Avatar(_) if age > days(7) => Cached::No,
            _ if file.len() == 0 && age > days(1) => Cached::No,
            _ if file.len() == 0 => Cached::Nothing,
            _ => Cached::Yes,
        }
    }

    /// Stores the bytes; empty means "there is no picture".
    pub fn store(&self, bytes: &[u8]) -> std::io::Result<()> {
        let path = self.path();
        fs::create_dir_all(path.parent().expect("always inside a folder"))?;
        let temp = path.with_extension("tmp");
        fs::write(&temp, bytes)?;
        fs::rename(temp, path)
    }
}

#[derive(Debug, Clone)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

fn open(bytes: &[u8]) -> Option<image::DynamicImage> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    // A small file can claim to be enormous.
    limits.max_image_width = Some(12_000);
    limits.max_image_height = Some(12_000);
    limits.max_alloc = Some(200 << 20);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    if image::ImageDecoder::total_bytes(&decoder) > 200 << 20 {
        return None;
    }
    // Phones store the turn beside the pixels.
    let turn = image::ImageDecoder::orientation(&mut decoder);
    let mut picture = image::DynamicImage::from_decoder(decoder).ok()?;
    if let Ok(turn) = turn {
        picture.apply_orientation(turn);
    }
    Some(picture)
}

/// Rounds the corners. They are part of the picture because the CPU renderer cannot round.
fn round(picture: &mut image::RgbaImage, radius: f32) {
    let (width, height) = picture.dimensions();
    for (x, y, pixel) in picture.enumerate_pixels_mut() {
        // Distance past the corner circle's center; zero along the straight edges.
        let past = |v: u32, side: u32| {
            let v = v as f32 + 0.5;
            (radius - v).max(v - (side as f32 - radius)).max(0.0)
        };
        let inside = (radius - past(x, width).hypot(past(y, height)) + 0.5).clamp(0.0, 1.0);
        pixel[3] = (f32::from(pixel[3]) * inside) as u8;
    }
}

/// A photo for its bubble: up to 320 wide, tall ones cut to their middle like on the phone.
/// The whole photo opens with a click.
pub fn decode_photo(bytes: &[u8]) -> Option<Pixels> {
    let picture = open(bytes)?;
    let (w, h) = (picture.width() as f32, picture.height() as f32);
    let width = if h > w { 250.0_f32 } else { 320.0 }.min(w).max(1.0);
    let height = (width * h / w).clamp(1.0, 340.0);
    let mut small = picture.resize_to_fill(width as u32, height as u32, image::imageops::FilterType::Triangle).into_rgba8();
    round(&mut small, 9.0);
    Some(Pixels { width: small.width(), height: small.height(), rgba: small.into_raw() })
}

/// The usual ending for a picture file.
pub fn ending(bytes: &[u8]) -> &'static str {
    image::guess_format(bytes).ok().and_then(|f| f.extensions_str().first().copied()).unwrap_or("jpg")
}

/// A profile photo: a square with rounded corners.
pub fn decode_avatar(bytes: &[u8]) -> Option<Pixels> {
    const SIDE: u32 = 112;
    const ROUND: f32 = 30.0;
    let mut face = open(bytes)?.resize_to_fill(SIDE, SIDE, image::imageops::FilterType::Triangle).into_rgba8();
    round(&mut face, ROUND);
    Some(Pixels { width: SIDE, height: SIDE, rgba: face.into_raw() })
}

/// The tiny JPEG that travels inside a message.
pub fn thumbnail(p: Pixels) -> Option<Vec<u8>> {
    let small = image::DynamicImage::ImageRgba8(image::RgbaImage::from_raw(p.width, p.height, p.rgba)?).thumbnail(100, 100).into_rgb8();
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 60).encode_image(&small).ok()?;
    Some(out)
}

/// A picture as the clipboard keeps it, as a PNG file.
pub fn from_clipboard(bytes: &[u8]) -> Option<Vec<u8>> {
    let decoder = image::codecs::bmp::BmpDecoder::new_without_file_header(std::io::Cursor::new(bytes)).ok()?;
    let mut out = Vec::new();
    image::DynamicImage::from_decoder(decoder).ok()?.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).ok()?;
    Some(out)
}

/// A file to send. A `plain` one goes as a document, whatever is in it.
#[derive(Debug, Clone, PartialEq)]
pub struct File {
    pub path: PathBuf,
    pub plain: bool,
}

fn file_ending(file: &std::path::Path) -> String {
    file.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase()
}

/// Sound that phones play.
pub fn is_audio(file: &std::path::Path) -> bool {
    file_type(file).starts_with("audio/")
}

/// Files that are safe to open, and what phones call them. Programs and scripts are left out on purpose.
const TYPES: [(&str, &str); 20] = [
    ("pdf", "application/pdf"),
    ("doc", "application/msword"),
    ("docx", "application/vnd.openxmlformats-officedocument.wordprocessingml.document"),
    ("xls", "application/vnd.ms-excel"),
    ("xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"),
    ("ppt", "application/vnd.ms-powerpoint"),
    ("pptx", "application/vnd.openxmlformats-officedocument.presentationml.presentation"),
    ("txt", "text/plain"),
    ("csv", "text/csv"),
    ("zip", "application/zip"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("png", "image/png"),
    ("webp", "image/webp"),
    ("mp4", "video/mp4"),
    ("mp3", "audio/mpeg"),
    ("m4a", "audio/mp4"),
    ("aac", "audio/aac"),
    ("amr", "audio/amr"),
    ("ogg", "audio/ogg; codecs=opus"),
];

/// What kind of file this is, in the words phones use to choose the app that opens it.
pub fn file_type(file: &std::path::Path) -> &'static str {
    let ending = file_ending(file);
    match ending.as_str() {
        "opus" => "audio/ogg; codecs=opus",
        "apk" => "application/vnd.android.package-archive",
        _ => TYPES.iter().find(|(known, _)| *known == ending).map_or("application/octet-stream", |(_, kind)| kind),
    }
}

/// The ending to keep a received file under, or nothing when Waless should not open it.
pub fn known_ending(name: Option<&str>, kind: Option<&str>) -> Option<&'static str> {
    let ending = name.map(|name| file_ending(name.as_ref())).unwrap_or_default();
    if !ending.is_empty() {
        return TYPES.iter().find(|(known, _)| *known == ending).map(|(known, _)| *known);
    }
    let short = |kind: &str| kind.split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
    let kind = short(kind?);
    TYPES.iter().find(|(_, known)| short(known) == kind).map(|(known, _)| *known)
}

/// Marks a file as Windows marks downloads, so that Office opens it read-only and programs inside a ZIP are checked.
pub fn from_internet(file: &std::path::Path) -> std::io::Result<()> {
    let mut mark = file.as_os_str().to_owned();
    mark.push(":Zone.Identifier");
    fs::write(mark, "[ZoneTransfer]\r\nZoneId=3\r\n")
}

/// A name for saving a file: the sender's own without its ending and without signs Windows does not take.
pub fn plain_name(name: &str) -> Option<String> {
    let name = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let clean: String = name.chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '_' } else { c }).take(120).collect();
    Some(clean.trim().trim_end_matches('.').to_string()).filter(|name| !name.is_empty())
}

/// Videos that phones play without changing them first.
pub fn is_video(file: &std::path::Path) -> bool {
    file_ending(file) == "mp4"
}

/// A photo ready to send. Encoding it again also leaves out hidden data such as the location.
pub struct Photo {
    pub jpeg: Vec<u8>,
    pub thumbnail: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

pub fn prepare(bytes: &[u8]) -> Option<Photo> {
    let mut picture = open(bytes)?;
    if picture.width() > 1600 || picture.height() > 1600 {
        picture = picture.resize(1600, 1600, image::imageops::FilterType::Triangle);
    }
    // See-through parts become white; JPEG would make them black.
    let mut flat = image::RgbaImage::from_pixel(picture.width(), picture.height(), image::Rgba([255; 4]));
    image::imageops::overlay(&mut flat, &picture.into_rgba8(), 0, 0);
    let flat = image::DynamicImage::ImageRgba8(flat).into_rgb8();
    let jpeg = |picture: &image::RgbImage, quality| {
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality).encode_image(picture).ok()?;
        Some(out)
    };
    let small = image::DynamicImage::ImageRgb8(flat.clone()).thumbnail(100, 100).into_rgb8();
    Some(Photo { jpeg: jpeg(&flat, 85)?, thumbnail: jpeg(&small, 60)?, width: flat.width(), height: flat.height() })
}

/// Makes a sticker from any picture: 512 pixels square, see-through where the picture ends.
pub fn sticker(bytes: &[u8]) -> Option<Vec<u8>> {
    let picture = open(bytes)?.resize(512, 512, image::imageops::FilterType::Triangle).into_rgba8();
    let mut square = image::RgbaImage::new(512, 512);
    let (x, y) = ((512 - picture.width()) / 2, (512 - picture.height()) / 2);
    image::imageops::overlay(&mut square, &picture, x.into(), y.into());
    let mut webp = Vec::new();
    square.write_to(&mut std::io::Cursor::new(&mut webp), image::ImageFormat::WebP).ok()?;
    Some(webp)
}

/// The emoji and names that sticker makers write inside the file.
pub fn sticker_tags(file: &[u8]) -> Option<String> {
    const START: &[u8] = b"{\"sticker-pack-id\"";
    let at = file.windows(START.len()).position(|w| w == START)?;
    let about: serde_json::Value = serde_json::Deserializer::from_slice(&file[at..]).into_iter().next()?.ok()?;
    let mut words: Vec<&str> = ["sticker-pack-name", "sticker-pack-publisher", "accessibility-text"].iter().filter_map(|k| about[k].as_str()).collect();
    words.extend(about["emojis"].as_array().into_iter().flatten().filter_map(|e| e.as_str()));
    Some(words.join(" ").chars().take(300).collect())
}

/// Decodes a picture no larger than `side`, so memory follows what is on screen.
pub fn decode(bytes: &[u8], side: u32) -> Option<Pixels> {
    let picture = open(bytes)?;
    let picture = if picture.width() > side || picture.height() > side { picture.thumbnail(side, side) } else { picture };
    let rgba = picture.into_rgba8();
    Some(Pixels { width: rgba.width(), height: rgba.height(), rgba: rgba.into_raw() })
}

/// Plain color blends standing in for photos in `--demo`.
pub fn fill_demo() -> std::io::Result<()> {
    let media = |chat: &str, id: &str| Pic::Media { chat: chat.into(), id: id.into() };
    let pics = [
        (Pic::Avatar("1@g.us".into()), [240, 140, 60]),
        (Pic::Avatar("101@s.whatsapp.net".into()), [40, 160, 180]),
        (media("1@g.us", "998"), [220, 90, 160]),
        (media("1@g.us", "996"), [90, 130, 240]),
        (media(crate::store::STATUS, "s0"), [60, 170, 120]),
    ];
    for (pic, [r, g, b]) in pics {
        let blend = image::RgbImage::from_fn(300, 200, |x, y| image::Rgb([r, g / 2 + (x / 3) as u8, b / 2 + (y / 2) as u8]));
        let mut png = Vec::new();
        blend.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).map_err(std::io::Error::other)?;
        pic.store(&png)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_file_keeps_its_name_and_its_mark() {
        assert_eq!(plain_name("Invoice March.pdf").as_deref(), Some("Invoice March"));
        assert_eq!(plain_name("..\\a/b:c?.pdf").as_deref(), Some(".._a_b_c_"));
        assert_eq!((plain_name(" .pdf"), plain_name("")), (None, None));
        let at = |name: &str| std::env::temp_dir().join(format!("waless-mark-{}-{name}", std::process::id()));
        let (tmp, file, saved) = (at("a.tmp"), at("a.pdf"), at("b.pdf"));
        fs::write(&tmp, "x").unwrap();
        from_internet(&tmp).unwrap();
        fs::rename(&tmp, &file).unwrap();
        fs::copy(&file, &saved).unwrap();
        for path in [&file, &saved] {
            assert!(fs::read_to_string(format!("{}:Zone.Identifier", path.display())).unwrap().contains("ZoneId=3"));
            fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn names_from_other_people_cannot_leave_the_folder() {
        let pic = Pic::Media { chat: "../../a".into(), id: "..\\C:\\x".into() };
        assert_eq!(pic.path().parent().unwrap(), data_dir().join("media"));
        assert_eq!(pic.path().file_name().unwrap(), "______a-___C__x.img");
        // Windows opens this one by its ending, so the sender must not choose it.
        let video = Pic::Video { chat: "a".into(), id: "x.exe".into() };
        assert_eq!(video.path().file_name().unwrap(), "a-x_exe.mp4");
    }

    #[test]
    fn files_are_known_by_their_ending() {
        let kind = |name: &str| (file_type(name.as_ref()), is_audio(name.as_ref()), is_video(name.as_ref()));
        assert_eq!(kind("a.PDF"), ("application/pdf", false, false));
        assert_eq!(kind("a.b.Mp3"), ("audio/mpeg", true, false));
        assert_eq!(kind("a.MP4"), ("video/mp4", false, true));
        assert_eq!(kind("a"), ("application/octet-stream", false, false));
        assert_eq!(known_ending(Some("Bill.PDF"), None), Some("pdf"));
        assert_eq!(known_ending(None, Some("audio/ogg; codecs=opus")), Some("ogg"));
        assert_eq!(known_ending(Some("bill.pdf.exe"), Some("application/pdf")), None, "a program is never opened");
        assert_eq!(known_ending(Some("a.lnk"), Some("application/pdf")), None);
    }

    #[test]
    fn long_animations_keep_their_length_with_fewer_frames() {
        let mut all = Frames::new(4);
        for i in 0..19 {
            all.push(10, || Pixels { width: i, height: 1, rgba: Vec::new() });
        }
        assert!(all.list.len() <= 4);
        assert_eq!(all.list.iter().map(|f| f.1).sum::<u32>(), 190);
        assert_eq!(all.list.iter().map(|f| f.0.width).collect::<Vec<_>>(), [0, 8, 16]);
        assert!(frames(b"not a picture", 100).is_empty());
    }

    #[test]
    fn pictures_shrink_and_broken_ones_are_refused() {
        let mut png = Vec::new();
        image::RgbaImage::new(400, 200).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let small = decode(&png, 100).unwrap();
        assert_eq!((small.width, small.height, small.rgba.len()), (100, 50, 20_000));
        assert!(decode(b"not a picture", 100).is_none());

        let photo = prepare(&png).unwrap();
        assert_eq!((photo.width, photo.height), (400, 200));
        let sent = open(&photo.jpeg).unwrap().into_rgb8();
        assert!(sent.get_pixel(5, 5).0[0] > 250, "see-through became dark");

        let made = open(&sticker(&png).unwrap()).unwrap();
        assert_eq!((made.width(), made.height()), (512, 512));
        let file = [&b"RIFF..EXIF"[..], "{\"sticker-pack-id\":\"x\",\"sticker-pack-name\":\"Cats\",\"emojis\":[\"😂\"]}".as_bytes(), &[0, 9]].concat();
        assert_eq!(sticker_tags(&file).as_deref(), Some("Cats 😂"));
        assert_eq!(sticker_tags(b"{\"sticker-pack-id\""), None);

        let mut tall = Vec::new();
        image::RgbImage::new(500, 2000).write_to(&mut std::io::Cursor::new(&mut tall), image::ImageFormat::Png).unwrap();
        let photo = decode_photo(&tall).unwrap();
        assert_eq!((photo.width, photo.height, photo.rgba[3], ending(&tall)), (250, 340, 0, "png"));

        let face = decode_avatar(&png).unwrap();
        assert_eq!((face.width, face.height), (112, 112));
        let mut solid = Vec::new();
        image::RgbImage::new(300, 200).write_to(&mut std::io::Cursor::new(&mut solid), image::ImageFormat::Png).unwrap();
        let face = decode_avatar(&solid).unwrap();
        let alpha = |x: usize, y: usize| face.rgba[(y * 112 + x) * 4 + 3];
        assert_eq!((alpha(0, 0), alpha(111, 111), alpha(56, 0), alpha(56, 56)), (0, 0, 255, 255));
    }
}
