//! What a message offers: quick reactions, and the list behind its arrow or a right-click.

use std::io::Read;
use std::path::PathBuf;

use iced::widget::{button, column, container, row, scrollable, text, text_input};
use iced::{Center, Element, Fill, Point, Size, Task};

use super::icon::{self, icon, labeled};
use super::menu::{PRESSED, WIDTH, card, entry, line, over};
use super::smooth::smooth;
use super::{App, avatar, focus, veil::veil, day, local, one_line, row_style, stickers, ticks};
use crate::media::{self, Cached, Pic};
use crate::store::{self, Chat, Kind, Message};
use crate::theme::Colors;
use crate::tray;
use crate::wa::{Act, Order};

const QUICK: [&str; 6] = ["👍", "❤️", "😂", "😮", "😢", "🙏"];
/// WhatsApp refuses "delete for everyone" after two and a half days.
const REVOCABLE: i64 = 60 * 3600;

pub struct Menu {
    chat: String,
    m: Message,
    at: Point,
    page: Page,
    search: String,
    /// Its photo, sticker or video, when it is on this PC.
    file: Option<PathBuf>,
    /// Who got it and who read it: (name, delivered, read).
    receipts: Vec<store::Receipt>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Page {
    Main,
    /// Only the quick reactions.
    React,
    Emoji,
    Info,
    Pin,
    Forward,
    Remind,
    Delete,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Open(String, Page),
    Close,
    Page(Page),
    Search(String),
    Reply,
    Copy,
    Do(Act),
    Unpin(String),
    /// At this time, or not any more.
    Remind(Option<i64>),
    To(Chat),
    Save(PathBuf),
    CopyPhoto(PathBuf),
    /// How saving or copying went, when there is something to say.
    Told(Option<&'static str>),
}

/// Dialogs and large pictures block, so they get a thread of their own.
fn aside(work: impl FnOnce() -> Option<&'static str> + Send + 'static) -> Task<super::Msg> {
    let (tx, rx) = futures::channel::oneshot::channel();
    std::thread::spawn(move || tx.send(work()));
    Task::perform(rx, |why| super::Msg::Actions(Msg::Told(why.ok().flatten())))
}

/// Save and copy, over a photo that fills the window.
pub fn viewing<'a>(file: PathBuf, c: Colors) -> Element<'a, super::Msg> {
    let bar = row![
        labeled(icon::SAVE, "Save", false, c, Msg::Save(file.clone())),
        labeled(icon::COPY, "Copy", false, c, Msg::CopyPhoto(file)),
    ].spacing(8);
    Element::from(container(iced::widget::opaque(bar)).padding(16).align_right(Fill)).map(super::Msg::Actions)
}

/// A message whose content stayed on the phone, so it cannot be passed on from here.
fn away(m: &Message) -> bool {
    let kinds = ["📄 ", "📷 View-once photo: ", "🎬 View-once video: ", "📷 Photo: ", "🎬 Video: "];
    m.kind == Kind::Text && (m.text.ends_with(store::AWAY) || kinds.iter().any(|kind| m.text.starts_with(kind)))
}

/// The words of a message, without the label Waless puts before a caption.
fn words(m: &Message) -> &str {
    match m.kind {
        Kind::Text => &m.text,
        Kind::Photo => m.text.strip_prefix("📷 Photo: ").unwrap_or(""),
        Kind::Video => m.text.strip_prefix("🎬 Video: ").or(m.text.strip_prefix("GIF: ")).unwrap_or(""),
        Kind::File => m.text.split_once(": ").map_or("", |(_, caption)| caption),
        Kind::Sticker => "",
    }
}

pub fn update(app: &mut App, msg: Msg) -> Task<super::Msg> {
    match msg {
        Msg::Open(id, page) => {
            if let (Some(chat), Some(m)) = (&app.open, app.messages.iter().find(|m| m.id == id)) {
                let receipts = app.store.receipts(&chat.jid, &id).unwrap_or_default();
                let (chat_id, id) = (chat.jid.clone(), id.clone());
                let pic = match m.kind {
                    Kind::Text => None,
                    Kind::Video => Some(Pic::Video { chat: chat_id, id }),
                    Kind::File => Some(Pic::File { chat: chat_id, id }),
                    _ => Some(Pic::Media { chat: chat_id, id }),
                };
                let file = pic.filter(|pic| matches!(pic.cached(), Cached::Yes)).map(|pic| pic.path());
                app.actions = Some(Menu { file, chat: chat.jid.clone(), m: m.clone(), at: PRESSED.get(), page, search: String::new(), receipts });
            }
        }
        Msg::Close => app.actions = None,
        Msg::Page(page) => {
            if let Some(menu) = &mut app.actions {
                menu.page = page;
            }
            if page == Page::Forward {
                return iced::widget::operation::focus("forward");
            }
        }
        Msg::Search(search) => {
            if let Some(menu) = &mut app.actions {
                menu.search = search;
            }
        }
        Msg::Reply => {
            app.replying = app.actions.take().map(|menu| menu.m);
            return iced::widget::operation::focus("draft");
        }
        Msg::Copy => {
            if let Some(menu) = app.actions.take() {
                return iced::clipboard::write(words(&menu.m).to_string());
            }
        }
        Msg::Do(act) => {
            if let Some(menu) = app.actions.take() {
                app.ask(Order::Message { chat: menu.chat, id: menu.m.id, act });
            }
        }
        Msg::Remind(due) => {
            if let Some(menu) = app.actions.take() {
                return super::update(app, super::Msg::Remind(menu.chat, menu.m.id, due));
            }
        }
        Msg::Unpin(id) => {
            if let Some(chat) = app.open.as_ref().map(|chat| chat.jid.clone()) {
                app.ask(Order::Message { chat, id, act: Act::Pin(None) });
            }
        }
        Msg::Save(file) => {
            let named = app.actions.take().filter(|menu| menu.m.kind == Kind::File);
            let named = named.and_then(|menu| app.store.media(&menu.chat, &menu.m.id)).and_then(|m| crate::wa::file_name(&m)).and_then(|name| media::plain_name(&name));
            return aside(move || {
                // Pictures are kept without their own ending.
                let ending = match file.extension().and_then(|e| e.to_str()) {
                    Some(ending) if ending != "img" => ending,
                    _ => {
                        let mut head = Vec::new();
                        let _ = std::fs::File::open(&file).and_then(|f| f.take(64).read_to_end(&mut head));
                        media::ending(&head)
                    }
                };
                let name = named.unwrap_or_else(|| local(jiff::Timestamp::now().as_second(), "Waless %Y-%m-%d %H.%M.%S"));
                let place = tray::pick_place(&format!("{name}.{ending}"), ending)?;
                // Copied by Windows, so a large video never has to fit in memory.
                std::fs::copy(&file, place).is_err().then_some("Could not save the file there.")
            });
        }
        Msg::CopyPhoto(file) => {
            app.actions = None;
            return aside(move || {
                let copied = std::fs::read(file).ok().and_then(|bytes| media::decode(&bytes, 12_000)).is_some_and(|p| tray::copy_picture(&p));
                (!copied).then_some("Could not copy the photo.")
            });
        }
        Msg::Told(why) => {
            if let Some(why) = why {
                app.notice = why.into();
            }
        }
        Msg::To(to) => {
            if let Some(menu) = app.actions.take()
                && app.ask(Order::Forward { chat: menu.chat, id: menu.m.id, to: to.jid.clone() })
            {
                return Task::done(super::Msg::Open(to));
            }
        }
    }
    Task::none()
}

pub fn view<'a>(app: &'a App, menu: &'a Menu, window: Size, c: Colors) -> Element<'a, super::Msg> {
    let m = &menu.m;
    let own = m.reactions.iter().find(|r| r.sender.is_empty()).map_or("", |r| &r.emoji);
    let react = |emoji: &'static str| {
        let on = own == emoji;
        button(container(text(emoji).size(22)).center(32)).padding(3).style(row_style(on, c)).on_press(Msg::Do(Act::React(if on { "" } else { emoji }.into())))
    };
    let sent = !m.mine || m.status >= store::SENT;
    let live = sent && m.text != store::DELETED;
    let page = |page| Msg::Page(page);
    let back = || entry(icon::BACK, "Back", false, c, Msg::Page(Page::Main));

    // The height only has to be close enough to keep the menu inside the window.
    let (body, height): (Element<Msg>, f32) = match menu.page {
        Page::React => (column![].into(), 0.0),
        Page::Main => {
            let mut rows = Vec::new();
            if live {
                rows.push(entry(icon::INFO, "Message info", true, c, page(Page::Info)));
                rows.push(entry(icon::REPLY, "Reply", false, c, Msg::Reply));
            }
            if let Some(file) = &menu.file {
                let name = match m.kind { Kind::Photo => "Save photo", Kind::Sticker => "Save sticker", Kind::File => "Save file", _ => "Save video" };
                rows.push(entry(icon::SAVE, name, false, c, Msg::Save(file.clone())));
                if m.kind == Kind::Photo {
                    rows.push(entry(icon::PHOTO, "Copy photo", false, c, Msg::CopyPhoto(file.clone())));
                }
            }
            if !words(m).is_empty() {
                rows.push(entry(icon::COPY, if m.kind == Kind::Text { "Copy" } else { "Copy text" }, false, c, Msg::Copy));
            }
            if live {
                rows.push(entry(icon::STICKER, "React", true, c, page(Page::Emoji)));
                if !away(m) {
                    rows.push(entry(icon::FORWARD, "Forward", true, c, page(Page::Forward)));
                }
                rows.push(if m.pinned { entry(icon::UNPIN, "Unpin", false, c, Msg::Do(Act::Pin(None))) } else { entry(icon::PIN, "Pin", true, c, page(Page::Pin)) });
                rows.push(entry(icon::STAR, if m.starred { "Unstar" } else { "Star" }, false, c, Msg::Do(Act::Star(!m.starred))));
                rows.push(entry(icon::BELL, "Remind me", true, c, page(Page::Remind)));
                rows.push(line(c));
            }
            rows.push(entry(icon::DELETE, "Delete", true, c, page(Page::Delete)));
            let height = rows.len() as f32 * 38.0 + 16.0;
            (card(rows, WIDTH, c), height)
        }
        Page::Emoji => {
            let all = stickers::EMOJI.split(' ').map(|emoji| react(emoji).into());
            let grid = smooth(scrollable(container(row(all).wrap()).width(Fill)).height(270));
            (card(vec![back(), line(c), grid], 330.0, c), 330.0)
        }
        Page::Pin => {
            let days = |name, days: i64| entry(icon::PIN, name, false, c, Msg::Do(Act::Pin(Some(days))));
            (card(vec![back(), line(c), days("24 hours", 1), days("7 days", 7), days("30 days", 30)], WIDTH, c), 180.0)
        }
        Page::Remind => {
            let mut rows = vec![back(), line(c)];
            rows.extend(focus::times(&jiff::ZonedDateTime::now()).into_iter().map(|(name, due)| entry(icon::BELL, name, false, c, Msg::Remind(Some(due)))));
            if app.reminders.iter().any(|r| r.chat == menu.chat && r.id == m.id) {
                rows.push(entry(icon::CLOSE, "Remove the reminder", false, c, Msg::Remind(None)));
            }
            (card(rows, WIDTH, c), 220.0)
        }
        Page::Delete => {
            let act = |everyone| Msg::Do(Act::Delete { everyone, time: m.time });
            let mut rows = vec![container(text("Delete this message?").size(14)).padding([8, 12]).into()];
            if m.mine && live && jiff::Timestamp::now().as_second() - m.time < REVOCABLE {
                rows.push(entry(icon::DELETE, "Delete for everyone", false, c, act(true)));
            }
            rows.push(entry(icon::DELETE, "Delete for me", false, c, act(false)));
            rows.push(entry(icon::CLOSE, "Cancel", false, c, Msg::Close));
            (card(rows, WIDTH, c), 170.0)
        }
        Page::Forward => {
            let search = menu.search.trim().to_lowercase();
            let people = app.chats.iter().filter(|chat| !chat.community && chat.name.to_lowercase().contains(&search)).take(30);
            let list = column(people.map(|chat| {
                let face = avatar(app, &chat.jid, &chat.name, 32, c);
                veil(app.settings.blur, c.text, button(row![face, one_line(&chat.name, 14.0)].spacing(10).align_y(Center)).padding([5, 12]).width(Fill).style(row_style(false, c)).on_press(super::Msg::Actions(Msg::To(chat.clone()))))
            }));
            let top = column![back(), text_input("Forward to...", &menu.search).id("forward").on_input(Msg::Search).style(super::field(c, 10.0)).padding(9)].spacing(6);
            let body = column![Element::from(top).map(super::Msg::Actions), smooth(scrollable(list).height(320))].spacing(6);
            return over(card(vec![body.into()], 300.0, c), super::Msg::Actions(Msg::Close), menu.at, Size::new(300.0, 430.0), window);
        }
        Page::Info => {
            let at = |time: i64| format!("{} {}", day(time), local(time, "%H:%M"));
            let soft = c.text.scale_alpha(0.7);
            let head = |mark: Option<Element<'a, super::Msg>>, name: String, value: String| -> Element<'a, super::Msg> {
                row![mark, text(name).size(13).color(soft).width(Fill), text(value).size(12).color(soft)].spacing(8).align_y(Center).padding(iced::Padding::from([4, 12]).top(12)).into()
            };
            let person = |jid: &str, name: &str, value: Element<'a, super::Msg>| -> Element<'a, super::Msg> {
                let line = row![avatar(app, jid, name, 32, c), one_line(name.to_string(), 14.0), value].spacing(12).align_y(Center);
                veil(app.settings.blur, c.text, container(line).padding([5, 12]).width(Fill))
            };
            let mark = |status| Some(ticks(status, soft, c.panel));
            let mut rows = Vec::new();
            let mut section = |status, name: &str, people: Vec<(&store::Receipt, i64)>| {
                // In a direct chat there is only one other person, so the time is enough.
                if let ([(_, time)], false) = (people.as_slice(), menu.chat.ends_with("@g.us")) {
                    rows.push(head(mark(status), name.into(), at(*time)));
                } else if !people.is_empty() {
                    rows.push(head(mark(status), format!("{name} {}", if status == store::READ { "by" } else { "to" }), people.len().to_string()));
                    rows.extend(people.into_iter().map(|((jid, name, ..), time)| person(jid, name, text(at(time)).size(12).color(soft).into())));
                }
            };
            let group = menu.chat.ends_with("@g.us");
            section(store::READ, "Read", menu.receipts.iter().filter_map(|r| Some((r, r.3?))).collect());
            // In a group everyone is listed once, under the furthest the message got.
            section(store::DELIVERED, "Delivered", menu.receipts.iter().filter(|r| !group || r.3.is_none()).filter_map(|r| Some((r, r.2?))).collect());
            if m.mine && menu.receipts.is_empty() {
                let words = match m.status {
                    store::READ => "Read. The time was not kept.",
                    store::DELIVERED => "Delivered. The time was not kept.",
                    _ => "Not delivered yet.",
                };
                rows.push(head(None, words.into(), String::new()));
            }
            rows.push(head(if m.mine { mark(store::SENT) } else { None }, if m.mine { "Sent" } else { "Received" }.into(), at(m.time)));
            if !m.reactions.is_empty() {
                rows.push(head(None, "Reactions".into(), m.reactions.len().to_string()));
                rows.extend(m.reactions.iter().map(|r| {
                    let name = if r.sender.is_empty() { "You" } else { r.sender.as_str() };
                    row![one_line(name.to_string(), 14.0), text(&r.emoji).size(18)].spacing(12).align_y(Center).padding([4, 12]).into()
                }));
            }
            let height = (rows.len() as f32 * 42.0).min(400.0) + 66.0;
            let list = container(smooth(scrollable(column(rows).padding(iced::Padding::ZERO.right(6).bottom(4))).height(iced::Shrink))).max_height(400);
            let body = vec![Element::from(back()).map(super::Msg::Actions), line(c), list.into()];
            return over(card(body, 360.0, c), super::Msg::Actions(Msg::Close), menu.at, Size::new(360.0, height), window);
        }
    };
    let quick = live && matches!(menu.page, Page::Main | Page::React);
    let mut all = column![].spacing(6);
    if quick {
        let more = button(container(icon(icon::PLUS, 15.0)).center(32)).padding(3).style(row_style(false, c)).on_press(page(Page::Emoji));
        all = all.push(card(vec![row(QUICK.map(|emoji| react(emoji).into())).push(more).into()], 282.0, c));
    }
    let height = height + if quick { 62.0 } else { 0.0 };
    over(all.push(body).into(), Msg::Close, menu.at, Size::new(330.0, height), window).map(super::Msg::Actions)
}

impl Menu {
    pub fn starred(&self) -> bool {
        self.m.starred
    }
}

/// The message I am answering, above the text field.
pub fn replying<'a>(m: &'a Message, c: Colors) -> Element<'a, super::Msg> {
    let who = if m.mine { "You" } else { &m.sender };
    let words = m.text.trim_end_matches(store::AWAY).replace('\n', " ");
    container(row![
        icon(icon::REPLY, 16.0),
        column![text(who).size(13).color(c.accent), one_line(words, 13.0)].width(Fill),
        labeled(icon::CLOSE, "Cancel", false, c, super::Msg::Unreply),
    ].spacing(12).align_y(Center))
    .padding([8, 14])
    .style(super::fill(c.panel, 0.0))
    .into()
}

/// The pinned message, above the conversation.
pub fn pinned<'a>(m: &'a (String, String), c: Colors) -> Element<'a, super::Msg> {
    container(row![icon(icon::PIN, 14.0), container(one_line(m.1.replace('\n', " "), 13.0)).width(Fill), labeled(icon::UNPIN, "Unpin", false, c, super::Msg::Actions(Msg::Unpin(m.0.clone())))].spacing(12).align_y(Center))
        .padding([6, 14])
        .style(super::fill(c.panel, 0.0))
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_words_and_forwards_only_what_is_here() {
        let m = |kind, text: &str| Message { kind, text: text.into(), ..Default::default() };
        assert_eq!(words(&m(Kind::Photo, "📷 Photo: Bali")), "Bali");
        assert_eq!((words(&m(Kind::Photo, "📷 Photo")), words(&m(Kind::Text, "hi"))), ("", "hi"));
        assert!(away(&m(Kind::Text, "🎤 Voice message (open on your phone)")) && away(&m(Kind::Text, "📄 Document: bill")));
        assert!(!away(&m(Kind::Photo, "📷 Photo: Bali")) && !away(&m(Kind::Text, "hi")));
    }
}
