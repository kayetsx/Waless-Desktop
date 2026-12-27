//! Keyboard shortcuts. Text boxes swallow Escape and would type the letter of Alt+R, so these are caught before them.

use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, overlay, renderer};
use iced::keyboard::{self, Key, Modifiers, key::Named};
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Task, Theme, Vector, mouse};

use super::{App, Msg, Tab, actions, menu, stickers, visible};
use crate::wa::{Act, Order};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Do {
    Escape,
    Paste,
    Search,
    Next,
    Previous,
    Unread,
    Mute,
    Archive,
    Pin,
    List,
    Block,
    Settings,
    Emoji,
    Gif,
    Sticker,
    Attach,
    Reply,
    Forward,
    Star,
    Blur,
    Files,
}

const CTRL: Modifiers = Modifiers::CTRL;
const ALT: Modifiers = Modifiers::ALT;
const CTRL_ALT: Modifiers = CTRL.union(ALT);
const CTRL_SHIFT: Modifiers = CTRL.union(Modifiers::SHIFT);
const ALL: Modifiers = CTRL_ALT.union(Modifiers::SHIFT);

/// The same keys as WhatsApp. Settings shows this list.
pub const KEYS: [(&str, Modifiers, &str, Do); 23] = [
    ("Close chat, menu or photo", Modifiers::empty(), "Esc", Do::Escape),
    ("Paste a photo or video", CTRL, "v", Do::Paste),
    ("Attach a photo or video", ALT, "a", Do::Attach),
    ("Search", CTRL_ALT, "/", Do::Search),
    ("Search everywhere", ALT, "k", Do::Search),
    ("New chat", CTRL_ALT, "n", Do::Search),
    ("Next chat", ALL, "]", Do::Next),
    ("Previous chat", ALL, "[", Do::Previous),
    ("Mark as unread", ALL, "u", Do::Unread),
    ("Mute", ALL, "m", Do::Mute),
    ("Archive chat", ALL, "e", Do::Archive),
    ("Pin chat", ALL, "p", Do::Pin),
    ("Add chat to list", ALL, "l", Do::List),
    ("Block chat", CTRL_SHIFT, "b", Do::Block),
    ("Emoji panel", CTRL_ALT, "e", Do::Emoji),
    ("GIF panel", CTRL_ALT, "g", Do::Gif),
    ("Sticker panel", CTRL_ALT, "s", Do::Sticker),
    ("Blur names and messages", CTRL_ALT, "b", Do::Blur),
    ("Find files, photos and links", CTRL_ALT, "f", Do::Files),
    ("Settings", CTRL_ALT, ",", Do::Settings),
    ("Reply to the last message", ALT, "r", Do::Reply),
    ("Forward the last message", CTRL_ALT, "d", Do::Forward),
    ("Star the last message", ALT, "8", Do::Star),
];

/// How a shortcut is written, such as "Ctrl + Alt + E".
pub fn written(modifiers: Modifiers, key: &str) -> String {
    let held = [(CTRL, "Ctrl"), (ALT, "Alt"), (Modifiers::SHIFT, "Shift")];
    let mut parts: Vec<_> = held.iter().filter(|(m, _)| modifiers.contains(*m)).map(|(_, name)| name.to_string()).collect();
    parts.push(if key.len() == 1 { key.to_uppercase() } else { key.into() });
    parts.join(" + ")
}

fn find(key: &Key, modifiers: Modifiers) -> Option<Do> {
    match key {
        Key::Named(Named::Escape) if modifiers.is_empty() => Some(Do::Escape),
        Key::Character(c) => {
            let c = c.to_lowercase();
            KEYS.iter().find(|(_, m, k, _)| *m == modifiers && *k == c).map(|(.., what)| *what)
        }
        _ => None,
    }
}

pub fn update(app: &mut App, what: Do) -> Task<Msg> {
    if what == Do::Escape {
        escape(app);
        return Task::none();
    }
    if what == Do::Blur {
        return super::update(app, Msg::Blur);
    }
    // Something covers the window, or there is nothing to work on yet.
    if !app.linked || app.news || app.stats.is_some() || app.focus_page || app.story.is_some() || app.viewer.is_some() || app.menu.is_some() || (app.actions.is_some() && !matches!(what, Do::Reply | Do::Forward | Do::Star)) {
        return Task::none();
    }
    match what {
        Do::Settings => return super::update(app, Msg::ShowSettings),
        Do::Files => return super::update(app, Msg::Tab(Tab::Files)),
        Do::Search => {
            app.page = None;
            app.tab = Tab::Chats;
            return iced::widget::operation::focus("search");
        }
        // In Settings these keys belong to its text boxes.
        _ if app.page.is_some() || app.tab == Tab::Status => return Task::none(),
        Do::Next | Do::Previous => {
            let shown = visible(&app.chats, &app.lists, &app.search, &app.filter, app.archive);
            let now = app.open.as_ref().and_then(|open| shown.iter().position(|chat| chat.jid == open.jid));
            let to = match now {
                Some(i) if what == Do::Next => i + 1,
                Some(i) => i.wrapping_sub(1),
                None => 0,
            };
            let Some(chat) = shown.get(to).map(|chat| (*chat).clone()) else { return Task::none() };
            return super::update(app, Msg::Open(chat));
        }
        _ => {}
    }
    let Some(open) = &app.open else { return Task::none() };
    // The list knows newer things about the chat than the copy that was opened.
    let chat = app.chats.iter().find(|chat| chat.jid == open.jid).unwrap_or(open).clone();
    let jid = chat.jid.clone();
    let order = match what {
        Do::Paste => return super::paste(app),
        Do::Attach => return super::attach(app),
        Do::Unread => Order::Unread(jid),
        Do::Mute => Order::Mute(jid, (!chat.muted).then_some(0)),
        Do::Archive => Order::Archive(jid, !chat.archived),
        Do::Pin => Order::Pin(jid, !chat.pinned),
        Do::List | Do::Block => {
            let page = match what {
                Do::List => menu::Page::Lists,
                _ if chat.group || app.blocked.contains(&jid) => return Task::none(),
                _ => menu::Page::Sure(menu::Danger::Block),
            };
            let _ = menu::update(app, menu::Msg::Open(chat));
            return menu::update(app, menu::Msg::Page(page));
        }
        Do::Emoji => return stickers::show(app, stickers::Face::Emoji),
        Do::Gif => return stickers::show(app, stickers::Face::Gif),
        Do::Sticker => return stickers::show(app, stickers::Face::Sticker),
        Do::Reply | Do::Forward | Do::Star => {
            if app.actions.is_none() {
                let Some(last) = app.messages.last().map(|m| m.id.clone()) else { return Task::none() };
                let _ = actions::update(app, actions::Msg::Open(last, actions::Page::Main));
            }
            let Some(starred) = app.actions.as_ref().map(actions::Menu::starred) else { return Task::none() };
            return actions::update(app, match what {
                Do::Reply => actions::Msg::Reply,
                Do::Star => actions::Msg::Do(Act::Star(!starred)),
                _ => actions::Msg::Page(actions::Page::Forward),
            });
        }
        _ => return Task::none(),
    };
    menu::update(app, menu::Msg::Do(order))
}

/// Closes one thing, the topmost.
fn escape(app: &mut App) {
    if app.news {
        let _ = super::update(app, Msg::News(false));
    } else if app.stats.take().is_some() || std::mem::take(&mut app.focus_page) {
    } else if app.adding.take().is_some() || app.viewer.take().is_some() || app.story.take().is_some() || app.actions.take().is_some() || app.menu.take().is_some() {
    } else if app.page.take().is_some() || app.panel.take().is_some() {
    } else if !app.attached.is_empty() {
        app.attached.clear();
    } else if app.noting.take().is_some() || app.replying.take().is_some() || app.naming.take().is_some() {
    } else if app.tab == Tab::Status {
        (app.poster, app.composing) = (None, false);
    } else if app.open.is_some() {
        app.leave();
    } else if !app.search.is_empty() {
        app.search.clear();
        app.contacts.clear();
    } else {
        app.archive = false;
    }
}

struct Keys<'a>(Element<'a, Msg>);

/// Wraps the whole window.
pub fn keys<'a>(window: Element<'a, Msg>) -> Element<'a, Msg> {
    Element::new(Keys(window))
}

impl Widget<Msg, Theme, Renderer> for Keys<'_> {
    fn tag(&self) -> tree::Tag {
        self.0.as_widget().tag()
    }

    fn state(&self) -> tree::State {
        self.0.as_widget().state()
    }

    fn children(&self) -> Vec<Tree> {
        self.0.as_widget().children()
    }

    fn diff(&self, tree: &mut Tree) {
        self.0.as_widget().diff(tree);
    }

    fn size(&self) -> Size<Length> {
        self.0.as_widget().size()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        self.0.as_widget_mut().layout(tree, renderer, limits)
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        self.0.as_widget_mut().operate(tree, layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Msg>,
        viewport: &Rectangle,
    ) {
        if let Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, repeat, .. }) = event
            && let Some(what) = find(key, *modifiers)
        {
            if !repeat || matches!(what, Do::Next | Do::Previous) {
                shell.publish(Msg::Shortcut(what));
            }
            // Pasted words still go to the text box.
            if what != Do::Paste {
                return shell.capture_event();
            }
        }
        self.0.as_widget_mut().update(tree, event, layout, cursor, renderer, clipboard, shell, viewport);
    }

    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &Renderer) -> mouse::Interaction {
        self.0.as_widget().mouse_interaction(tree, layout, cursor, viewport, renderer)
    }

    fn draw(&self, tree: &Tree, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        self.0.as_widget().draw(tree, renderer, theme, style, layout, cursor, viewport);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Msg, Theme, Renderer>> {
        self.0.as_widget_mut().overlay(tree, layout, renderer, viewport, translation)
    }
}
