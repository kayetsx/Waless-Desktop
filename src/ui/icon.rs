//! Icons from the font that ships with Windows 11, so none are bundled.

use iced::widget::{Text, button, container, row, text, tooltip};
use iced::{Border, Center, Element, Font};

use super::fill;
use crate::theme::{self, Colors};

pub const FONT: Font = Font::with_name("Segoe Fluent Icons");

pub const CHATS: char = '\u{E8BD}';
pub const SETTINGS: char = '\u{E713}';
pub const SEND: char = '\u{E724}';
pub const BACK: char = '\u{E72B}';
pub const SEARCH: char = '\u{E721}';
pub const RETRY: char = '\u{E72C}';
pub const DELETE: char = '\u{E74D}';
pub const SAVE: char = '\u{E74E}';
pub const UNDO: char = '\u{E7A7}';
pub const PLUS: char = '\u{E710}';
pub const MINUS: char = '\u{E738}';
pub const COLORS: char = '\u{E790}';
pub const THEME: char = '\u{E771}';
pub const SIZE: char = '\u{E8E9}';
pub const PERSON: char = '\u{E77B}';
pub const LOG_OUT: char = '\u{F3B1}';
pub const ARCHIVE: char = '\u{E7B8}';
pub const PIN: char = '\u{E718}';
pub const STATUS: char = '\u{E81C}';
pub const COMMUNITY: char = '\u{E902}';
pub const STICKER: char = '\u{E76E}';
pub const PLAY: char = '\u{E768}';
pub const PAUSE: char = '\u{E769}';
pub const SOUND: char = '\u{E767}';
pub const MUTED: char = '\u{E74F}';
pub const CLOSE: char = '\u{E711}';
pub const LEFT: char = '\u{E76B}';
pub const RIGHT: char = '\u{E76C}';
pub const BELL: char = '\u{EA8F}';
pub const PHOTO: char = '\u{EB9F}';
pub const STAR: char = '\u{E734}';
pub const MEGAPHONE: char = '\u{E789}';
pub const SILENT: char = '\u{E7ED}';
pub const HEART: char = '\u{EB51}';
pub const LIST: char = '\u{EA37}';
pub const BLOCK: char = '\u{E733}';
pub const READ: char = '\u{E8C3}';
pub const UNREAD: char = '\u{E715}';
pub const CHECKED: char = '\u{E73A}';
pub const UNCHECKED: char = '\u{E739}';
pub const DOWN: char = '\u{E70D}';
pub const INFO: char = '\u{E946}';
pub const REPLY: char = '\u{E97A}';
pub const COPY: char = '\u{E8C8}';
pub const FORWARD: char = '\u{E89C}';
pub const UNPIN: char = '\u{E77A}';
pub const STARRED: char = '\u{E735}';
pub const KEYS: char = '\u{E765}';
pub const DOCUMENT: char = '\u{E8A5}';
pub const CAMERA: char = '\u{E722}';
pub const AUDIO: char = '\u{E7F6}';
pub const POLL: char = '\u{E8FD}';
pub const WAITING: char = '\u{E823}';
pub const CATCH_UP: char = '\u{E71C}';
pub const PHONE: char = '\u{E8EA}';
pub const FOLDER: char = '\u{E8B7}';
pub const INBOX: char = '\u{E8F2}';
pub const MOON: char = '\u{E708}';
pub const HIDE: char = '\u{ED1A}';
pub const SHOW: char = '\u{E7B3}';
pub const NOTE: char = '\u{E70B}';
pub const MINI: char = '\u{E73F}';
pub const FULL: char = '\u{E740}';
pub const GLOBE: char = '\u{E774}';
pub const OPEN: char = '\u{E8A7}';
pub const CHART: char = '\u{E9D2}';
pub const QUICK: char = '\u{E945}';
pub const TICK: char = '\u{E73E}';
pub const QR: char = '\u{ED14}';

pub fn icon<'a>(code: char, size: f32) -> Text<'a> {
    text(code).font(FONT).size(size)
}

fn style(on: bool, c: Colors) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    move |_, status| button::Style {
        background: Some(match (on, status) {
            (true, _) => c.accent,
            (_, button::Status::Hovered) => c.text.scale_alpha(0.12),
            _ => c.background,
        }.into()),
        text_color: if on { theme::ink(c.accent) } else { c.text },
        border: Border::default().rounded(10),
        ..Default::default()
    }
}

/// A square button with only an icon; `name` shows while the pointer is on it.
pub fn icon_button<'a, M: Clone + 'a>(code: char, name: &'a str, on: bool, c: Colors, side: tooltip::Position, msg: M) -> Element<'a, M> {
    let square = button(container(icon(code, 18.0)).center(22)).padding(9).style(style(on, c)).on_press(msg);
    let name = container(text(name).size(12).color(theme::ink(c.text))).padding([4, 9]).style(fill(c.text, 6.0));
    tooltip(square, name, side).gap(6).into()
}

/// A button with an icon and a label.
pub fn labeled<'a, M: Clone + 'a>(code: char, name: &'a str, on: bool, c: Colors, msg: M) -> Element<'a, M> {
    button(row![icon(code, 14.0), text(name).size(13)].spacing(7).align_y(Center))
        .padding([6, 12])
        .style(style(on, c))
        .on_press(msg)
        .into()
}
