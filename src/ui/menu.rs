//! What a right-click on a chat offers.

use std::cell::Cell;

use iced::widget::{button, column, container, mouse_area, opaque, pin, row, space, stack, text};
use iced::{Border, Center, Element, Fill, Point, Size, Task};

use super::icon::{self, labeled};
use super::{App, fill, row_style};
use crate::store::Chat;
use crate::theme::Colors;
use crate::wa::Order;

thread_local! {
    /// Where a button was last pressed. iced does not tell a widget's message.
    pub static PRESSED: Cell<Point> = const { Cell::new(Point::ORIGIN) };
}

pub const WIDTH: f32 = 256.0;
const ROW: f32 = 38.0;
const HOUR: i64 = 3600;

pub struct Menu {
    chat: Chat,
    at: Point,
    page: Page,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Page {
    Main,
    Mute,
    Lists,
    Theme,
    /// Asks before something that cannot be undone here.
    Sure(Danger),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Danger {
    Block,
    Clear,
    Delete,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Open(Chat),
    Close,
    Page(Page),
    Do(Order),
    Note,
    /// The name of a theme for this chat, or nothing for the usual one.
    Theme(Option<String>),
}

pub fn update(app: &mut App, msg: Msg) -> Task<super::Msg> {
    match msg {
        Msg::Open(chat) => app.menu = Some(Menu { chat, at: PRESSED.get(), page: Page::Main }),
        Msg::Close => app.menu = None,
        Msg::Page(page) => {
            if let Some(menu) = &mut app.menu {
                menu.page = page;
            }
        }
        Msg::Note => {
            if let Some(menu) = app.menu.take() {
                let open = super::update(app, super::Msg::Goto(menu.chat.jid, None));
                return Task::batch([open, super::update(app, super::Msg::Noting(None))]);
            }
        }
        Msg::Theme(theme) => {
            if let Some(menu) = app.menu.take() {
                return super::update(app, super::Msg::ThemeFor(menu.chat.jid, theme));
            }
        }
        Msg::Do(order) => {
            app.menu = None;
            // An open chat counts as read, and a deleted one cannot stay open.
            let leave = match &order {
                Order::Unread(chat) | Order::Clear { chat, delete: true } => app.open.as_ref().is_some_and(|open| open.jid == *chat),
                _ => false,
            };
            if app.ask(order) && leave {
                app.leave(); // keeps what was not sent
            }
        }
    }
    Task::none()
}

pub fn entry<'a, M: Clone + 'a>(code: char, name: &'a str, more: bool, c: Colors, msg: M) -> Element<'a, M> {
    let mut line = row![icon::icon(code, 16.0), text(name).size(14).width(Fill)].spacing(14).height(Fill).align_y(Center);
    if more {
        line = line.push(icon::icon(icon::RIGHT, 10.0));
    }
    button(line).padding([0, 12]).width(Fill).height(ROW).style(row_style(false, c)).on_press(msg).into()
}

pub fn line<'a, M: 'a>(c: Colors) -> Element<'a, M> {
    container(space().width(Fill).height(1)).style(fill(c.text.scale_alpha(0.15), 0.0)).into()
}

pub fn card<'a, M: 'a>(rows: Vec<Element<'a, M>>, width: f32, c: Colors) -> Element<'a, M> {
    let style = move |_: &iced::Theme| container::Style {
        background: Some(c.panel.into()),
        border: Border { color: c.text.scale_alpha(0.25), width: 1.0, radius: 12.0.into() },
        ..Default::default()
    };
    container(column(rows)).padding(8).width(width).style(style).into()
}

/// Shows something of about this size at a point, inside the window; a click beside it closes it.
pub fn over<'a, M: Clone + 'a>(what: Element<'a, M>, close: M, at: Point, size: Size, window: Size) -> Element<'a, M> {
    let (x, y) = (at.x.min(window.width - size.width - 8.0).max(0.0), at.y.min(window.height - size.height - 8.0).max(0.0));
    let away = mouse_area(space().width(Fill).height(Fill)).on_press(close.clone()).on_right_press(close);
    stack![opaque(away), pin(opaque(what)).x(x).y(y)].into()
}

pub fn view<'a>(app: &'a App, menu: &'a Menu, window: Size, c: Colors) -> Element<'a, super::Msg> {
    let chat = &menu.chat;
    let jid = || chat.jid.clone();
    let act = |code, name, order| entry(code, name, false, c, Msg::Do(order));
    let back = || entry(icon::BACK, "Back", false, c, Msg::Page(Page::Main));
    let rows: Vec<Element<Msg>> = match &menu.page {
        Page::Main => {
            let mut rows = vec![
                act(icon::ARCHIVE, if chat.archived { "Unarchive chat" } else { "Archive chat" }, Order::Archive(jid(), !chat.archived)),
                if chat.muted { act(icon::BELL, "Unmute notifications", Order::Mute(jid(), None)) } else { entry(icon::SILENT, "Mute notifications", true, c, Msg::Page(Page::Mute)) },
                act(icon::PIN, if chat.pinned { "Unpin chat" } else { "Pin chat" }, Order::Pin(jid(), !chat.pinned)),
                if chat.unread > 0 || chat.marked { act(icon::READ, "Mark as read", Order::Read(jid())) } else { act(icon::UNREAD, "Mark as unread", Order::Unread(jid())) },
                act(icon::HEART, if chat.favorite { "Remove from Favorites" } else { "Add to Favorites" }, Order::Favorite(jid(), !chat.favorite)),
                entry(icon::LIST, "Add to list", true, c, Msg::Page(Page::Lists)),
            ];
            rows.push(entry(icon::NOTE, "Private note", false, c, Msg::Note));
            rows.push(entry(icon::COLORS, "Theme", true, c, Msg::Page(Page::Theme)));
            if !chat.group && chat.time > 0 {
                rows.push(act(icon::WAITING, if chat.settled { "Needs an answer" } else { "No answer needed" }, Order::Settle(jid(), !chat.settled)));
            }
            rows.push(line(c));
            if !chat.group {
                rows.push(if app.blocked.contains(&chat.jid) {
                    act(icon::BLOCK, "Unblock", Order::Block(jid(), false))
                } else {
                    entry(icon::BLOCK, "Block", false, c, Msg::Page(Page::Sure(Danger::Block)))
                });
            }
            rows.push(entry(icon::MINUS, "Clear chat", false, c, Msg::Page(Page::Sure(Danger::Clear))));
            // WhatsApp deletes a group only after leaving it.
            if !chat.group {
                rows.push(entry(icon::DELETE, "Delete chat", false, c, Msg::Page(Page::Sure(Danger::Delete))));
            }
            rows
        }
        Page::Mute => vec![
            back(),
            line(c),
            act(icon::SILENT, "8 hours", Order::Mute(jid(), Some(8 * HOUR))),
            act(icon::SILENT, "1 week", Order::Mute(jid(), Some(7 * 24 * HOUR))),
            act(icon::SILENT, "Always", Order::Mute(jid(), Some(0))),
        ],
        Page::Lists => {
            let mut rows = vec![back(), line(c)];
            rows.extend(app.lists.iter().map(|list| {
                let on = list.chats.contains(&chat.jid);
                act(if on { icon::CHECKED } else { icon::UNCHECKED }, &list.name, Order::List { chat: jid(), list: list.id.clone(), on: !on })
            }));
            if app.lists.is_empty() {
                rows.push(container(text("Lists you make on your phone appear here.").size(13)).padding(12).into());
            }
            rows
        }
        Page::Theme => {
            let now = app.store.extras(&chat.jid).1;
            let choice = |name: String, theme: Option<String>| {
                let line = row![icon::icon(if now == theme { icon::CHECKED } else { icon::UNCHECKED }, 16.0), text(name).size(14)].spacing(14).height(Fill).align_y(Center);
                button(line).padding([0, 12]).width(Fill).height(ROW).style(row_style(false, c)).on_press(Msg::Theme(theme)).into()
            };
            let mut rows = vec![back(), line(c), choice("Same as the app".into(), None)];
            rows.extend(app.settings.themes().map(|theme| choice(theme.name.clone(), Some(theme.name))));
            // As many saved themes as I like.
            vec![iced::widget::scrollable(column(rows)).height(iced::Shrink).into()]
        }
        Page::Sure(danger) => {
            let (question, name, order) = match danger {
                Danger::Block => (format!("Block {}? They can no longer call you or send you messages.", chat.name), "Block", Order::Block(jid(), true)),
                Danger::Clear => (format!("Delete all messages in {}, here and on your phone? Starred messages stay.", chat.name), "Clear chat", Order::Clear { chat: jid(), delete: false }),
                Danger::Delete => (format!("Delete the chat with {} and its messages, here and on your phone?", chat.name), "Delete chat", Order::Clear { chat: jid(), delete: true }),
            };
            vec![column![
                text(question).size(14),
                row![labeled(icon::DELETE, name, true, c, Msg::Do(order)), labeled(icon::CLOSE, "Cancel", false, c, Msg::Close)].spacing(8),
            ].spacing(14).padding(12).into()]
        }
    };
    // Close enough to keep the menu inside the window.
    let height = if menu.page == Page::Theme { (app.settings.saved.len() + 7) as f32 * ROW + 16.0 } else { (rows.len() as f32 * ROW + 16.0).max(150.0) };
    over(card(rows, WIDTH, c), Msg::Close, menu.at, Size::new(WIDTH, height), window).map(super::Msg::Menu)
}
