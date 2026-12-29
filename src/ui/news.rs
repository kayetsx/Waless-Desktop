//! What is new in this version. Shown once after an update, and from Settings.

use iced::widget::{column, container, mouse_area, opaque, row, scrollable, text};
use iced::{Center, Color, Element, Fill};

use super::icon::{self, labeled};
use super::menu::card;
use super::{Msg, fill};
use crate::theme::Colors;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Written anew for every version.
const NEWS: [(char, &str, &str); 4] = [
    (icon::AUDIO, "Your own message sound", "Choose an MP3, WAV or WMA file in Settings, under Notifications and privacy."),
    (icon::BELL, "New messages make a sound", "Waless now plays the message sound itself, so you hear it even when notifications are turned off in Windows."),
    (icon::READ, "Missed messages arrive right away", "After Waless was closed, a status update could hold up every message behind it for over a minute. That no longer happens."),
    (icon::TICK, "Quits faster", "The window goes away at once, and Waless no longer waits for photos that are still downloading."),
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
