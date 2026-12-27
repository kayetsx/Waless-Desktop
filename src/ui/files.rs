//! Finds photos, videos, files and links of all chats.

use iced::widget::{column, container, row, text, text_input};
use iced::widget::tooltip::Position;
use iced::{Center, Element, Fill, Task};

use super::icon::{self, icon_button, labeled};
use super::veil::veil;
use super::{App, Msg as Inner, day, field, local, note, one_line, pill, row_style};
use crate::media::Pic;
use crate::store::{Find, Found, Kind};
use crate::theme::Colors;

const STEP: u32 = 60;

pub struct Files {
    pub words: String,
    find: Find,
    limit: u32,
    pub found: Vec<Found>,
}

impl Default for Files {
    fn default() -> Self {
        Self { words: String::new(), find: Find::Files, limit: STEP, found: Vec::new() }
    }
}

#[derive(Debug, Clone)]
pub enum Msg {
    Words(String),
    Find(Find),
    More,
    Link(String),
}

pub fn update(app: &mut App, msg: Msg) -> Task<Inner> {
    match msg {
        Msg::Words(words) => (app.files.words, app.files.limit) = (words, STEP),
        Msg::Find(find) => (app.files.find, app.files.limit) = (find, STEP),
        Msg::More => app.files.limit += STEP,
        Msg::Link(url) => {
            if let Some(number) = number(&url) {
                let jid = format!("{number}@s.whatsapp.net");
                if app.chats.iter().any(|chat| chat.jid == jid) {
                    return Task::done(Inner::Goto(jid, None));
                }
                if app.ask(crate::wa::Order::Number(number.clone())) {
                    app.notice = format!("Looking for +{number} on WhatsApp...");
                }
                return Task::none();
            }
            // Checked again: only a web address may ever reach Windows.
            let url = if address(&url).is_none() { format!("https://{url}") } else { url };
            if link(&url) == Some(&url) && !crate::tray::browse(&url) {
                app.notice = "Could not open the link.".into();
            }
            return Task::none();
        }
    }
    search(app);
    Task::none()
}

pub fn search(app: &mut App) {
    app.files.found = app.store.find(app.files.find, &app.files.words, app.files.limit).unwrap_or_default();
}

/// Endings that make a word an address even without https:// before it.
const ENDS: [&str; 30] = [
    "com", "net", "org", "id", "io", "me", "co", "app", "dev", "info", "gov", "edu", "be", "ly", "gg", "tv", "ai", "xyz", "link", "shop", "site", "store", "online", "uk", "us", "eu", "de",
    "my", "sg", "au",
];

/// Those that are words too: "later.my phone" only misses a space.
const WORDS: [&str; 12] = ["id", "me", "my", "be", "us", "link", "shop", "site", "store", "online", "info", "app"];

/// Whether this starts with the name of a website, such as `wa.me/62812`.
fn website(word: &str) -> bool {
    let host = word.split(['/', '?', '#', ':']).next().unwrap_or_default().to_ascii_lowercase();
    let parts: Vec<_> = host.split('.').collect();
    let valid = parts.len() > 1 && parts.iter().all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'));
    let end = parts[parts.len() - 1];
    let sure = parts.len() > 2 || word.contains('/') || !WORDS.contains(&end);
    valid && ((ENDS.contains(&end) && sure) || (parts.len() > 2 && parts[0] == "www"))
}

/// What comes after https:// or http://, if this starts with it.
fn address(url: &str) -> Option<&str> {
    ["https://", "http://"].iter().find_map(|sign| url.get(..sign.len())?.eq_ignore_ascii_case(sign).then(|| &url[sign.len()..]))
}

/// Where the web addresses are in a text.
pub fn links(words: &str) -> impl Iterator<Item = std::ops::Range<usize>> {
    words.split_whitespace().filter_map(move |word| {
        let sign = word.char_indices().map(|(at, _)| at).find(|at| address(&word[*at..]).is_some());
        let at = sign.unwrap_or_else(|| word.len() - word.trim_start_matches(['(', '"', '\'', '<', '*', '_']).len());
        let (before, mut url) = word.split_at(at);
        // Signs after an address are not part of it, unless they belong to a pair inside it.
        while let Some(last) = url.chars().next_back() {
            let extra = match last {
                '.' | ',' | ':' | ';' | '!' | '?' | '"' | '\'' | '>' => true,
                ')' => url.matches(')').count() > url.matches('(').count(),
                '*' | '_' => before.ends_with(last),
                _ => false,
            };
            if !extra {
                break;
            }
            url = &url[..url.len() - last.len_utf8()];
        }
        let good = address(url).map_or_else(|| website(url), |rest| rest.starts_with(|c: char| c.is_alphanumeric() || c == '['));
        let from = word.as_ptr() as usize - words.as_ptr() as usize + at;
        (good && !url.contains(['"', '\\'])).then(|| from..from + url.len())
    })
}

/// The phone number of a link that starts a WhatsApp chat.
fn number(url: &str) -> Option<String> {
    let rest = address(url).unwrap_or(url);
    let (host, path) = rest.split_once('/')?;
    let number = match host.to_ascii_lowercase().trim_start_matches("www.") {
        "wa.me" => path.split(['/', '?', '#']).next()?,
        "api.whatsapp.com" | "web.whatsapp.com" => path.strip_prefix("send")?.trim_start_matches('/').strip_prefix('?')?.split(['&', '#']).find_map(|part| part.strip_prefix("phone="))?,
        _ => return None,
    };
    let number = number.trim_start_matches("%2B").trim_start_matches('+');
    // Others lead to a shop's message or catalog, which the browser knows.
    number.bytes().all(|b| b.is_ascii_digit() || b == b'-').then(|| crate::wa::phone_number(number).ok())?
}

/// The first web address in a text.
fn link(words: &str) -> Option<&str> {
    links(words).next().map(|range| &words[range])
}

pub fn view(app: &App, c: Colors) -> (Element<'_, Inner>, Element<'_, Inner>) {
    let files = &app.files;
    let choice = |name, find| pill(name, files.find == find, c, Inner::Files(Msg::Find(find)));
    let top = column![
        text_input("Name, person or a date like 27/12", &files.words).on_input(|words| Inner::Files(Msg::Words(words))).style(field(c, 10.0)).padding(11),
        row![choice("Files", Find::Files), choice("Photos", Find::Photos), choice("Videos", Find::Videos), choice("Links", Find::Links)].spacing(6),
    ].spacing(12);
    if files.found.is_empty() {
        return (top.into(), note("Nothing found."));
    }
    let mut rows = column![];
    let mut before = String::new();
    for f in &files.found {
        let today = day(f.time);
        if today != before {
            rows = rows.push(container(text(today.clone()).size(13).color(c.accent)).padding([10, 12]));
            before = today;
        }
        rows = rows.push(veil(app.settings.blur, c.text, found(f, c)));
    }
    if files.found.len() as u32 == files.limit {
        rows = rows.push(container(labeled(icon::DOWN, "Show more", false, c, Inner::Files(Msg::More))).center_x(Fill).padding(10));
    }
    (top.into(), rows.into())
}

fn found(f: &Found, c: Colors) -> Element<'_, Inner> {
    let code = match f.kind {
        Kind::Photo => icon::PHOTO,
        Kind::Video => icon::PLAY,
        Kind::File if !f.text.starts_with("📄") => icon::AUDIO,
        Kind::File => icon::DOCUMENT,
        _ if f.text.starts_with("📄") => icon::DOCUMENT,
        _ => icon::GLOBE,
    };
    let (chat, id) = (f.chat.clone(), f.id.clone());
    let open = match f.kind {
        Kind::Video => Some(Inner::Need { pic: Pic::Video { chat, id }, fetch: true }),
        Kind::File => Some(Inner::Need { pic: Pic::File { chat, id }, fetch: true }),
        Kind::Text => link(&f.text).map(|url| Inner::Files(Msg::Link(url.into()))),
        _ => None,
    };
    let who = if f.mine { "You" } else { &f.sender };
    let place = if f.sender == f.title && !f.mine { f.title.clone() } else { format!("{who} in {}", f.title) };
    let words = column![
        one_line(f.text.replace('\n', " "), 15.0),
        one_line(format!("{place}, {}", local(f.time, "%H:%M")), 13.0).color(c.text.scale_alpha(0.75)),
    ].spacing(5).width(Fill);
    let go = iced::widget::button(row![icon::icon(code, 20.0).color(c.accent), words].spacing(14).align_y(Center))
        .padding(12)
        .width(Fill)
        .style(row_style(false, c))
        .on_press(Inner::Goto(f.chat.clone(), Some(f.id.clone())));
    row![go].push(open.map(|msg| icon_button(icon::OPEN, "Open", false, c, Position::Left, msg))).align_y(Center).into()
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_web_addresses_are_links() {
        use super::link;
        assert_eq!(link("see (https://example.com/a?b=1,2)."), Some("https://example.com/a?b=1,2"));
        assert_eq!(link("http://example.com and https://b.example"), Some("http://example.com"));
        let all = |words: &'static str| super::links(words).map(|range| &words[range]).collect::<Vec<_>>();
        assert_eq!(all("é https://a.example/x, (www.example.com)\nhttps://b.example"), ["https://a.example/x", "www.example.com", "https://b.example"]);
        assert_eq!(all("wa.me/62812 Wa.me/62812. Https://A.example *https://b.example* tokopedia.co.id/x?y=1"), ["wa.me/62812", "Wa.me/62812", "Https://A.example", "https://b.example", "tokopedia.co.id/x?y=1"]);
        // The last sign can belong to the address.
        assert_eq!(all("https://en.example/Rust_(language) (https://youtu.be/abc_) https://youtu.be/abc_"), ["https://en.example/Rust_(language)", "https://youtu.be/abc_", "https://youtu.be/abc_"]);
        assert_eq!(all("tokopedia.com gojek.id/x shop.co.id"), ["tokopedia.com", "gojek.id/x", "shop.co.id"]);
        for bad in ["later.my phone", "Call.Me", "sudah.id", "me@gmail.com", "main.rs", "3.5", "oke...id", ".com", "https://.", "awww.", "www.", "no link", "file:///c:/x.exe", "https://", "https://a.b\\..\\c", "C:\\x.exe"] {
            assert_eq!(link(bad), None, "{bad}");
        }
    }

    #[test]
    fn links_to_a_number_open_a_chat() {
        for good in ["wa.me/6281234567890", "https://wa.me/+62812-3456-7890?text=Hi", "https://api.whatsapp.com/send?text=x&phone=6281234567890", "HTTPS://web.whatsapp.com/send/?phone=%2B6281234567890"] {
            assert_eq!(super::number(good).as_deref(), Some("6281234567890"), "{good}");
        }
        for other in ["wa.me/message/ABC123", "https://wa.me/c/6281234567890", "https://example.com/6281234567890", "https://chat.whatsapp.com/AbC", "wa.me/", "wa.me/12"] {
            assert_eq!(super::number(other), None, "{other}");
        }
    }
}
