use std::path::PathBuf;

use iced::widget::{button, checkbox, column, container, row, scrollable, slider, space, text, text_input};
use iced::{Border, Center, Element, Fill};

use iced::widget::tooltip::Position;

use super::fill;
use super::keys::{KEYS, written};
use super::icon::{self, icon, icon_button, labeled};
use crate::settings::{Settings, demo, root};
use crate::sound;
use crate::theme::{self, Colors, Hex, ROLES, Theme, presets};

const SWATCHES: [u32; 12] = [
    0xffffff, 0xd9d5e8, 0x6f6a85, 0x191822, 0xe5484d, 0xf08c3a, 0xf2cd4b, 0x4cb782, 0x2aa7b8, 0x4f86f7, 0x7c5cff, 0xe05fa8,
];

/// What the page is showing that is not itself a setting.
pub struct Page {
    role: usize,
    hex: String,
    name: String,
    /// A quick reply being written.
    reply: (String, String),
    reply_notice: &'static str,
    sound_notice: &'static str,
    notice: String,
    /// Log out was pressed once and waits for a second press.
    confirm: bool,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Use(Theme),
    Delete(String),
    Role(usize),
    Channel(usize, u8),
    Store,
    Hex(String),
    Pick(Hex),
    Name(String),
    SaveTheme,
    Reset,
    Size(i16),
    Notify(bool),
    /// Handled by the window, which answers with `Sound`.
    PickSound,
    /// The file I picked, or nothing for the sound of Windows.
    Sound(Option<PathBuf>),
    PlaySound,
    Tray(bool),
    AskLogOut(bool),
    /// Handled by the window.
    News,
    AddAccount,
    Stats,
    /// Handled by the window: the theme of this account, or nothing for the one above.
    AccountTheme(Option<String>),
    ReplyName(String),
    ReplyWords(String),
    SaveReply,
    DeleteReply(String),
    Blur(bool),
    /// Handled by the window, which owns the connection.
    LogOut,
}

impl Msg {
    /// Changes the colors all accounts share.
    pub fn recolors(&self) -> bool {
        matches!(self, Self::Use(_) | Self::Channel(..) | Self::Pick(_) | Self::Hex(_) | Self::Reset)
    }
}

impl Page {
    pub fn new(settings: &Settings) -> Self {
        Self { role: 3, hex: settings.theme.colors[3].into(), name: String::new(), reply: Default::default(), reply_notice: "", sound_notice: "", notice: String::new(), confirm: false }
    }

    pub fn update(&mut self, settings: &mut Settings, msg: Msg) {
        self.notice.clear();
        let mut store = true;
        let typing = matches!(msg, Msg::Hex(_) | Msg::Name(_));
        match msg {
            Msg::Use(theme) => settings.theme = theme,
            Msg::Delete(name) => settings.delete_theme(&name),
            Msg::Role(role) => self.role = role,
            Msg::Channel(i, value) => {
                let color = &mut settings.theme.colors[self.role];
                *color = color.with_channel(i, value);
                store = false; // stored once, when the slider is released
            }
            Msg::Store => {}
            Msg::Hex(typed) => {
                if let Ok(color) = Hex::try_from(typed.clone()) {
                    settings.theme.colors[self.role] = color;
                } else {
                    store = false;
                }
                self.hex = typed;
            }
            Msg::Pick(color) => settings.theme.colors[self.role] = color,
            Msg::Name(name) => {
                self.name = name;
                store = false;
            }
            Msg::SaveTheme => match settings.save_theme(&self.name) {
                Ok(()) => {
                    self.notice = format!("Saved \"{}\".", settings.theme.name);
                    self.name.clear();
                }
                Err(why) => {
                    self.notice = why.into();
                    store = false;
                }
            },
            Msg::Reset => settings.reset(),
            Msg::AskLogOut(ask) => {
                self.confirm = ask;
                store = false;
            }
            Msg::LogOut => {
                self.confirm = false;
                store = false;
            }
            Msg::News | Msg::AddAccount | Msg::Stats | Msg::AccountTheme(_) => store = false,
            Msg::ReplyName(name) => (self.reply.0, store) = (name, false),
            Msg::ReplyWords(words) => (self.reply.1, store) = (words, false),
            Msg::SaveReply => match settings.save_reply(&self.reply.0, &self.reply.1) {
                Ok(()) => (self.reply, self.reply_notice) = (Default::default(), ""),
                Err(why) => (self.reply_notice, store) = (why, false),
            },
            Msg::DeleteReply(name) => settings.replies.retain(|(n, _)| *n != name),
            Msg::Blur(on) => settings.blur = on,
            Msg::Notify(on) => settings.notify = on,
            Msg::PickSound => store = false,
            Msg::PlaySound => {
                sound::play(&settings.sound);
                store = false;
            }
            Msg::Sound(None) => (settings.sound, self.sound_notice) = (String::new(), ""),
            Msg::Sound(Some(file)) => match sound::keep(&file, &root()) {
                Ok(name) => {
                    (settings.sound, self.sound_notice) = (name, "");
                    sound::play(&settings.sound);
                }
                Err(why) => (self.sound_notice, store) = (why, false),
            },
            Msg::Tray(on) => settings.tray = on,
            Msg::Size(step) => settings.size = settings.size.saturating_add_signed(step).clamp(80, 150),
        }
        // A half-typed code stays as typed; everything else shows the color in use.
        if !typing {
            self.hex = settings.theme.colors[self.role].into();
        }
        if store && let Err(error) = settings.save(&root()) {
            self.notice = format!("Could not save settings: {error}");
        }
    }

    pub fn view<'a>(&'a self, s: &'a Settings, account: &'a str, look: Option<&str>, online: bool, c: Colors) -> Element<'a, Msg> {
        let cards = presets().into_iter().map(|t| (t, false)).chain(s.saved.iter().map(|t| (t.clone(), true)));
        let themes = row(cards.map(|(t, own)| card(t, own, s, c))).spacing(10).wrap();

        let roles = column((0..ROLES.len()).map(|i| {
            button(row![swatch(s.theme.colors[i], 22.0, c), text(ROLES[i])].spacing(10).align_y(Center))
                .width(Fill)
                .padding(7)
                .style(super::row_style(self.role == i, c))
                .on_press(Msg::Role(i))
                .into()
        }));
        let color = s.theme.colors[self.role];
        let channel = |label, i| {
            row![
                text(label).width(48),
                slider(0..=255, color.channel(i), move |v| Msg::Channel(i, v)).on_release(Msg::Store),
                text(color.channel(i)).width(32),
            ]
            .spacing(10)
            .align_y(Center)
        };
        let editor = column![
            text(ROLES[self.role]).size(17),
            row(SWATCHES.map(|v| button(swatch(Hex(v), 24.0, c)).padding(0).style(button::text).on_press(Msg::Pick(Hex(v))).into()))
                .spacing(6)
                .wrap(),
            channel("Red", 0),
            channel("Green", 1),
            channel("Blue", 2),
            row![text("Code").width(48), text_input("#5b3fd6", &self.hex).on_input(Msg::Hex).style(super::field(c, 8.0)).padding(8).width(120)].spacing(10).align_y(Center),
        ]
        .spacing(10);

        let bad = s.theme.unreadable();
        let mut colors = column![
            row![container(roles).width(190), container(editor).width(Fill)].spacing(24),
            preview(c),
        ]
        .spacing(14);
        if !bad.is_empty() {
            colors = colors.push(text(format!("Text is hard to read on: {}.", bad.join(", "))));
        }
        let mut save = row![
            text_input("Name this theme", &self.name).on_input(Msg::Name).on_submit(Msg::SaveTheme).style(super::field(c, 8.0)).padding(8).width(200),
            labeled(icon::SAVE, "Save theme", true, c, Msg::SaveTheme),
        ]
        .spacing(8)
        .align_y(Center);
        if s.edited() {
            save = save.push(labeled(icon::UNDO, "Undo changes", false, c, Msg::Reset));
        }
        colors = colors.push(save).push(text(&self.notice).size(13));

        let size = row![
            icon_button(icon::MINUS, "Smaller", false, c, Position::Top, Msg::Size(-10)),
            text(format!("{}%", s.size)).width(56).center(),
            icon_button(icon::PLUS, "Larger", false, c, Position::Top, Msg::Size(10)),
        ]
        .spacing(8)
        .align_y(Center);

        let own = !s.sound.is_empty();
        let ding = row![
            super::one_line(format!("Sound: {}", if own { &s.sound } else { "Windows message sound" }), 14.0),
            icon_button(icon::PLAY, "Play it", false, c, Position::Top, Msg::PlaySound),
            labeled(icon::AUDIO, "Choose sound", false, c, Msg::PickSound),
        ]
        .push(own.then(|| labeled(icon::UNDO, "Use Windows sound", false, c, Msg::Sound(None))))
        .spacing(8)
        .align_y(Center);

        let background = column![
            checkbox(s.notify).label("Show a notification for new messages").on_toggle(Msg::Notify),
            ding,
            text(if self.sound_notice.is_empty() { "MP3, WAV or WMA. Only the first 10 seconds play." } else { self.sound_notice }).size(13),
            checkbox(s.tray).label("Keep running beside the clock when I close the window").on_toggle(Msg::Tray),
            text("Muted and archived chats stay quiet.").size(13),
            checkbox(s.blur).label("Blur names, photos and messages until I point at them").on_toggle(Msg::Blur),
        ]
        .spacing(12);

        let mut replies = column![text("Type / and the name in a chat. The text goes to the message box, and you still press Send.").size(13)].spacing(10);
        for (name, words) in &s.replies {
            replies = replies.push(row![
                text(format!("/{name}")).width(130).color(c.accent),
                super::one_line(words.replace('\n', " "), 14.0),
                icon_button(icon::DELETE, "Delete", false, c, Position::Left, Msg::DeleteReply(name.clone())),
            ].spacing(10).align_y(Center));
        }
        let replies = replies.push(row![
            text_input("address", &self.reply.0).on_input(Msg::ReplyName).style(super::field(c, 8.0)).padding(8).width(130),
            text_input("The whole text", &self.reply.1).on_input(Msg::ReplyWords).on_submit(Msg::SaveReply).style(super::field(c, 8.0)).padding(8),
            labeled(icon::SAVE, "Save", true, c, Msg::SaveReply),
        ].spacing(10).align_y(Center)).push((!self.reply_notice.is_empty()).then(|| text(self.reply_notice).size(13)));

        let mut account = column![text(account)].spacing(12);
        if self.confirm {
            account = account
                .push(text("Log out? Your saved chats stay on this PC, and you will need to link it again."))
                .push(row![labeled(icon::LOG_OUT, "Log out", true, c, Msg::LogOut), labeled(icon::BACK, "Cancel", false, c, Msg::AskLogOut(false))].spacing(8));
        } else if online {
            account = account.push(labeled(icon::LOG_OUT, "Log out", false, c, Msg::AskLogOut(true)));
        }

        let choice = |name: String, theme: Option<String>| super::pill(name, look == theme.as_deref(), c, Msg::AccountTheme(theme));
        account = account.push(text("Theme of this account only, to tell it from the others. Choosing colors at the top turns it off:").size(13)).push(
            row(std::iter::once(choice("Same as above".into(), None)).chain(s.themes().map(|t| choice(t.name.clone(), Some(t.name))))).spacing(6).wrap(),
        );
        if !demo() {
            account = account.push(labeled(icon::PLUS, "Add another account", false, c, Msg::AddAccount));
        }

        let shortcuts = column(KEYS.iter().map(|(name, modifiers, key, _)| {
            let key = container(text(written(*modifiers, key)).size(13)).padding([4, 10]).style(fill(c.background, 6.0));
            row![text(*name).width(Fill), key].align_y(Center).into()
        }))
        .spacing(8);

        let about = row![text(format!("Waless {}", super::news::VERSION)).width(Fill), labeled(icon::CHART, "Chat statistics", false, c, Msg::Stats), labeled(icon::STAR, "What's new", false, c, Msg::News)].spacing(8).align_y(Center);

        let page = column![
            row![icon(icon::SETTINGS, 22.0), text("Settings").size(24)].spacing(10).align_y(Center),
            section(icon::THEME, "Theme", themes.into(), c),
            section(icon::COLORS, "Colors", colors.into(), c),
            section(icon::SIZE, "Interface size", size.into(), c),
            section(icon::BELL, "Notifications and privacy", background.into(), c),
            section(icon::QUICK, "Quick replies", replies.into(), c),
            section(icon::KEYS, "Keyboard shortcuts", shortcuts.into(), c),
            section(icon::PERSON, "Account", account.into(), c),
            section(icon::INFO, "About", about.into(), c),
        ]
        .spacing(16)
        .padding(24)
        .max_width(780);
        scrollable(container(page).center_x(Fill)).height(Fill).into()
    }
}

fn section<'a>(code: char, title: &'a str, body: Element<'a, Msg>, c: Colors) -> Element<'a, Msg> {
    let title = row![icon(code, 17.0).color(c.accent), text(title).size(18)].spacing(10).align_y(Center);
    container(column![title, body].spacing(14)).padding(18).width(Fill).style(fill(c.panel, 14.0)).into()
}

fn swatch<'a>(color: Hex, size: f32, c: Colors) -> Element<'a, Msg> {
    container(space())
        .width(size)
        .height(size)
        .style(move |_| container::Style {
            background: Some(color.color().into()),
            border: Border { color: c.text.scale_alpha(0.35), width: 1.0, radius: 6.0.into() },
            ..Default::default()
        })
        .into()
}

fn card<'a>(t: Theme, own: bool, s: &Settings, c: Colors) -> Element<'a, Msg> {
    let look = t.colors();
    let on = s.theme.name == t.name;
    let bar = |color, width: u32| container(space()).width(width).height(12).style(fill(color, 5.0));
    let sample = container(column![bar(look.theirs, 58), container(bar(look.mine, 58)).align_right(Fill), bar(look.accent, 30)].spacing(6))
        .padding(10)
        .width(124)
        .style(fill(look.background, 8.0));
    let name = t.name.clone();
    let pick = button(column![sample, text(name.clone()).size(14)].spacing(6).align_x(Center))
        .padding(6)
        .style(move |_, _| button::Style {
            text_color: c.text,
            border: Border { color: if on { c.accent } else { c.text.scale_alpha(0.2) }, width: if on { 2.0 } else { 1.0 }, radius: 12.0.into() },
            ..Default::default()
        })
        .on_press(Msg::Use(t));
    let mut card = column![pick].spacing(4).align_x(Center);
    if own {
        card = card.push(labeled(icon::DELETE, "Delete", false, c, Msg::Delete(name)));
    }
    card.into()
}

fn preview<'a>(c: Colors) -> Element<'a, Msg> {
    let bubble = |words, color| container(text(words).color(c.text)).padding([7, 12]).style(fill(color, 12.0));
    container(column![
        bubble("How does this look?", c.theirs),
        container(bubble("Just the way I like it 🎨", c.mine)).align_right(Fill),
        container(text("Button").color(theme::ink(c.accent)).size(13)).padding([5, 12]).style(fill(c.accent, 8.0)),
    ].spacing(8))
    .padding(14)
    .width(Fill)
    .style(fill(c.background, 10.0))
    .into()
}
