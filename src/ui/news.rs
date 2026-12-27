//! What is new in this version. Shown once after an update, and from Settings.

use iced::widget::{column, container, mouse_area, opaque, row, scrollable, text};
use iced::{Center, Color, Element, Fill};

use super::icon::{self, labeled};
use super::menu::card;
use super::{Msg, fill};
use crate::theme::Colors;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Written anew for every version.
const NEWS: [(char, &str, &str); 12] = [
    (icon::PERSON, "Several accounts", "Add another WhatsApp account in Settings, under Account. All of them stay connected, and you switch at the bottom left."),
    (icon::PHONE, "Link with a phone number", "No camera needed: type your number here, then type the code on your phone."),
    (icon::INBOX, "All accounts in one list", "With more than one account, one list shows every chat with new messages."),
    (icon::BELL, "Remind me", "Right-click a message and pick a time. Reminders are listed under Waiting, and need Waless to be running."),
    (icon::NOTE, "Notes and colors for a chat", "Right-click a chat to write a note only you can see, or to give it its own theme. An account can have its own theme too, in Settings."),
    (icon::MOON, "Focus and blur", "Focus mode lets only Favorites notify you. The eye hides names and messages until you point at them."),
    (icon::FOLDER, "Find files", "Files, photos, videos and links of all chats, by name, person or date. Settings also has quick replies and chat statistics."),
    (icon::WAITING, "Waiting for me", "The Waiting filter shows who still needs an answer from you, and who has not answered you. Right-click a chat and choose No answer needed to take it out."),
    (icon::CATCH_UP, "Group catch-up", "A busy group offers to show only messages that mention or answer you, have a link, a file or a poll, or got 3 or more reactions."),
    (icon::PLUS, "Attach menu", "Send documents, photos, videos, audio, contacts and polls, or take a photo with the Camera app."),
    (icon::DOCUMENT, "Open files", "Documents, audio and voice messages that arrive from now on open right from the chat. Windows treats them as downloads."),
    (icon::KEYS, "Easier typing", "Open a chat and start typing. What could not be sent comes back to the message box."),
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
