//! What is new in this version. Shown once after an update, and from Settings.

use iced::widget::{column, container, mouse_area, opaque, row, scrollable, text};
use iced::{Center, Color, Element, Fill};

use super::icon::{self, labeled};
use super::menu::card;
use super::{Msg, fill};
use crate::theme::Colors;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Written anew for every version.
const NEWS: [(char, &str, &str); 7] = [
    (icon::THEME, "Themes change right away", "A theme you choose in Settings now always shows, also when the account had a theme of its own."),
    (icon::KEYS, "Quick replies fixed", "Type / and keep typing: the message box no longer loses the cursor when the list of saved texts appears."),
    (icon::COPY, "Select text", "Drag over a message to select a part of it, or double-click a word. Ctrl+C copies it. A new message no longer ends the selection."),
    (icon::GLOBE, "Links open correctly", "Links to YouTube videos and maps now open, and short addresses such as tokopedia.com can be clicked. A link to a phone number, such as wa.me/62812..., opens the chat here."),
    (icon::STATUS, "Status replies", "A reply you are writing no longer moves to the next status."),
    (icon::INFO, "Clearer message info", "Who has read a message and who only got it are now two lists, with photos and times."),
    (icon::SEARCH, "Found by Windows search", "Type whatsapp or waless in the Start menu to open Waless."),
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
