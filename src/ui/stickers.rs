//! The panel under a chat for picking stickers and emoji.

use iced::widget::tooltip::Position;
use iced::widget::{button, column, container, row, scrollable, text, text_input};
use iced::{Center, Element, Fill, Size, Task};

use super::icon::{self, icon_button};
use super::smooth::smooth;
use super::{App, fill, note, picture, pill, row_style, to_end, write};
use crate::giphy::{self, Gif};
use crate::media::Pic;
use crate::settings::data_dir;
use crate::store::Sticker;
use crate::theme::Colors;
use crate::tray;
use crate::wa::Order;

/// Tabs after "Recent" and "Favorites": a sticker belongs to each whose emoji it is tagged with.
const MOODS: [(&str, &str); 6] = [
    ("❤️", "❤😍😘🥰💕💖💗💘💋😻🫶💞"),
    ("👋", "👋🙏🤝🙌👍🫡👌"),
    ("😄", "😀😃😄😁😆😂🤣😊🙂😎😜😹"),
    ("🙁", "😢😭😞😔🙁☹😥🥺😿💔"),
    ("😠", "😠😡🤬😤👿🖕"),
    ("🎉", "🎉🎂🥳🎁🎊🎈"),
];
/// How many are drawn at once, so opening the panel does not download the whole collection.
const SHOWN: usize = 60;

pub const EMOJI: &str = "😀 😃 😄 😁 😆 😅 😂 🤣 😊 🙂 🙃 😉 😌 😍 🥰 😘 😋 😛 😜 🤪 🤗 🤭 🤫 🤔 🤨 😐 😑 😶 😏 😒 🙄 😬 😴 🤤 😪 😷 🤒 🤕 🤢 🤮 🤧 🥵 🥶 😵 🤯 🤠 🥳 😎 🤓 😕 😟 🙁 😮 😯 😲 😳 🥺 😨 😰 😥 😢 😭 😱 😖 😣 😞 😓 😩 😫 🥱 😤 😡 😠 🤬 😈 👿 💀 💩 🤡 👻 👽 🤖 😺 😹 😻 🙈 🙉 🙊 👋 🤚 ✋ 👌 🤏 🤞 🤟 🤘 🤙 👈 👉 👆 👇 👍 👎 ✊ 👊 👏 🙌 👐 🤲 🤝 🙏 💪 👀 👶 👦 👧 👨 👩 👴 👵 🤦 🤷 💃 🕺 ❤️ 🧡 💛 💚 💙 💜 🖤 🤍 💔 💕 💞 💓 💗 💖 💘 💯 💢 💥 💫 💦 💤 🔥 ✨ ⭐ 🌙 ☀️ ⛅ 🌈 🌧️ ⚡ 🌹 🌸 🌻 🌴 🍀 🐶 🐱 🐭 🐰 🦊 🐻 🐼 🐯 🦁 🐮 🐷 🐸 🐵 🐔 🐧 🐦 🦋 🐢 🐍 🐟 🍎 🍌 🍉 🍇 🍓 🥑 🌶️ 🍞 🍳 🍔 🍟 🍕 🍜 🍚 🍣 🍰 🍫 🍬 🍿 🍺 ☕ 🍵 ⚽ 🏀 🏐 🎮 🎲 🎸 🎤 🎧 🎬 🎨 🏆 🥇 🚗 🏍️ 🚌 🚲 ✈️ 🚀 🏠 🏢 🏖️ ⛰️ 📱 💻 📷 💡 📚 ✏️ 📌 📎 🔑 🔒 💰 💸 🎁 🎂 🎉 🎊 🎈 ✅ ❌ ❓ ❗ ⏰ 🇮🇩";

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Face {
    Emoji,
    Gif,
    #[default]
    Sticker,
}

/// Quick GIF searches; the first lists what is popular.
const THEMES: [(&str, &str); 7] = [("📈", ""), ("😄", "happy"), ("😢", "sad"), ("❤️", "love"), ("👍", "thumbs up"), ("🏀", "sports"), ("📺", "tv")];

#[derive(Default)]
pub struct Panel {
    face: Face,
    gifs: Vec<Gif>,
    /// What the shown GIFs were searched with; empty for popular ones.
    asked: String,
    /// Being typed: a GIF search, or the GIPHY key.
    words: String,
    about: String,
    /// 0 for recent ones, 1 for favorites, then `MOODS`.
    tab: usize,
    search: String,
    list: Vec<Sticker>,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Toggle,
    Face(Face),
    Words(String),
    Key,
    Find(String),
    Found(String, Result<Vec<Gif>, String>),
    SendGif(Gif),
    Tab(usize),
    Search(String),
    Insert(&'static str),
    Send(String),
    Create,
    /// The chat it was made for, and the picture.
    Created(String, Option<std::path::PathBuf>),
}

/// Opens the panel at one face, or closes it when that face is already open.
pub fn show(app: &mut App, face: Face) -> Task<super::Msg> {
    match &app.panel {
        Some(panel) if panel.face == face => return update(app, Msg::Toggle),
        None => drop(update(app, Msg::Toggle)),
        _ => {}
    }
    update(app, Msg::Face(face))
}

pub fn update(app: &mut App, msg: Msg) -> Task<super::Msg> {
    match (msg, &mut app.panel) {
        (Msg::Toggle, Some(_)) => app.panel = None,
        (Msg::Toggle, None) => app.panel = Some(Panel { list: app.store.stickers().unwrap_or_default(), ..Default::default() }),
        (Msg::Face(face), Some(panel)) => {
            panel.face = face;
            if face == Face::Gif && panel.gifs.is_empty() && !app.settings.giphy.is_empty() {
                return find(app, String::new());
            }
        }
        (Msg::Words(words), Some(panel)) => panel.words = words,
        (Msg::Key, Some(panel)) => {
            let key = std::mem::take(&mut panel.words).trim().to_string();
            if !key.is_empty() {
                app.settings.giphy = key;
                if let Err(problem) = app.settings.save(&data_dir()) {
                    panel.about = format!("Could not save the key: {problem}");
                }
                return find(app, String::new());
            }
        }
        (Msg::Find(words), Some(_)) => return find(app, words),
        (Msg::Found(words, found), Some(panel)) if words == panel.asked => match found {
            Ok(gifs) => {
                panel.about = if gifs.is_empty() { "No GIF found.".into() } else { String::new() };
                panel.gifs = gifs;
            }
            Err(why) => {
                if why == giphy::BAD_KEY {
                    app.settings.giphy.clear();
                }
                panel.about = why;
            }
        },
        (Msg::SendGif(gif), _) => {
            if let Some(chat) = app.open.as_ref().map(|c| c.jid.clone())
                && app.ask(Order::Gif { chat, gif })
            {
                app.panel = None;
                return to_end();
            }
        }
        (Msg::Tab(tab), Some(panel)) => panel.tab = tab,
        (Msg::Search(words), Some(panel)) => panel.search = words,
        (Msg::Insert(emoji), _) => {
            app.draft.push_str(emoji);
            return write();
        }
        (Msg::Send(hash), _) => {
            if let Some(chat) = app.open.as_ref().map(|c| c.jid.clone())
                && app.order(Order::Sticker { chat, hash })
            {
                app.panel = None;
                return to_end();
            }
        }
        (Msg::Create, _) => {
            let Some(chat) = app.open.as_ref().map(|c| c.jid.clone()) else { return Task::none() };
            // The picker blocks, so it gets a thread of its own.
            let (tx, rx) = futures::channel::oneshot::channel();
            std::thread::spawn(move || tx.send(tray::pick(tray::PHOTO)));
            return Task::perform(rx, move |file| super::Msg::Panel(Msg::Created(chat.clone(), file.ok().flatten())));
        }
        (Msg::Created(chat, Some(file)), _) => {
            let here = app.open.as_ref().is_some_and(|open| open.jid == chat);
            if app.ask(Order::NewSticker { chat, file }) && here {
                app.panel = None;
                return to_end();
            }
        }
        _ => {}
    }
    Task::none()
}

fn find(app: &mut App, words: String) -> Task<super::Msg> {
    let Some(panel) = &mut app.panel else { return Task::none() };
    let words = words.trim().to_string();
    panel.asked = words.clone();
    panel.gifs.clear();
    panel.about = "Searching...".into();
    let (key, asked) = (app.settings.giphy.clone(), words.clone());
    Task::perform(async move { giphy::find(&key, &words) }, move |found| super::Msg::Panel(Msg::Found(asked.clone(), found)))
}

fn gifs<'a>(app: &'a App, panel: &'a Panel, c: Colors) -> Element<'a, super::Msg> {
    if app.settings.giphy.is_empty() {
        let ask = column![
            text("GIFs come from GIPHY, which asks every app for a key. Make a free one at developers.giphy.com (Create an App, then API) and paste it here. What you search for is sent to GIPHY.").size(14),
            row![text_input("Your GIPHY API key", &panel.words).on_input(Msg::Words).on_submit(Msg::Key).style(super::field(c, 10.0)).padding(9), pill("Save", true, c, Msg::Key)].spacing(8).align_y(Center),
            text(&panel.about).size(13),
        ].spacing(10).padding(16);
        return container(Element::from(ask).map(super::Msg::Panel)).height(300).into();
    }
    let tabs = THEMES.iter().map(|(face, words)| button(container(text(*face).size(18)).center(26)).padding(6).style(row_style(panel.asked == *words, c)).on_press(Msg::Find((*words).into())).into());
    let top = column![row(tabs).spacing(4), text_input("Search GIFs via GIPHY, then press Enter", &panel.words).on_input(Msg::Words).on_submit(Msg::Find(panel.words.clone())).style(super::field(c, 10.0)).padding(9)].spacing(8);
    let grid: Element<_> = if panel.gifs.is_empty() {
        note(&panel.about)
    } else {
        let all = panel.gifs.iter().map(|gif| {
            let size = Size::new((100.0 * gif.width as f32 / gif.height as f32).clamp(50.0, 220.0), 100.0);
            let face = picture(app, Pic::Gif { id: gif.id.clone(), url: gif.small.clone() }, size, false);
            button(face).padding(4).style(row_style(false, c)).on_press(super::Msg::Panel(Msg::SendGif(gif.clone()))).into()
        });
        smooth(scrollable(container(row(all).wrap()).width(Fill)).height(Fill))
    };
    column![Element::from(top).map(super::Msg::Panel), container(grid).height(Fill)].spacing(8).height(300).into()
}

fn matching<'a>(list: &'a [Sticker], tab: usize, search: &str) -> Vec<&'a Sticker> {
    let search = search.trim().to_lowercase();
    let fits = |s: &&Sticker| {
        s.tags.to_lowercase().contains(&search)
            && match tab {
                0 => s.used > 0 || !search.is_empty(),
                1 => s.favorite,
                n => MOODS[n - 2].1.chars().any(|emoji| s.tags.contains(emoji)),
            }
    };
    list.iter().filter(fits).take(SHOWN).collect()
}

pub fn view<'a>(app: &'a App, panel: &'a Panel, c: Colors) -> Element<'a, super::Msg> {
    let kinds = row([("Emoji", Face::Emoji), ("GIF", Face::Gif), ("Stickers", Face::Sticker)].map(|(name, face)| pill(name, panel.face == face, c, Msg::Face(face)))).spacing(6);
    let body: Element<_> = if panel.face == Face::Gif {
        gifs(app, panel, c)
    } else if panel.face == Face::Emoji {
        let all = EMOJI.split(' ').map(|e| button(container(text(e).size(24)).center(34)).padding(3).style(row_style(false, c)).on_press(super::Msg::Panel(Msg::Insert(e))).into());
        smooth(scrollable(container(row(all).wrap()).width(Fill)).height(300))
    } else {
        let tab = |i: usize, face: Element<'a, Msg>| button(container(face).center(26)).padding(6).style(row_style(panel.tab == i, c)).on_press(Msg::Tab(i)).into();
        let mut tabs = vec![
            icon_button(icon::STATUS, "Recent", panel.tab == 0, c, Position::Top, Msg::Tab(0)),
            icon_button(icon::STAR, "Favorites", panel.tab == 1, c, Position::Top, Msg::Tab(1)),
        ];
        tabs.extend(MOODS.iter().enumerate().map(|(i, (face, _))| tab(i + 2, text(*face).size(18).into())));
        tabs.push(icon_button(icon::PLUS, "Make a sticker from a picture", false, c, Position::Top, Msg::Create));
        let top: Element<_> = column![row(tabs).spacing(4).align_y(Center), text_input("Search your stickers", &panel.search).on_input(Msg::Search).style(super::field(c, 10.0)).padding(9)].spacing(8).into();
        let shown = matching(&panel.list, panel.tab, &panel.search);
        let grid: Element<_> = if shown.is_empty() {
            note(match panel.tab {
                _ if !panel.search.trim().is_empty() => "No sticker matches. Only stickers that carry a name or emoji can be found.",
                0 => "Stickers you send or receive appear here.",
                1 => "Stickers you mark as favorite on your phone appear here.",
                _ => "Stickers tagged with this mood appear here.",
            })
        } else {
            let all = shown.into_iter().map(|s| {
                button(picture(app, Pic::Sticker(s.hash.clone()), Size::new(84.0, 84.0), false)).padding(6).style(row_style(false, c)).on_press(super::Msg::Panel(Msg::Send(s.hash.clone()))).into()
            });
            smooth(scrollable(container(row(all).wrap()).width(Fill)).height(Fill))
        };
        column![top.map(super::Msg::Panel), container(grid).height(Fill)].spacing(8).height(300).into()
    };
    container(column![body, Element::from(kinds).map(super::Msg::Panel)].spacing(8).align_x(Center)).padding(10).width(Fill).style(fill(c.panel, 0.0)).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_and_search_choose_stickers() {
        let sticker = |hash: &str, favorite, used, tags: &str| Sticker { hash: hash.into(), favorite, used, tags: tags.into() };
        let list = [sticker("a", false, 9, "Cats 😂"), sticker("b", true, 0, "❤️"), sticker("c", false, 5, "")];
        let names = |tab, search| matching(&list, tab, search).iter().map(|s| s.hash.as_str()).collect::<String>();
        assert_eq!((names(0, ""), names(1, ""), names(2, ""), names(4, "")), ("ac".into(), "b".into(), "b".into(), "a".into()));
        assert_eq!((names(0, "cats"), names(1, "cats")), ("a".into(), "".into()));
        assert_eq!(names(6, ""), "");
    }
}
