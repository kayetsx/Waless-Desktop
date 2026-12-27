//! What my chats look like in numbers. Counted here, from what is stored on this PC.

use iced::widget::{column, container, mouse_area, opaque, row, scrollable, space, text};
use iced::{Bottom, Center, Color, Element, Fill};

use super::icon::{self, labeled};
use super::menu::card;
use super::veil::veil;
use super::{Msg, fill, local, one_line};
use crate::store::Stats;
use crate::theme::Colors;

pub fn view<'a>(stats: &'a Stats, blur: bool, c: Colors) -> Element<'a, Msg> {
    let title = |words: &'a str| text(words).size(15).color(c.accent);
    let bar = |width: f32, height: f32| container(space().width(width).height(height)).style(fill(c.accent, 4.0));
    let most = stats.people.first().map_or(1, |p| p.1).max(1) as f32;
    let people = column(stats.people.iter().map(|(name, count)| {
        row![container(veil(blur, c.text, one_line(name, 14.0))).width(150), bar((*count as f32 / most * 220.0).max(3.0), 14.0), text(*count).size(13)].spacing(10).align_y(Center).into()
    })).spacing(8);
    let busiest = stats.hours.iter().copied().max().unwrap_or(0).max(1) as f32;
    let hours = row(stats.hours.iter().enumerate().map(|(hour, count)| {
        column![bar(12.0, (*count as f32 / busiest * 90.0).max(2.0)), text(if hour % 6 == 0 { hour.to_string() } else { String::new() }).size(11)].spacing(4).width(16).align_x(Center).into()
    })).spacing(2).height(112).align_y(Bottom);
    let emoji = row(stats.emoji.iter().map(|(emoji, count)| column![text(emoji).size(26), text(*count).size(12)].spacing(4).align_x(Center).into())).spacing(18);
    let mut page = column![text(format!("You sent {} messages and received {} since {}.", stats.sent, stats.received, local(stats.since, "%d %B %Y"))).size(14)].spacing(14);
    if !stats.people.is_empty() {
        page = page.push(title("Who you talk to most")).push(people);
    }
    page = page.push(title("Your busiest hours")).push(hours);
    if !stats.emoji.is_empty() {
        page = page.push(title("Your most used emoji")).push(emoji);
    }
    let whole = column![
        text("Chat statistics").size(22),
        scrollable(page.width(Fill).padding(iced::Padding::ZERO.right(14))),
        text("Counted on this PC only, from the messages Waless has here.").size(12),
        container(labeled(icon::CLOSE, "Close", true, c, Msg::Stats(false))).align_right(Fill),
    ].spacing(16).padding(16);
    over(whole.into(), 500.0, Msg::Stats(false), c)
}

/// A card in the middle of the window; a click beside it closes it.
pub fn over<'a>(page: Element<'a, Msg>, width: f32, close: Msg, c: Colors) -> Element<'a, Msg> {
    let page = container(opaque(card(vec![page], width, c))).center(Fill).padding(24);
    opaque(mouse_area(page.style(fill(Color::BLACK.scale_alpha(0.55), 0.0))).on_press(close))
}
