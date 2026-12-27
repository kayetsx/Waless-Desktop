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
            // Checked again: only a web address may ever reach Windows.
            let url = if url.starts_with("www.") { format!("https://{url}") } else { url };
            if link(&url) == Some(&url) && std::process::Command::new("explorer").arg(&url).spawn().is_err() {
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

/// Where the web addresses are in a text.
pub fn links(words: &str) -> impl Iterator<Item = std::ops::Range<usize>> {
    words.split_whitespace().filter_map(move |word| {
        let at = word.find("https://").or_else(|| word.find("http://")).or_else(|| word.trim_start_matches(['(', '"', '\'', '<']).starts_with("www.").then(|| word.find("www."))?)?;
        let from = word.as_ptr() as usize - words.as_ptr() as usize + at;
        let word = word[at..].trim_end_matches(['.', ',', ':', ')', '"', '\'', '!', '?', ';', '>', '*', '_']);
        (word.len() > 10 && !word.contains(['"', '\\'])).then(|| from..from + word.len())
    })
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
        for bad in ["awww.", "www.", "no link", "file:///c:/x.exe", "https://", "https://a.b\\..\\c", "C:\\x.exe"] {
            assert_eq!(link(bad), None, "{bad}");
        }
    }
}
