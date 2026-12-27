//! Someone's status updates over the whole window, one after another.

use futures::{SinkExt, Stream};
use iced::widget::image::{FilterMethod, Handle};
use iced::widget::{button, column, container, image, opaque, row, space, stack, text, text_input};
use iced::{Border, Center, Color, ContentFit, Element, Fill, FillPortion, Task, window};
use iced::widget::tooltip::Position;

use super::icon::{self, icon_button};
use super::{App, BACKGROUNDS, LARGE, avatar, day, fill, handle, load, local, rgb};
use crate::media::{self, Cached, Pic, Pixels};
use crate::settings::here;
use crate::store::{self, Kind, Message, Poster};
use crate::theme::{Colors, presets};
use crate::video::{Margins, Now, Player};
use crate::wa::{self, Order};

const ROOM: Margins = Margins { top: 92.0, bottom: 118.0, side: 76.0 };
const TICK: u32 = 100;
/// How long a text or photo stays.
const STAY: u32 = 6000;
const QUICK: [&str; 5] = ["❤️", "😂", "😮", "😢", "🙏"];

pub struct Story {
    poster: Poster,
    items: Vec<Message>,
    at: usize,
    elapsed: u32,
    length: u32,
    /// Nothing counts down until the photo or video is really there.
    ready: bool,
    pub paused: bool,
    muted: bool,
    photo: Option<Handle>,
    backdrop: Option<Handle>,
    player: Option<Player>,
    reply: String,
    notice: &'static str,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Tick,
    Step(i32),
    Pause,
    Mute,
    Close,
    Photo(String, Option<Pixels>),
    /// The main window's handle, for the video with this id.
    Window(String, u64),
    Reply(String),
    Send(String),
}

/// A steady beat that ends by itself when nobody listens.
pub fn ticks() -> impl Stream<Item = Msg> {
    let (mut tx, rx) = futures::channel::mpsc::channel(1);
    std::thread::spawn(move || {
        while futures::executor::block_on(tx.send(Msg::Tick)).is_ok() {
            std::thread::sleep(std::time::Duration::from_millis(TICK.into()));
        }
    });
    rx
}

impl Story {
    fn item(&self) -> &Message {
        &self.items[self.at]
    }

    fn pic(&self) -> Option<Pic> {
        let (chat, id) = (store::STATUS.to_string(), self.item().id.clone());
        match self.item().kind {
            Kind::Photo | Kind::Sticker => Some(Pic::Media { chat, id }),
            Kind::Video => Some(Pic::Video { chat, id }),
            Kind::Text | Kind::File => None,
        }
    }

    /// Says what went wrong, and moves on after a while.
    fn fail(&mut self, why: &'static str) {
        self.player = None;
        self.notice = why;
        (self.ready, self.elapsed, self.length) = (true, 0, STAY);
    }

    fn pause(&mut self, pause: bool) {
        self.paused = pause;
        if let Some(player) = &self.player {
            player.pause(pause);
        }
    }

    pub fn resized(&mut self) {
        if let Some(player) = &mut self.player {
            player.place();
        }
    }
}

pub fn open(app: &mut App, poster: Poster) -> Task<super::Msg> {
    let items = app.store.status_of(&poster.jid, jiff::Timestamp::now().as_second()).unwrap_or_default();
    if items.is_empty() {
        app.story = None;
        return Task::none();
    }
    app.order(Order::Seen(poster.jid.clone()));
    app.story = Some(Story {
        at: items.iter().position(|m| m.status < store::READ).unwrap_or(0),
        poster,
        items,
        elapsed: 0,
        length: STAY,
        ready: false,
        paused: false,
        muted: app.story.as_ref().is_some_and(|s| s.muted),
        photo: None,
        backdrop: None,
        player: None,
        reply: String::new(),
        notice: "",
    });
    show(app)
}

fn show(app: &mut App) -> Task<super::Msg> {
    let Some(story) = &mut app.story else { return Task::none() };
    (story.elapsed, story.length, story.ready, story.paused) = (0, STAY, story.item().kind == Kind::Text, false);
    (story.photo, story.player, story.notice) = (None, None, "");
    story.reply.clear(); // it was for the one before
    let small = app.store.media(store::STATUS, &story.item().id).and_then(|m| wa::thumbnail(&m));
    // So few pixels that stretching them over the window is the blur.
    story.backdrop = small.and_then(|jpeg| media::decode(&jpeg, 12)).map(handle);
    fetch(app)
}

/// Shows the current photo or video, downloading it first if needed.
fn fetch(app: &mut App) -> Task<super::Msg> {
    let Some(story) = &app.story else { return Task::none() };
    let (Some(pic), id) = (story.pic(), story.item().id.clone()) else { return Task::none() };
    match pic.cached() {
        Cached::Yes if matches!(pic, Pic::Video { .. }) => {
            window::latest().and_then(window::raw_id::<super::Msg>).map(move |window| super::Msg::Story(Msg::Window(id.clone(), window)))
        }
        Cached::Yes => Task::perform(here(move || load(&pic, LARGE)), move |p| super::Msg::Story(Msg::Photo(id.clone(), p))),
        Cached::No if app.order(Order::Fetch(pic)) => Task::none(),
        _ => {
            if let Some(story) = &mut app.story {
                story.fail("Could not load this one. It may be gone, or Waless is offline.");
            }
            Task::none()
        }
    }
}

/// A download ended; true when it was the one on screen.
pub fn fetched(app: &mut App, pic: &Pic) -> Option<Task<super::Msg>> {
    let story = app.story.as_mut()?;
    if story.pic().as_ref() != Some(pic) || story.ready {
        return None;
    }
    if matches!(pic.cached(), Cached::Yes) {
        return Some(fetch(app));
    }
    story.fail("Could not load this one. It may be gone, or Waless is offline.");
    Some(Task::none())
}

pub fn update(app: &mut App, msg: Msg) -> Task<super::Msg> {
    let scale = f32::from(app.settings.size) / 100.0;
    let Some(story) = &mut app.story else { return Task::none() };
    match msg {
        Msg::Tick => {
            if let Some(player) = &mut story.player {
                match player.now() {
                    // The player gives no reason, so a video that never starts counts as unplayable.
                    Now::Loading => {
                        story.elapsed += TICK;
                        if story.elapsed > 10_000 {
                            story.fail("Windows could not play this video.");
                        }
                    }
                    Now::At(at, length) => (story.ready, story.elapsed, story.length) = (true, at, length.max(1)),
                    Now::Ended => return update(app, Msg::Step(1)),
                }
            } else if story.ready && !story.paused {
                story.elapsed += TICK;
                if story.elapsed >= story.length {
                    return update(app, Msg::Step(1));
                }
            }
        }
        Msg::Step(by) => {
            if let Some(at) = story.at.checked_add_signed(by as isize).filter(|at| *at < story.items.len()) {
                story.at = at;
                return show(app);
            }
            // Past either end: the person before or after.
            let others: Vec<_> = app.posters.iter().filter(|p| p.jid != store::STATUS).collect();
            let here = others.iter().position(|p| p.jid == story.poster.jid);
            let next = here.and_then(|i| i.checked_add_signed(by as isize)).and_then(|i| others.get(i)).map(|p| (*p).clone());
            match next {
                Some(poster) => return open(app, poster),
                None if by > 0 => app.story = None,
                None => {}
            }
        }
        Msg::Pause => story.pause(!story.paused),
        Msg::Mute => {
            story.muted = !story.muted;
            if let Some(player) = &story.player {
                player.mute(story.muted);
            }
        }
        Msg::Close => app.story = None,
        Msg::Photo(id, photo) if id == story.item().id => match photo {
            Some(photo) => (story.photo, story.ready) = (Some(handle(photo)), true),
            None => story.fail("This photo cannot be shown."),
        },
        Msg::Window(id, window) if id == story.item().id => {
            let room = Margins { top: ROOM.top * scale, bottom: ROOM.bottom * scale, side: ROOM.side * scale };
            let path = story.pic().map(|pic| pic.path()).unwrap_or_default();
            match Player::open(window, &path, room, story.muted) {
                Ok(player) => {
                    story.player = Some(player);
                    story.pause(story.paused);
                }
                Err(_) => story.fail("Windows could not play this video."),
            }
        }
        Msg::Photo(..) | Msg::Window(..) => {}
        Msg::Reply(words) => {
            // It should not run on while I am writing.
            if story.paused == words.is_empty() {
                story.pause(!words.is_empty());
            }
            story.reply = words;
        }
        Msg::Send(words) => {
            let (to, id) = (story.poster.jid.clone(), story.item().id.clone());
            let words = words.trim().to_string();
            if words.is_empty() {
                return Task::none();
            }
            let sent = app.order(Order::Reply { to, id, text: words });
            if let Some(story) = &mut app.story {
                story.notice = if sent { "Reply sent to their chat." } else { "Not connected, so the reply was not sent." };
                if sent {
                    story.reply.clear();
                    story.pause(false);
                }
            }
        }
    }
    Task::none()
}

pub fn view<'a>(app: &'a App, story: &'a Story) -> Element<'a, super::Msg> {
    // Photos look best on dark, whatever the theme.
    let c = Colors { accent: app.colors().accent, ..presets()[1].colors() };
    let item = story.item();
    let tool = |code, name, msg| icon_button(code, name, false, c, Position::Bottom, super::Msg::Story(msg));

    let bars = row(story.items.iter().enumerate().map(|(i, _)| {
        let done = match i.cmp(&story.at) {
            std::cmp::Ordering::Less => 1000,
            std::cmp::Ordering::Equal => (u64::from(story.elapsed) * 1000 / u64::from(story.length)).min(1000) as u16,
            std::cmp::Ordering::Greater => 0,
        };
        let done = if story.ready || i != story.at { done } else { 0 };
        let mut bar = row![].width(Fill);
        if done > 0 {
            bar = bar.push(container(space()).width(FillPortion(done)).height(3).style(fill(Color::WHITE, 2.0)));
        }
        if done < 1000 {
            bar = bar.push(container(space()).width(FillPortion(1000 - done)).height(3).style(fill(Color::WHITE.scale_alpha(0.35), 2.0)));
        }
        bar.into()
    })).spacing(4);
    let mut tools = row![].spacing(6);
    tools = tools.push(if story.paused { tool(icon::PLAY, "Play", Msg::Pause) } else { tool(icon::PAUSE, "Pause", Msg::Pause) });
    if item.kind == Kind::Video {
        tools = tools.push(if story.muted { tool(icon::MUTED, "Sound on", Msg::Mute) } else { tool(icon::SOUND, "Sound off", Msg::Mute) });
    }
    tools = tools.push(tool(icon::CLOSE, "Close", Msg::Close));
    let who = column![
        text(&story.poster.name).size(16).wrapping(text::Wrapping::None),
        text(format!("{} at {}", day(item.time), local(item.time, "%H:%M"))).size(13),
    ];
    let top = column![bars, row![avatar(app, &story.poster.jid, &story.poster.name, 40, c), container(who).width(Fill).clip(true), tools].spacing(12).align_y(Center)]
        .spacing(12)
        .max_width(620);

    let caption = match item.kind {
        Kind::Photo => item.text.strip_prefix("📷 Photo: "),
        Kind::Video => item.text.strip_prefix("🎬 Video: "),
        _ => None,
    };
    let middle: Element<_> = if !story.notice.is_empty() && story.photo.is_none() && story.player.is_none() && item.kind != Kind::Text {
        text(story.notice).into()
    } else if let Some(photo) = &story.photo {
        image(photo.clone()).content_fit(ContentFit::Contain).into()
    } else if item.kind == Kind::Text {
        let color = item.id.bytes().map(usize::from).sum::<usize>() % BACKGROUNDS.len();
        container(text(&item.text).size(26).center()).center(Fill).max_width(460).padding(28).clip(true).style(fill(rgb(BACKGROUNDS[color]), 14.0)).into()
    } else {
        text("Loading...").into()
    };
    let arrow = |code, name, by| container(tool(code, name, Msg::Step(by))).center_x(ROOM.side).center_y(Fill);
    let middle = row![arrow(icon::LEFT, "Previous", -1), container(middle).center(Fill), arrow(icon::RIGHT, "Next", 1)].height(Fill);

    let below = if story.notice.is_empty() { caption.unwrap_or_default() } else { story.notice };
    let mut reply = row![
        text_input("Type a reply", &story.reply)
            .on_input(|words| super::Msg::Story(Msg::Reply(words)))
            .on_submit(super::Msg::Story(Msg::Send(story.reply.clone())))
            .style(super::field(c, 10.0))
            .padding(11)
    ]
    .spacing(6)
    .align_y(Center);
    if story.reply.trim().is_empty() {
        reply = reply.extend(QUICK.map(|emoji| {
            button(text(emoji).size(20))
                .padding([6, 8])
                .style(super::row_style(false, c))
                .on_press(super::Msg::Story(Msg::Send(emoji.into())))
                .into()
        }));
    } else {
        reply = reply.push(icon_button(icon::SEND, "Send", true, c, Position::Top, super::Msg::Story(Msg::Send(story.reply.clone()))));
    }
    let bottom = column![container(text(below).size(15).center()).center_x(Fill).center_y(44).clip(true), reply].spacing(8).max_width(620);

    let page = column![
        container(top).center_x(Fill).padding([14, 16]).height(ROOM.top),
        middle,
        container(bottom).center_x(Fill).padding([6, 16]).height(ROOM.bottom),
    ];
    let shade = if story.backdrop.is_some() { 0.62 } else { 0.0 };
    let page = container(page).width(Fill).height(Fill).style(move |_| container::Style {
        text_color: Some(Color::WHITE),
        background: Some(Color::from_rgb8(0x14, 0x14, 0x1a).scale_alpha(if shade > 0.0 { shade } else { 1.0 }).into()),
        border: Border::default(),
        ..Default::default()
    });
    let mut layers = stack![];
    if let Some(back) = &story.backdrop {
        layers = layers.push(image(back.clone()).width(Fill).height(Fill).content_fit(ContentFit::Fill).filter_method(FilterMethod::Linear));
    }
    opaque(layers.push(page))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_does_not_move_to_the_next_status() {
        let dir = std::env::temp_dir().join(format!("waless-story-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = store::Store::open(&dir).unwrap();
        let (jid, now) = ("7@s.whatsapp.net", jiff::Timestamp::now().as_second());
        for (id, time) in [("a", now - 9), ("b", now - 5)] {
            store.add(store::STATUS, &Message { id: id.into(), sender: jid.into(), text: id.into(), time, ..Default::default() }, false).unwrap();
        }
        let mut app = super::super::new(0, store, Default::default());
        let poster = app.store.posters(now).unwrap().remove(0);
        let _ = open(&mut app, poster);
        let _ = update(&mut app, Msg::Reply("nice".into()));
        assert_eq!((app.story.as_ref().unwrap().at, app.story.as_ref().unwrap().reply.as_str()), (0, "nice"));
        let _ = update(&mut app, Msg::Step(1));
        assert_eq!((app.story.as_ref().unwrap().at, app.story.as_ref().unwrap().reply.as_str()), (1, ""));
        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
