//! The menu behind the + beside the message box, and its pages for a contact and a poll.

use iced::widget::{checkbox, column, container, mouse_area, row, scrollable, space, stack, text, text_input};
use iced::{Bottom, Center, Color, Element, Fill, Left, Task, color};

use super::icon::{self, labeled};
use super::menu::{card, line};
use super::{App, attaching, field, one_line, row_style, stickers, to_end, write};
use crate::media::File;
use crate::store::Chat;
use crate::theme::Colors;
use crate::tray;
use crate::wa::Order;

/// As many answers as WhatsApp allows.
const ANSWERS: usize = 12;

pub enum Page {
    Main,
    Contact { search: String, found: Vec<Chat>, picked: Option<Chat> },
    Poll { question: String, answers: Vec<String>, many: bool },
}

#[derive(Debug, Clone)]
pub enum Msg {
    Toggle,
    Media,
    Document,
    Audio,
    Camera,
    Contact,
    Poll,
    Sticker,
    Search(String),
    Pick(Chat),
    SendContact,
    Question(String),
    Answer(usize, String),
    Many(bool),
    SendPoll,
}

pub fn update(app: &mut App, msg: Msg) -> Task<super::Msg> {
    let Some(chat) = app.open.as_ref().map(|c| c.jid.clone()) else { return Task::none() };
    let pick = |what, plain| attaching(chat.clone(), move || tray::pick(what).map(|path| File { path, plain }).into_iter().collect());
    match (msg, &mut app.adding) {
        (Msg::Toggle, Some(_)) => {
            app.adding = None;
            return write();
        }
        (Msg::Toggle, None) => {
            app.panel = None;
            app.adding = Some(Page::Main);
        }
        (Msg::Media, _) => {
            app.adding = None;
            return pick(tray::MEDIA, false);
        }
        (Msg::Document, _) => {
            app.adding = None;
            return pick(tray::ANY, true);
        }
        (Msg::Audio, _) => {
            app.adding = None;
            return pick(tray::AUDIO, false);
        }
        (Msg::Camera, _) => {
            app.adding = None;
            app.notice = "Take a photo or video in the Camera app. It is added here by itself.".into();
            return attaching(chat, || tray::camera().map(|path| File { path, plain: false }).into_iter().collect());
        }
        (Msg::Sticker, _) => {
            app.adding = None;
            return stickers::update(app, stickers::Msg::Create);
        }
        (Msg::Contact, _) => {
            app.adding = Some(Page::Contact { search: String::new(), found: app.store.contacts("").unwrap_or_default(), picked: None });
            return iced::widget::operation::focus("adding");
        }
        (Msg::Poll, _) => {
            app.adding = Some(Page::Poll { question: String::new(), answers: vec![String::new(); 2], many: true });
            return iced::widget::operation::focus("adding");
        }
        (Msg::Search(words), Some(Page::Contact { search, found, .. })) => {
            *found = app.store.contacts(words.trim()).unwrap_or_default();
            *search = words;
        }
        (Msg::Pick(who), Some(Page::Contact { picked, .. })) => *picked = Some(who),
        (Msg::SendContact, Some(Page::Contact { picked: Some(who), .. })) => {
            let order = Order::Contact { chat, name: who.name.clone(), jid: who.jid.clone() };
            return send(app, order);
        }
        (Msg::Question(words), Some(Page::Poll { question, .. })) => *question = words,
        (Msg::Answer(i, words), Some(Page::Poll { answers, .. })) => {
            if let Some(answer) = answers.get_mut(i) {
                *answer = words;
            }
            // There is always an empty line for one more.
            if answers.last().is_some_and(|last| !last.trim().is_empty()) && answers.len() < ANSWERS {
                answers.push(String::new());
            }
        }
        (Msg::Many(on), Some(Page::Poll { many, .. })) => *many = on,
        (Msg::SendPoll, Some(Page::Poll { question, answers, many })) => {
            let many = *many;
            if let Ok((question, answers)) = poll(question, answers) {
                return send(app, Order::Poll { chat, question, answers, many });
            }
        }
        _ => {}
    }
    Task::none()
}

fn send(app: &mut App, order: Order) -> Task<super::Msg> {
    // What was typed stays when it could not be handed over.
    if app.ask(order) {
        app.adding = None;
        return Task::batch([to_end(), write()]);
    }
    Task::none()
}

/// The question and answers as they are sent, or what is missing.
fn poll(question: &str, answers: &[String]) -> Result<(String, Vec<String>), &'static str> {
    let answers: Vec<String> = answers.iter().map(|a| a.trim().to_string()).filter(|a| !a.is_empty()).collect();
    if question.trim().is_empty() {
        Err("Type a question.")
    } else if answers.len() < 2 {
        Err("Give at least two answers.")
    } else if (1..answers.len()).any(|i| answers[..i].contains(&answers[i])) {
        Err("Two answers are the same.")
    } else {
        Ok((question.trim().into(), answers))
    }
}

/// Lies over the conversation, just above the + button; a click beside it closes it.
pub fn view<'a>(page: &'a Page, c: Colors) -> Element<'a, super::Msg> {
    let entry = |code, tint: Color, name, msg| {
        let line = row![icon::icon(code, 18.0).color(tint), text(name).size(15)].spacing(14).height(Fill).align_y(Center);
        iced::widget::button(line).padding([0, 12]).width(Fill).height(42).style(row_style(false, c)).on_press(msg).into()
    };
    let (rows, width): (Vec<Element<Msg>>, f32) = match page {
        Page::Main => (
            vec![
                entry(icon::DOCUMENT, color!(0x7f66ff), "Document", Msg::Document),
                entry(icon::PHOTO, color!(0x2f80ed), "Photos & videos", Msg::Media),
                entry(icon::CAMERA, color!(0xff2e74), "Camera", Msg::Camera),
                entry(icon::AUDIO, color!(0xfa6533), "Audio", Msg::Audio),
                entry(icon::PERSON, color!(0x1e9bd7), "Contact", Msg::Contact),
                entry(icon::POLL, color!(0xf0a020), "Poll", Msg::Poll),
                entry(icon::STICKER, color!(0x12a57c), "New sticker", Msg::Sticker),
            ],
            220.0,
        ),
        Page::Contact { search, found, picked } => {
            let people = found.iter().map(|who| {
                let on = picked.as_ref().is_some_and(|p| p.jid == who.jid);
                let line = row![one_line(&who.name, 15.0), icon::icon(if on { icon::CHECKED } else { icon::UNCHECKED }, 15.0)].spacing(8).align_y(Center);
                iced::widget::button(line).padding([10, 12]).width(Fill).style(row_style(on, c)).on_press(Msg::Pick(who.clone())).into()
            });
            let list: Element<Msg> = if found.is_empty() { container(text("No contact found.").size(14)).padding(12).into() } else { scrollable(column(people)).height(300).into() };
            let ask = text_input("Send which contact?", search).id("adding").on_input(Msg::Search).style(field(c, 10.0)).padding(10);
            let mut rows = vec![ask.into(), space().height(6).into(), list];
            if let Some(who) = picked {
                rows.push(line(c));
                rows.push(container(row![one_line(&who.name, 14.0), labeled(icon::SEND, "Send", true, c, Msg::SendContact)].spacing(8).align_y(Center)).padding([8, 4]).into());
            }
            (rows, 320.0)
        }
        Page::Poll { question, answers, many } => {
            let mut form = column![text("New poll").size(17), text_input("Ask a question", question).id("adding").on_input(Msg::Question).style(field(c, 10.0)).padding(10)].spacing(8);
            for (i, answer) in answers.iter().enumerate() {
                form = form.push(text_input(if i < 2 { "Answer" } else { "One more answer" }, answer).on_input(move |words| Msg::Answer(i, words)).style(field(c, 10.0)).padding(9));
            }
            form = form.push(checkbox(*many).label("Allow several answers").text_size(14).on_toggle(Msg::Many));
            form = form.push(match poll(question, answers) {
                Ok(_) => labeled(icon::SEND, "Send poll", true, c, Msg::SendPoll),
                Err(why) => text(why).size(13).into(),
            });
            (vec![scrollable(form.padding(8)).into()], 340.0)
        }
    };
    let away = mouse_area(space().width(Fill).height(Fill)).on_press(Msg::Toggle).on_right_press(Msg::Toggle);
    let whole = stack![iced::widget::opaque(away), container(iced::widget::opaque(card(rows, width, c))).width(Fill).height(Fill).align_x(Left).align_y(Bottom).padding(10)];
    Element::from(whole).map(super::Msg::Adding)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_poll_needs_a_question_and_two_different_answers() {
        let try_with = |question: &str, answers: &[&str]| poll(question, &answers.iter().map(|a| a.to_string()).collect::<Vec<_>>());
        assert!(try_with(" ", &["a", "b"]).is_err());
        assert!(try_with("When?", &["a", " "]).is_err());
        assert!(try_with("When?", &["a", "a ", "b"]).is_err());
        assert_eq!(try_with(" When? ", &["a ", "", "b", ""]).unwrap(), ("When?".into(), vec!["a".into(), "b".into()]));
    }
}
