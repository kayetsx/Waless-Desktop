//! What is new in this version. Shown once after an update, and from Settings.

use iced::widget::{column, container, mouse_area, opaque, row, scrollable, text};
use iced::{Center, Color, Element, Fill};

use super::icon::{self, labeled};
use super::menu::card;
use super::{Msg, fill};
use crate::theme::Colors;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Written anew for every version.
const NEWS: [(char, &str, &str); 6] = [
    (icon::WAITING, "Waiting for me", "The Waiting filter shows who still needs an answer from you, and who has not answered you. Right-click a chat and choose No answer needed to take it out."),
    (icon::CATCH_UP, "Group catch-up", "A busy group offers to show only messages that mention or answer you, have a link, a file or a poll, or got 3 or more reactions."),
    (icon::PLUS, "Attach menu", "Send documents, photos, videos, audio, contacts and polls, or take a photo with the Camera app."),
    (icon::DOCUMENT, "Open files", "Documents, audio and voice messages that arrive from now on open right from the chat."),
    (icon::KEYS, "Easier typing", "Open a chat and start typing. What could not be sent comes back to the message box."),
    (icon::READ, "Safer and lighter", "Fewer messages to WhatsApp when you open a full chat, less memory in chats with many photos, and separate chats for each account."),
];

pub fn view<'a>(c: Colors) -> Element<'a, Msg> {
    let list = NEWS.iter().map(|(code, title, about)| {
        let face = container(icon::icon(*code, 18.0).color(c.accent)).center(38).style(fill(c.accent.scale_alpha(0.15), 10.0));
        row![face, column![text(*title).size(15), text(*about).size(13).color(c.text.scale_alpha(0.75))].spacing(3).width(Fill)].spacing(14).into()
    });
    let page = column![
        column![text("What's new in Waless").size(22), text(format!("Version {VERSION}")).size(13).color(c.accent)].spacing(4),
        scrollable(column(list).spacing(16).padding(iced::Padding::ZERO.right(14))),
        container(labeled(icon::READ, "Start chatting", true, c, Msg::News(false))).align_right(Fill),
    ]
    .spacing(18)
    .padding(16);
    let page = container(opaque(card(vec![page.into()], 520.0, c))).center(Fill).padding(24).align_x(Center);
    opaque(mouse_area(page.style(fill(Color::BLACK.scale_alpha(0.55), 0.0))).on_press(Msg::News(false)))
}
