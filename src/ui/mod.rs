mod accounts;
mod actions;
mod attach;
mod files;
pub use files::links;
mod focus;
mod icon;
mod keys;
mod menu;
mod moving;
mod news;
mod settings;
mod smooth;
mod stats;
mod stickers;
mod story;
mod veil;
mod words;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use futures::channel::mpsc::UnboundedSender;
use iced::widget::image::Handle;
use iced::widget::{button, column, container, hover, image, mouse_area, opaque, qr_code, responsive, row, scrollable, sensor, space, stack, text, text_input};
use iced::{Border, Center, Color, ContentFit, Element, Fill, Font, Right, Size, Subscription, Task, Theme, window};
use iced::keyboard::{self, key::Named};
use iced::widget::tooltip::Position;
use jiff::tz::TimeZone;

use self::icon::{icon_button, labeled};
use self::moving::{Reel, moving};
use self::smooth::smooth;
use self::veil::veil;
use self::words::words;
use crate::media::{self, Cached, File, Pic, Pixels};
use crate::settings::{Settings, demo, here, root};
use crate::store::{self, Chat, Kind, List, Message, Poster, Store};
use crate::theme::{self, Colors};
use crate::tray;
use crate::video as player;
use crate::giphy;
use crate::wa::{self, Order, Update};

const PAGE: u32 = 50;
/// From this many unread messages on, a group offers to show only what matters.
const BUSY: u32 = 30;
/// The widest a picture is drawn in a chat, and in the full view.
const SMALL: u32 = 320;
const LARGE: u32 = 1600;
/// The longest side of a sticker or GIF in memory.
const STICKER: u32 = 220;

/// Backgrounds for a text status; white words are readable on all of them.
const BACKGROUNDS: [u32; 6] = [0x5b3fd6, 0x1f6f5c, 0x1d5fa8, 0xa8324a, 0x8a4b12, 0x2b2b38];

/// A status being written.
#[derive(Default)]
struct Composer {
    text: String,
    color: usize,
    photo: Option<PathBuf>,
    preview: Option<Handle>,
    /// Who it would go to, or why it cannot be posted.
    audience: Option<Result<String, String>>,
    posting: bool,
    notice: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Tab {
    Chats,
    Status,
    Communities,
    Files,
    /// New messages of all accounts.
    Inbox,
}

#[derive(Debug, Clone, PartialEq)]
enum Filter {
    All,
    Unread,
    Favorites,
    Groups,
    /// Chats where someone waits for an answer.
    Waiting,
    /// One of my own lists, by its id.
    List(String),
}

enum Link {
    /// Not connecting; the text says why, if something went wrong.
    Off(String),
    Starting,
    Qr(qr_code::Data),
    Online,
    Offline,
}

/// Linking by typing a code on the phone instead of scanning one.
#[derive(Default)]
struct Phone {
    number: String,
    step: Step,
    /// This connection was asked for a code, so its QR codes may have run out unnoticed.
    used: bool,
    notice: String,
}

#[derive(Default, PartialEq)]
enum Step {
    #[default]
    Type,
    /// The code is asked for as soon as there is a connection.
    Wait,
    Asked,
    Code(String),
}

/// An account in the list of accounts.
#[derive(Clone)]
struct Face {
    id: u32,
    name: String,
    /// Chats with new messages.
    unread: Arc<Vec<Chat>>,
    /// It has reminders that were not announced yet.
    waits: bool,
}

struct App {
    /// The number of its folder.
    id: u32,
    /// The name or number of this account, once it is known.
    me: Option<String>,
    /// All accounts, this one too.
    faces: Vec<Face>,
    phone: Option<Phone>,
    /// Chats with new messages, except quiet ones.
    fresh: Arc<Vec<Chat>>,
    reminders: Vec<store::Reminder>,
    /// What focus mode held back.
    held: Vec<focus::Held>,
    focus_page: bool,
    stats: Option<store::Stats>,
    files: files::Files,
    /// The theme of this account, and the one of the open chat.
    look: Option<String>,
    chat_look: Option<String>,
    /// My private note about the open chat, and the same while I change it.
    note: String,
    noting: Option<String>,
    /// Showing the messages around this one instead of the newest.
    at: Option<String>,
    /// The window's size before it became a small one on top of the others.
    mini: Option<Size>,
    store: Store,
    link: Link,
    linked: bool,
    orders: Option<UnboundedSender<Order>>,
    closing: bool,
    /// Told once per run that closing only hides the window.
    told: bool,
    focused: bool,
    tab: Tab,
    chats: Vec<Chat>,
    /// Showing the archived chats.
    archive: bool,
    /// Contacts that match the search.
    contacts: Vec<Chat>,
    posters: Vec<Poster>,
    poster: Option<Poster>,
    composer: Composer,
    /// In a narrow window: showing the composer instead of the list.
    composing: bool,
    open: Option<Chat>,
    messages: Vec<Message>,
    limit: u32,
    search: String,
    filter: Filter,
    draft: String,
    /// Words and files left unsent in other chats.
    drafts: HashMap<String, (String, Vec<(File, Option<Handle>)>)>,
    /// Files that go with the next words, and what they look like.
    attached: Vec<(File, Option<Handle>)>,
    /// The menu behind the +, while it is open.
    adding: Option<attach::Page>,
    /// Showing what is new in this version.
    news: bool,
    /// Busy groups that were opened, and since when they had not been read.
    missed: HashMap<String, i64>,
    /// Showing only what matters of those messages.
    catching: bool,
    /// The sticker and emoji panel, while it is open.
    panel: Option<stickers::Panel>,
    /// Chats whose lost pictures my phone was already asked for.
    recovered: HashSet<String>,
    /// Communities showing all their groups.
    expanded: HashSet<String>,
    /// The name of a community being created.
    naming: Option<String>,
    /// The menu of a message, while it is open.
    actions: Option<actions::Menu>,
    /// The message my next words answer.
    replying: Option<Message>,
    /// The pinned message of the open chat: its id and text.
    pinned: Option<(String, String)>,
    /// The menu of a right-clicked chat, while it is open.
    menu: Option<menu::Menu>,
    blocked: HashSet<String>,
    lists: Vec<List>,
    /// Why the last thing I asked for did not work.
    notice: String,
    pictures: HashMap<Pic, Handle>,
    /// The sizes of photos of this chat, so that one out of view leaves its space behind.
    shapes: HashMap<Pic, Size>,
    /// Stickers and GIFs that move now, and those that should.
    moving: HashMap<Pic, Arc<Reel>>,
    playing: HashSet<Pic>,
    /// Pictures being fetched or decoded.
    asked: HashSet<Pic>,
    /// Downloads that did not work, and people without a photo.
    failed: HashSet<Pic>,
    /// A photo shown over the whole window.
    viewer: Option<Handle>,
    /// The file of that photo.
    viewing: Option<PathBuf>,
    /// Someone's status, over the whole window.
    story: Option<story::Story>,
    settings: Settings,
    /// The Settings page, while it is open.
    page: Option<settings::Page>,
}

#[derive(Debug, Clone)]
enum Msg {
    Connect,
    /// Typing a phone number, or back to the QR code.
    Phone(Option<String>),
    GetCode,
    /// Opens a chat, at one of its messages if there is one.
    Goto(String, Option<String>),
    /// Back from an old message.
    Newest,
    /// Remind me of a message at a time, or not any more.
    Remind(String, String, Option<i64>),
    /// Start changing the note, or go on.
    Noting(Option<String>),
    SaveNote,
    ThemeFor(String, Option<String>),
    FocusPage(bool),
    /// For this many hours; 0 ends it.
    Focusing(i64),
    /// I have seen what I missed.
    Seen,
    Blur,
    Stats(bool),
    Files(files::Msg),
    /// A saved text goes to the message box.
    Insert(String),
    Mini(bool),
    Shrink(Size),
    /// The next six are handled by `accounts`.
    Clock,
    Visit(u32, String),
    Account(u32),
    NewAccount,
    RemoveAccount,
    Quit,
    Wa(Update),
    Focus(bool),
    Close,
    Tray(tray::Event),
    Compose,
    StatusText(String),
    StatusColor(usize),
    PickPhoto,
    Picked(Option<(PathBuf, Option<Pixels>)>),
    DropPhoto,
    Post,
    Tab(Tab),
    Archive(bool),
    Poster(Poster),
    Open(Chat),
    SetArchived(String, bool),
    SetPinned(String, bool),
    Panel(stickers::Msg),
    Menu(menu::Msg),
    Actions(actions::Msg),
    Unreply,
    Recover,
    Expand(String),
    Naming(Option<String>),
    Create,
    /// A picture came into view; `fetch` allows downloading it.
    Need { pic: Pic, fetch: bool },
    Decoded(Pic, Option<Pixels>),
    /// A sticker or GIF came into view, or left it.
    Play(Pic),
    Rest(Pic),
    Moving(Pic, Vec<(Pixels, u32)>),
    View(Pic),
    Viewing(Option<Pixels>),
    CloseView,
    Story(story::Msg),
    Key(Named),
    Shortcut(keys::Do),
    Attached(Attached),
    Adding(attach::Msg),
    News(bool),
    /// Show only what matters of the messages I missed, or everything again.
    Catching(bool),
    /// I have caught up with this group.
    Caught,
    /// Put the cursor in the message box.
    Write,
    /// A photo went out of view.
    Gone(Pic),
    Detach(usize),
    Resized,
    Older,
    Back,
    Search(String),
    Filter(Filter),
    Draft(String),
    Send,
    Retry(String),
    ShowSettings,
    Settings(settings::Msg),
}

/// Files to send, each with its preview if it has one.
#[derive(Debug, Clone)]
struct Attached {
    chat: String,
    files: Vec<(File, Option<Pixels>)>,
    /// There were more than fit.
    more: bool,
}

/// Noto Color Emoji, free to ship. Only the parts that are used take up memory.
const EMOJI: &[u8] = include_bytes!("../../assets/emoji.ttf");

/// Draws emoji with Noto, or with the font the user put in the data folder, instead of the one from Windows.
fn use_emoji(own: &std::path::Path) {
    use iced::advanced::graphics::text::{cosmic_text::fontdb::Source, font_system};
    let mut fonts = font_system().write().unwrap_or_else(|e| e.into_inner());
    let db = fonts.raw().db_mut();
    let Some(old) = db.faces().find(|f| f.families.iter().any(|(name, _)| name == "Segoe UI Emoji")).cloned() else { return };
    let new = match own.is_file().then(|| db.load_font_source(Source::File(own.into()))) {
        Some(ids) if !ids.is_empty() => ids,
        _ => db.load_font_source(Source::Binary(Arc::new(EMOJI))),
    };
    let Some(face) = new.first().and_then(|id| db.face(*id)).cloned() else { return };
    // Text falls back to emoji by this name, so the new font takes it over.
    db.remove_face(old.id);
    for id in new {
        db.remove_face(id);
    }
    db.push_face_info(iced::advanced::graphics::text::cosmic_text::fontdb::FaceInfo { source: face.source, index: face.index, ..old });
}

fn look(app: &App) -> Theme {
    let c = app.colors();
    let palette = iced::theme::Palette { background: c.background, text: c.text, primary: c.accent, ..Theme::Dark.palette() };
    Theme::custom_with_fn(app.settings.theme.name.clone(), palette, move |palette| {
        let mut all = iced::theme::palette::Extended::generate(palette);
        // Scrollbars: iced's own shades turn greenish on dark themes.
        all.background.weak.color = Color::TRANSPARENT;
        all.background.strongest.color = c.text.scale_alpha(0.25);
        all
    })
}

pub fn run() -> iced::Result {
    use_emoji(&root().join("emoji.ttf"));
    iced::application(accounts::boot, accounts::update, accounts::view)
        .title("Waless")
        .theme(accounts::look)
        .scale_factor(accounts::scale)
        .subscription(accounts::subscription)
        .default_font(Font::with_name("Segoe UI"))
        .window(window::Settings {
            size: (1100.0, 720.0).into(),
            icon: window::icon::from_rgba(crate::logo::logo(64), 64, 64).ok(),
            // Closing first lets the connection save its keys.
            exit_on_close_request: false,
            ..Default::default()
        })
        .run()
}

fn new(id: u32, store: Store, settings: Settings) -> App {
    let linked = store.linked();
    App {
        id,
        me: None,
        faces: Vec::new(),
        phone: None,
        fresh: Arc::default(),
        reminders: Vec::new(),
        held: Vec::new(),
        focus_page: false,
        stats: None,
        files: files::Files::default(),
        look: None,
        chat_look: None,
        note: String::new(),
        noting: None,
        at: None,
        mini: None,
        store,
        link: if linked { Link::Starting } else { Link::Off(String::new()) },
        linked: linked || demo(),
        orders: None,
        closing: false,
        told: false,
        focused: true,
        tab: Tab::Chats,
        chats: Vec::new(),
        archive: false,
        contacts: Vec::new(),
        posters: Vec::new(),
        poster: None,
        composer: Composer::default(),
        composing: false,
        open: None,
        messages: Vec::new(),
        limit: PAGE,
        search: String::new(),
        filter: Filter::All,
        draft: String::new(),
        drafts: HashMap::new(),
        attached: Vec::new(),
        adding: None,
        news: false,
        missed: HashMap::new(),
        catching: false,
        panel: None,
        recovered: HashSet::new(),
        expanded: HashSet::new(),
        naming: None,
        actions: None,
        replying: None,
        pinned: None,
        menu: None,
        blocked: HashSet::new(),
        lists: Vec::new(),
        notice: String::new(),
        pictures: HashMap::new(),
        shapes: HashMap::new(),
        moving: HashMap::new(),
        playing: HashSet::new(),
        asked: HashSet::new(),
        failed: HashSet::new(),
        viewer: None,
        viewing: None,
        story: None,
        settings,
        page: None,
    }
}

fn subscription(app: &App) -> Subscription<Msg> {
    let beat = if app.story.as_ref().is_some_and(|s| !s.paused) { Subscription::run(story::ticks).map(Msg::Story) } else { Subscription::none() };
    let window = iced::event::listen_with(|event, taken, _| match event {
        iced::Event::Window(window::Event::Resized(_)) => Some(Msg::Resized),
        iced::Event::Keyboard(keyboard::Event::KeyPressed { key: keyboard::Key::Named(key), .. }) if taken == iced::event::Status::Ignored => {
            Some(Msg::Key(key))
        }
        iced::Event::Window(window::Event::Focused) => Some(Msg::Focus(true)),
        iced::Event::Window(window::Event::Unfocused) => Some(Msg::Focus(false)),
        iced::Event::Window(window::Event::CloseRequested) => Some(Msg::Close),
        _ => None,
    });
    let clock = if app.settings.focus > 0 || app.faces.iter().any(|face| face.waits) { Subscription::run(clock).map(|()| Msg::Clock) } else { Subscription::none() };
    Subscription::batch([window, clock, beat, Subscription::run(tray::events).map(Msg::Tray)])
}

/// A slow beat for reminders and focus mode. It ends by itself when nobody listens.
fn clock() -> impl futures::Stream<Item = ()> {
    let (mut tx, rx) = futures::channel::mpsc::channel(1);
    std::thread::spawn(move || {
        while futures::executor::block_on(futures::SinkExt::send(&mut tx, ())).is_ok() {
            std::thread::sleep(std::time::Duration::from_secs(10));
        }
    });
    rx
}

fn to_end() -> Task<Msg> {
    // The list is anchored at the bottom, so its start is the newest message.
    iced::widget::operation::snap_to("messages", scrollable::RelativeOffset::START)
}

/// Puts the cursor in the message box, so the next keys are the message.
fn write() -> Task<Msg> {
    iced::widget::operation::focus("draft")
}

impl App {
    fn themed(&self, name: Option<&String>) -> Option<Colors> {
        name.and_then(|name| self.settings.themes().find(|theme| theme.name == *name)).map(|theme| theme.colors())
    }

    fn colors(&self) -> Colors {
        self.themed(self.look.as_ref()).unwrap_or_else(|| self.settings.theme.colors())
    }

    /// The open chat may have colors of its own.
    fn chat_colors(&self) -> Colors {
        self.themed(self.chat_look.as_ref()).unwrap_or_else(|| self.colors())
    }

    fn save_settings(&mut self) {
        if let Err(problem) = self.settings.save(&root()) {
            self.notice = format!("Could not save settings: {problem}");
        }
    }

    /// Says so when something of mine could not be stored.
    fn stored(&mut self, done: rusqlite::Result<()>) {
        if let Err(problem) = done {
            self.notice = format!("Could not save that: {problem}");
        }
        self.reload();
    }

    fn order(&self, order: Order) -> bool {
        self.orders.as_ref().is_some_and(|o| o.unbounded_send(order).is_ok())
    }

    /// Like `order`, but says so when Waless is not connected.
    fn ask(&mut self, order: Order) -> bool {
        let sent = self.order(order);
        self.notice = if sent { String::new() } else { "Not connected. Try again when Waless is online.".into() };
        sent
    }

    /// Reads the chats and the open conversation again.
    fn reload(&mut self) {
        match self.store.chats() {
            Ok(chats) => self.chats = chats,
            Err(problem) => {
                self.link = Link::Off(format!("Could not read chats: {problem}"));
                return;
            }
        }
        for chat in &mut self.chats {
            chat.blocked = self.blocked.contains(&chat.jid);
        }
        self.me = self.store.me().map(|(number, name)| name.unwrap_or_else(|| format!("+{number}")));
        self.fresh = Arc::new(self.chats.iter().filter(|chat| chat.unread > 0 && !chat.archived && !chat.muted && !chat.community).cloned().collect());
        self.reminders = self.store.reminders().unwrap_or_default();
        self.look = self.store.extras("").1;
        self.lists = self.store.lists().unwrap_or_default();
        if let Filter::List(id) = &self.filter
            && !self.lists.iter().any(|list| list.id == *id)
        {
            self.filter = Filter::All;
        }
        let now = jiff::Timestamp::now().as_second();
        self.posters = self.store.posters(now).unwrap_or_default();
        if self.tab == Tab::Status {
            let poster = self.poster.as_ref();
            self.messages = poster.map(|p| self.store.status_of(&p.jid, now).unwrap_or_default()).unwrap_or_default();
            return;
        }
        let Some(open) = &mut self.open else { return };
        if let Some(fresh) = self.chats.iter().find(|c| c.jid == open.jid) {
            *open = fresh.clone();
        }
        (self.note, self.chat_look) = self.store.extras(&open.jid);
        // New messages do not push out the oldest one: every line would move, and what is selected would be lost.
        // shortcut: up to 500 messages, tie the lines to their messages if someone keeps a busy group open that long.
        if let Some(last) = self.messages.last().filter(|_| self.at.is_none() && !self.catching)
            && self.messages.len() as u32 == self.limit
            && self.limit < 500
            && let Ok(now) = self.store.messages(&open.jid, self.limit)
            && let Some(at) = now.iter().position(|m| m.id == last.id)
        {
            self.limit += (now.len() - 1 - at) as u32;
        }
        self.messages = match self.missed.get(&open.jid).filter(|_| self.catching) {
            _ if let Some(at) = &self.at => self.store.around(&open.jid, at),
            Some(since) => self.store.catch_up(&open.jid, *since, self.limit),
            None => self.store.messages(&open.jid, self.limit),
        }
        .unwrap_or_default();
        self.pinned = self.store.pinned(&open.jid);
        self.mark_read();
    }

    /// Closes the open chat and keeps what was not sent.
    fn leave(&mut self) {
        let (draft, files) = (std::mem::take(&mut self.draft), std::mem::take(&mut self.attached));
        if let Some(chat) = self.open.take()
            && !(draft.trim().is_empty() && files.is_empty())
        {
            self.drafts.insert(chat.jid, (draft, files));
        }
        (self.panel, self.actions, self.replying, self.adding) = (None, None, None, None);
        (self.at, self.noting, self.chat_look) = (None, None, None);
    }

    /// What is being written in a chat, open or not.
    fn unsent(&mut self, chat: &str) -> (&mut String, &mut Vec<(File, Option<Handle>)>) {
        if self.open.as_ref().is_some_and(|open| open.jid == chat) {
            return (&mut self.draft, &mut self.attached);
        }
        let (draft, files) = self.drafts.entry(chat.into()).or_default();
        (draft, files)
    }

    /// Tells people their messages were read, only while I can actually see them.
    fn mark_read(&mut self) {
        // Looking at an old message is not reading the new ones.
        if self.focused
            && self.at.is_none()
            && self.page.is_none()
            && self.tab != Tab::Status
            && let Some(open) = &self.open
            && (open.unread > 0 || open.marked)
        {
            let (chat, unread, busy) = (open.jid.clone(), open.unread, open.group && open.unread >= BUSY);
            // Before it counts as read, even if it was open all the time.
            let since = busy.then(|| self.store.unread_since(&chat, unread));
            if self.order(Order::Read(chat.clone()))
                && let Some(since) = since
            {
                self.missed.entry(chat).or_insert(since);
            }
        }
    }

    /// Shows a picture from disk, or asks for it.
    fn need(&mut self, pic: Pic, fetch: bool) -> Task<Msg> {
        // My own status row has no profile photo to look up.
        if self.pictures.contains_key(&pic) || self.asked.contains(&pic) || pic == Pic::Avatar(store::STATUS.into()) {
            return Task::none();
        }
        let cached = if matches!(pic, Pic::Gif { .. }) { Cached::Yes } else { pic.cached() }; // `load` gets those
        match cached {
            Cached::Yes if matches!(pic, Pic::Video { .. } | Pic::File { .. }) => {
                if std::process::Command::new("explorer").arg(pic.path()).spawn().is_err() {
                    self.failed.insert(pic);
                }
                Task::none()
            }
            Cached::Yes => {
                self.asked.insert(pic.clone());
                let file = pic.clone();
                Task::perform(here(move || load(&file, SMALL)), move |pixels| Msg::Decoded(pic.clone(), pixels))
            }
            Cached::No if fetch && self.order(Order::Fetch(pic.clone())) => {
                self.failed.remove(&pic);
                self.asked.insert(pic);
                Task::none()
            }
            _ => Task::none(),
        }
    }

    /// Asks my phone for pictures of the open chat that an early version did not keep.
    fn recover(&mut self) {
        if let Some(chat) = self.open.as_ref().map(|c| c.jid.clone())
            && matches!(self.link, Link::Online)
            && self.order(Order::Recover(chat.clone()))
        {
            self.recovered.insert(chat);
        }
    }

    /// Pictures of the chat being left are only taking up memory.
    fn forget_pictures(&mut self) {
        self.pictures.retain(|pic, _| matches!(pic, Pic::Avatar(_)));
        self.asked.retain(|pic| matches!(pic, Pic::Avatar(_)));
        self.shapes.clear();
        self.moving.clear();
        self.playing.clear();
    }
}

/// Reads previews on a thread of its own, because dialogs, the clipboard and videos block.
fn attaching(chat: String, files: impl FnOnce() -> Vec<File> + Send + 'static) -> Task<Msg> {
    let (tx, rx) = futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        let preview = |mut file: File| {
            if file.plain || media::is_audio(&file.path) {
                return (file, None);
            }
            let small = if media::is_video(&file.path) {
                player::frames(&file.path, SMALL, 1).pop().map(|(pixels, _)| pixels)
            } else {
                std::fs::read(&file.path).ok().and_then(|bytes| media::decode(&bytes, SMALL))
            };
            // Anything that is not a photo or video goes as a document.
            file.plain = small.is_none();
            (file, small)
        };
        // Copying a whole folder by mistake should not fill the window.
        let mut files: Vec<File> = files().into_iter().filter(|file| file.path.is_file()).collect();
        let more = files.len() > 10;
        files.truncate(10);
        tx.send(Attached { chat, files: files.into_iter().map(preview).collect(), more })
    });
    Task::perform(rx, |found| found.map_or(Msg::Write, Msg::Attached))
}

fn attach(app: &App) -> Task<Msg> {
    let Some(chat) = app.open.as_ref().map(|c| c.jid.clone()) else { return Task::none() };
    attaching(chat, || tray::pick(tray::MEDIA).map(|path| File { path, plain: false }).into_iter().collect())
}

fn paste(app: &App) -> Task<Msg> {
    let Some(chat) = app.open.as_ref().map(|c| c.jid.clone()) else { return Task::none() };
    attaching(chat, || match tray::pasted() {
        Some(tray::Pasted::Files(files)) => files.into_iter().map(|path| File { path, plain: false }).collect(),
        Some(tray::Pasted::Picture(bytes)) => {
            // In the folder that is emptied at each start.
            let file = media::gifs_dir().join(format!("pasted-{}.png", jiff::Timestamp::now().as_millisecond()));
            let saved = std::fs::create_dir_all(media::gifs_dir()).is_ok() && media::from_clipboard(&bytes).is_some_and(|png| std::fs::write(&file, png).is_ok());
            if saved { vec![File { path: file, plain: false }] } else { Vec::new() }
        }
        None => Vec::new(),
    })
}

fn quit<T>() -> Task<T> {
    tray::remove();
    iced::exit()
}

fn load(pic: &Pic, side: u32) -> Option<Pixels> {
    if let Pic::Gif { url, .. } = pic
        && !matches!(pic.cached(), Cached::Yes)
    {
        pic.store(&giphy::download(url)?).ok()?;
    }
    if matches!(pic, Pic::Loop { .. }) {
        return player::frames(&pic.path(), STICKER, 1).pop().map(|first| first.0);
    }
    let bytes = std::fs::read(pic.path()).ok()?;
    match pic {
        Pic::Avatar(_) => media::decode_avatar(&bytes),
        // Stickers are WebP and keep their shape.
        Pic::Media { .. } if side == SMALL && media::ending(&bytes) != "webp" => media::decode_photo(&bytes),
        Pic::Sticker(_) | Pic::Gif { .. } => media::decode(&bytes, STICKER.min(side)),
        _ => media::decode(&bytes, side),
    }
}

/// Reads all frames of something that may move.
fn play(pic: Pic) -> Task<Msg> {
    let file = pic.clone();
    let read = here(move || {
        match file {
            Pic::Loop { .. } => player::frames(&file.path(), STICKER, media::MOST),
            _ => std::fs::read(file.path()).map(|bytes| media::frames(&bytes, STICKER)).unwrap_or_default(),
        }
    });
    Task::perform(read, move |frames| Msg::Moving(pic.clone(), frames))
}

fn handle(p: Pixels) -> Handle {
    Handle::from_rgba(p.width, p.height, p.rgba)
}

fn update(app: &mut App, msg: Msg) -> Task<Msg> {
    match msg {
        Msg::Connect => app.link = Link::Starting,
        Msg::Phone(Some(number)) => {
            let phone = app.phone.get_or_insert_default();
            phone.number = number;
            phone.notice.clear();
        }
        Msg::Phone(None) => {
            // The next connection gets new QR codes.
            if app.phone.take().is_some_and(|phone| phone.used || phone.step == Step::Wait) && app.order(Order::Stop) {
                app.link = Link::Starting;
            }
        }
        Msg::GetCode => {
            let Some(phone) = &mut app.phone else { return Task::none() };
            if let Err(why) = wa::phone_number(&phone.number) {
                phone.notice = why.into();
                return Task::none();
            }
            (phone.step, phone.notice) = (Step::Wait, String::new());
            if matches!(app.link, Link::Qr(_)) {
                app.ask_code();
            } else if matches!(app.link, Link::Off(_)) {
                app.link = Link::Starting;
            }
        }
        Msg::Goto(chat, message) => {
            let Some(chat) = app.chats.iter().find(|c| c.jid == chat).cloned() else {
                app.notice = "That chat is not here any more.".into();
                return Task::none();
            };
            (app.page, app.viewer, app.story, app.menu, app.actions) = (None, None, None, None, None);
            if app.tab == Tab::Status {
                app.tab = Tab::Chats;
            }
            let id = chat.jid.clone();
            let message = message.filter(|m| app.store.writer(&id, m).is_some());
            return open(app, chat, message);
        }
        Msg::Newest => {
            app.at = None;
            app.limit = PAGE;
            app.reload();
            return Task::batch([to_end(), write()]);
        }
        Msg::Remind(chat, id, due) => {
            let done = app.store.remind(&chat, &id, due);
            app.stored(done);
        }
        Msg::Noting(text) => {
            app.noting = Some(text.unwrap_or_else(|| app.note.clone()));
            return iced::widget::operation::focus("note");
        }
        Msg::SaveNote => {
            if let (Some(note), Some(chat)) = (app.noting.take(), app.open.as_ref().map(|c| c.jid.clone())) {
                let done = app.store.set_note(&chat, note.trim());
                app.stored(done);
            }
            return write();
        }
        Msg::ThemeFor(chat, theme) => {
            let done = app.store.set_theme(&chat, theme.as_deref());
            app.stored(done);
        }
        Msg::FocusPage(show) => app.focus_page = show,
        Msg::Focusing(hours) => {
            app.focus_page = false;
            app.settings.focus = if hours > 0 { jiff::Timestamp::now().as_second() + hours * 3600 } else { 0 };
            app.save_settings();
        }
        Msg::Seen => app.held.clear(),
        Msg::Blur => {
            app.settings.blur = !app.settings.blur;
            app.save_settings();
        }
        Msg::Stats(show) => match show.then(|| app.store.stats()).transpose() {
            Ok(stats) => app.stats = stats,
            Err(problem) => app.notice = format!("Could not count: {problem}"),
        },
        Msg::Files(msg) => return files::update(app, msg),
        Msg::Insert(words) => {
            app.draft = words;
            return focus::write_end();
        }
        Msg::Mini(true) => return window::latest().and_then(|id| window::size(id).map(Msg::Shrink)),
        Msg::Shrink(size) => {
            app.mini = Some(size);
            return window::latest().and_then(|id| {
                Task::batch([window::maximize(id, false), window::resize(id, Size::new(400.0, 580.0)), window::set_level(id, window::Level::AlwaysOnTop)])
            });
        }
        Msg::Mini(false) => {
            let Some(size) = app.mini.take() else { return Task::none() };
            return window::latest().and_then(move |id| Task::batch([window::resize(id, size), window::set_level(id, window::Level::Normal)]));
        }
        // `accounts` takes these.
        Msg::Clock | Msg::Visit(..) | Msg::Account(_) | Msg::NewAccount | Msg::RemoveAccount | Msg::Quit => {}
        Msg::Wa(update) => return on_wa(app, update),
        Msg::Focus(focused) => {
            app.focused = focused;
            app.mark_read();
        }
        Msg::Close if app.settings.tray && (app.linked || app.faces.len() > 1) && tray::ready() && !app.closing => {
            app.focused = false;
            app.menu = None;
            app.actions = None;
            app.story = None;
            if !app.told {
                app.told = true;
                tray::notify("Waless is still running", "New messages keep arriving. To quit, right-click its icon beside the clock.", None);
            }
            return window::latest().and_then(|id| window::set_mode(id, window::Mode::Hidden));
        }
        Msg::Close | Msg::Tray(tray::Event::Quit) => {
            // Asked a second time: no more waiting.
            return if app.closing { quit() } else { Task::done(Msg::Quit) };
        }
        Msg::Tray(tray::Event::Open(chat)) => {
            let show = window::latest().and_then(|id| {
                Task::batch([window::set_mode(id, window::Mode::Windowed), window::minimize(id, false), window::gain_focus(id)])
            });
            let Some((_, chat, message)) = chat else { return show };
            app.tab = Tab::Chats;
            return Task::batch([show, update(app, Msg::Goto(chat, message))]);
        }
        Msg::Tab(tab) => {
            app.page = None;
            app.tab = tab;
            app.notice.clear();
            app.archive = false;
            app.composing = false;
            app.reload();
            if tab == Tab::Status {
                app.order(Order::Audience);
            }
            if tab == Tab::Files {
                files::search(app);
            }
            return to_end();
        }
        Msg::Compose => {
            app.composing = true;
            app.poster = None;
            app.order(Order::Audience);
            app.reload();
        }
        Msg::StatusText(text) => app.composer.text = text,
        Msg::StatusColor(i) => app.composer.color = i,
        Msg::PickPhoto => {
            // The picker blocks, so it gets a thread of its own.
            let (tx, rx) = futures::channel::oneshot::channel();
            std::thread::spawn(move || {
                let _ = tx.send(tray::pick(tray::PHOTO).map(|path| {
                    let preview = std::fs::read(&path).ok().and_then(|bytes| media::decode(&bytes, SMALL));
                    (path, preview)
                }));
            });
            return Task::perform(rx, |picked| Msg::Picked(picked.ok().flatten()));
        }
        Msg::Picked(None) => {}
        Msg::Picked(Some((path, Some(preview)))) => {
            app.composer.notice.clear();
            app.composer.preview = Some(handle(preview));
            app.composer.photo = Some(path);
        }
        Msg::Picked(Some((_, None))) => app.composer.notice = "Could not read that photo. Try a JPG, PNG or WebP file.".into(),
        Msg::DropPhoto => (app.composer.photo, app.composer.preview) = (None, None),
        Msg::Post => {
            let status = &app.composer;
            let text = status.text.trim().to_string();
            let (color, photo) = (BACKGROUNDS[status.color], status.photo.clone());
            if !status.posting && (!text.is_empty() || photo.is_some()) {
                app.composer.posting = app.order(Order::Post { text, color, photo });
                app.composer.notice = if app.composer.posting { String::new() } else { "Not connected. Try again when Waless is online.".into() };
            }
        }
        Msg::Archive(show) => app.archive = show,
        Msg::Poster(poster) if poster.jid != store::STATUS => return story::open(app, poster),
        Msg::Poster(poster) => {
            app.composing = false;
            app.poster = Some(poster);
            app.forget_pictures();
            app.reload();
            return to_end();
        }
        Msg::SetArchived(chat, on) => {
            app.ask(Order::Archive(chat, on));
        }
        Msg::SetPinned(chat, on) => {
            app.ask(Order::Pin(chat, on));
        }
        Msg::Panel(msg) => return stickers::update(app, msg),
        Msg::Actions(msg) => return actions::update(app, msg),
        Msg::Unreply => app.replying = None,
        Msg::Menu(msg) => return menu::update(app, msg),
        Msg::Recover => app.recover(),
        Msg::Expand(community) => {
            if !app.expanded.remove(&community) {
                app.expanded.insert(community);
            }
        }
        Msg::Naming(name) => app.naming = name,
        Msg::Create => {
            if let Some(name) = app.naming.as_ref().map(|n| n.trim().to_string())
                && !name.is_empty()
                && app.ask(Order::Community(name))
            {
                app.naming = None;
            }
        }
        Msg::Need { pic, fetch } => return app.need(pic, fetch),
        Msg::Decoded(pic, pixels) => {
            if !app.asked.remove(&pic) {
                return Task::none(); // it left the view meanwhile
            }
            if let Some(pixels) = pixels {
                if matches!(pic, Pic::Media { .. }) {
                    app.shapes.insert(pic.clone(), Size::new(pixels.width as f32, pixels.height as f32));
                }
                app.pictures.insert(pic.clone(), handle(pixels));
                if app.playing.contains(&pic) {
                    return play(pic);
                }
            } else if matches!(pic, Pic::Avatar(_)) {
                app.failed.insert(pic);
            }
        }
        Msg::Play(pic) => {
            app.playing.insert(pic.clone());
            return if app.moving.contains_key(&pic) {
                Task::none()
            } else if app.pictures.contains_key(&pic) {
                play(pic)
            } else {
                app.need(pic, true)
            };
        }
        Msg::Gone(pic) => {
            app.pictures.remove(&pic);
            // A download goes on; only what is being read from disk is dropped.
            if matches!(pic.cached(), Cached::Yes) {
                app.asked.remove(&pic);
            }
        }
        Msg::Write => return write(),
        Msg::News(show) => {
            app.news = show;
            if !show && app.settings.seen != news::VERSION {
                app.settings.seen = news::VERSION.into();
                app.save_settings();
            }
        }
        Msg::Catching(on) => {
            app.catching = on;
            app.limit = PAGE;
            app.reload();
            return Task::batch([to_end(), write()]);
        }
        Msg::Caught => {
            if let Some(open) = &app.open {
                app.missed.remove(&open.jid);
            }
            app.catching = false;
            app.limit = PAGE;
            app.reload();
        }
        Msg::Adding(msg) => return attach::update(app, msg),
        Msg::Rest(pic) => {
            app.playing.remove(&pic);
            app.moving.remove(&pic);
        }
        Msg::Moving(pic, frames) => {
            if app.playing.contains(&pic)
                && let Some(reel) = Reel::new(frames)
            {
                app.moving.insert(pic, reel);
            }
        }
        Msg::View(pic) => {
            app.viewing = Some(pic.path());
            return Task::perform(here(move || load(&pic, LARGE)), Msg::Viewing);
        }
        // Unless another account was shown meanwhile.
        Msg::Viewing(pixels) => app.viewer = pixels.filter(|_| app.viewing.is_some()).map(handle),
        Msg::CloseView => app.viewer = None,
        Msg::Story(msg) => return story::update(app, msg),
        Msg::Resized => {
            if let Some(story) = &mut app.story {
                story.resized();
            }
        }
        Msg::Shortcut(what) => return keys::update(app, what),
        Msg::Attached(found) => {
            if found.more {
                app.notice = "Only the first 10 files were added.".into();
            } else if !found.files.is_empty() {
                app.notice.clear();
            }
            // They wait in the chat they were chosen for, even if another one is open now.
            let files = found.files.into_iter().map(|(file, preview)| (file, preview.map(handle)));
            app.unsent(&found.chat).1.extend(files);
            return write();
        }
        Msg::Detach(i) => {
            if i < app.attached.len() {
                app.attached.remove(i);
            }
        }
        Msg::Key(key) => {
            let msg = match key {
                Named::ArrowLeft => story::Msg::Step(-1),
                Named::ArrowRight => story::Msg::Step(1),
                Named::Space => story::Msg::Pause,
                _ => return Task::none(),
            };
            return story::update(app, msg);
        }
        Msg::Open(chat) => return open(app, chat, None),
        Msg::Older => {
            app.limit += PAGE;
            app.reload();
        }
        Msg::Back => {
            app.leave();
            app.poster = None;
            app.composing = false;
        }
        Msg::Search(s) => {
            app.contacts = match s.trim() {
                "" => Vec::new(),
                search => app.store.contacts(search).unwrap_or_default(),
            };
            app.search = s;
        }
        Msg::Filter(f) => app.filter = f,
        Msg::Draft(s) => app.draft = s,
        Msg::Send => {
            // The whole name of a saved text and Enter: first the text, to look at it before it goes.
            let named = app.draft.trim().strip_prefix('/').map(str::to_lowercase);
            if let Some((_, words)) = app.settings.replies.iter().find(|(name, _)| Some(name) == named.as_ref()) {
                app.draft = words.clone();
                return focus::write_end();
            }
            if app.at.is_some() {
                let _ = update(app, Msg::Newest);
            }
            let text = app.draft.trim();
            if !app.attached.is_empty() {
                let Some(chat) = app.open.as_ref().map(|c| c.jid.clone()) else { return Task::none() };
                let files = app.attached.iter().map(|(file, _)| file.clone()).collect();
                let order = Order::Files { chat, files, text: text.into(), about: app.replying.as_ref().map(|m| m.id.clone()) };
                if app.ask(order) {
                    app.attached.clear();
                    app.replying = None;
                    app.draft.clear();
                }
                return Task::batch([to_end(), write()]);
            }
            if let Some(chat) = app.open.as_ref().map(|c| c.jid.clone())
                && !text.is_empty()
                && app.ask(Order::Send { chat, text: text.into(), about: app.replying.as_ref().map(|m| m.id.clone()) })
            {
                app.replying = None;
                app.draft.clear();
                return Task::batch([to_end(), write()]);
            }
        }
        Msg::Retry(id) => {
            let chat = if app.tab == Tab::Status { Some(store::STATUS.into()) } else { app.open.as_ref().map(|c| c.jid.clone()) };
            if let Some(chat) = chat {
                app.order(Order::Retry { chat, id });
            }
        }
        Msg::ShowSettings => app.page = Some(settings::Page::new(&app.settings)),
        Msg::Settings(msg) => {
            if matches!(msg, settings::Msg::LogOut) {
                app.order(Order::LogOut);
            }
            if matches!(msg, settings::Msg::AddAccount) {
                return Task::done(Msg::NewAccount);
            }
            if matches!(msg, settings::Msg::PickSound) {
                // The picker blocks, so it gets a thread of its own.
                let (tx, rx) = futures::channel::oneshot::channel();
                std::thread::spawn(move || tx.send(tray::pick(tray::SOUND)));
                // Closing the picker keeps the sound as it is.
                return Task::future(rx).then(|file| file.ok().flatten().map_or_else(Task::none, |file| Task::done(Msg::Settings(settings::Msg::Sound(Some(file))))));
            }
            if let settings::Msg::AccountTheme(theme) = &msg {
                let done = app.store.set_theme("", theme.as_deref());
                app.stored(done);
            }
            // The last choice wins: a theme of this account would hide the colors chosen now.
            if app.look.is_some() && msg.recolors() {
                let done = app.store.set_theme("", None);
                app.stored(done);
            }
            if matches!(msg, settings::Msg::Stats) {
                return update(app, Msg::Stats(true));
            }
            if matches!(msg, settings::Msg::News) {
                app.news = true;
            }
            if let Some(page) = &mut app.page {
                page.update(&mut app.settings, msg);
            }
        }
    }
    Task::none()
}

/// Opens a chat, at `message` if there is one.
fn open(app: &mut App, chat: Chat, message: Option<String>) -> Task<Msg> {
    app.leave();
    (app.draft, app.attached) = app.drafts.remove(&chat.jid).unwrap_or_default();
    app.catching = false;
    app.open = Some(chat);
    app.at = message;
    app.forget_pictures();
    app.limit = PAGE;
    app.messages.clear();
    app.reload();
    if app.messages.iter().any(lost) && app.open.as_ref().is_some_and(|chat| !app.recovered.contains(&chat.jid)) {
        app.recover();
    }
    // The message asked for is near the top.
    let place = if app.at.is_some() { iced::widget::operation::snap_to("messages", scrollable::RelativeOffset::END) } else { to_end() };
    Task::batch([place, write()])
}

fn on_wa(app: &mut App, update: Update) -> Task<Msg> {
    match update {
        Update::Ready(orders) if !app.closing => app.orders = Some(orders),
        Update::Ready(_) => {}
        Update::Qr(code) => match qr_code::Data::new(code) {
            Ok(data) => {
                app.link = Link::Qr(data);
                if app.phone.as_ref().is_some_and(|phone| phone.step == Step::Wait) {
                    app.ask_code();
                }
            }
            Err(problem) => app.link = Link::Off(format!("Could not draw the QR code: {problem}")),
        },
        Update::Online => {
            app.link = Link::Online;
            app.linked = true;
            app.phone = None;
        }
        Update::Code(answer) => {
            if let Some(phone) = &mut app.phone {
                match answer {
                    Ok(code) => phone.step = Step::Code(code),
                    Err(why) => (phone.step, phone.notice) = (Step::Type, why),
                }
            }
        }
        Update::Offline => {
            if app.linked {
                app.link = Link::Offline;
            }
        }
        Update::Changed => app.reload(),
        Update::Fetched(pic) => {
            if let Some(task) = story::fetched(app, &pic) {
                return task;
            }
            let wanted = app.asked.remove(&pic);
            if matches!(pic.cached(), Cached::No) {
                if !matches!(pic, Pic::Avatar(_)) {
                    app.failed.insert(pic);
                }
            } else if wanted {
                // A video opens only if its chat is still the one on screen.
                return app.need(pic, false);
            }
        }
        Update::Notify { chat, title, body } => {
            if !app.focused {
                app.announce(chat, title, body);
            }
        }
        Update::Audience(who) => app.composer.audience = Some(who),
        Update::Posted(Ok(())) => {
            let audience = app.composer.audience.take();
            app.composer = Composer { audience, notice: "Posting. It appears under My status.".into(), ..Default::default() };
        }
        Update::Posted(Err(why)) => {
            app.composer.posting = false;
            app.composer.notice = why;
        }
        Update::Blocked(people) => {
            app.blocked = people.into_iter().collect();
            app.reload();
        }
        Update::Unsent { chat, text, files, about } => {
            let (draft, _) = app.unsent(&chat);
            // Before what was typed meanwhile.
            *draft = format!("{text} {draft}").trim().into();
            if let Some(about) = about.filter(|_| app.open.as_ref().is_some_and(|open| open.jid == chat)) {
                app.replying = app.messages.iter().find(|m| m.id == about).cloned();
            }
            if !files.is_empty() {
                return attaching(chat, move || files);
            }
        }
        Update::Notice(why) => app.notice = why,
        Update::Number(jid) => {
            app.notice.clear();
            if app.chats.iter().any(|chat| chat.jid == jid) {
                return self::update(app, Msg::Goto(jid, None));
            }
            (app.page, app.story, app.tab) = (None, None, Tab::Chats);
            // As in the list of chats, a name they gave themselves does not count.
            let name = app.store.name(&jid).filter(|name| !name.starts_with('~')).unwrap_or_else(|| store::number(&jid));
            return open(app, Chat { jid, name, ..Default::default() }, None);
        }
        Update::NewPhoto(jid) => {
            let pic = Pic::Avatar(jid);
            app.failed.remove(&pic);
            app.pictures.remove(&pic);
            app.asked.remove(&pic);
            return app.need(pic, true);
        }
        Update::LoggedOut { confirmed } => {
            app.linked = false;
            app.page = None;
            // The next account must not write into this one's chats.
            app.leave();
            app.drafts.clear();
            app.missed.clear();
            app.poster = None;
            app.stop(if confirmed {
                "You are logged out. Link an account to continue.".into()
            } else {
                "Logged out on this PC, but WhatsApp did not confirm it. On your phone, remove Waless under Linked devices.".into()
            });
        }
        Update::Stopped(why) => app.stop(why),
        Update::Closed => {
            if app.closing {
                app.link = Link::Off(String::new());
                return Task::done(Msg::Quit);
            }
        }
    }
    Task::none()
}

impl App {
    fn stop(&mut self, why: String) {
        self.orders = None;
        // These will not be answered any more, so they may be asked for again.
        self.asked.clear();
        if let Some(phone) = &mut self.phone {
            // While I am still typing, an expired QR code is not worth a word.
            phone.notice = if phone.step == Step::Type { String::new() } else { why.clone() };
            (phone.step, phone.used) = (Step::Type, false);
        }
        if !self.closing {
            self.link = Link::Off(why);
        }
    }

    fn ask_code(&mut self) {
        let Some(number) = self.phone.as_ref().and_then(|phone| wa::phone_number(&phone.number).ok()) else { return };
        if self.order(Order::Code(number))
            && let Some(phone) = &mut self.phone
        {
            (phone.step, phone.used) = (Step::Asked, true);
        }
    }
}

fn view(app: &App) -> Element<'_, Msg> {
    keys::keys(screen(app))
}

fn screen(app: &App) -> Element<'_, Msg> {
    if app.news {
        return stack![window_view(app), news::view(app.colors())].into();
    }
    if let Some(stats) = &app.stats {
        return stack![window_view(app), stats::view(stats, app.settings.blur, app.colors())].into();
    }
    if app.focus_page {
        return stack![window_view(app), focus::view(app, app.colors())].into();
    }
    if let Some(story) = &app.story {
        return story::view(app, story);
    }
    if let Some(menu) = &app.actions {
        return stack![window_view(app), responsive(move |size| actions::view(app, menu, size, app.colors()))].into();
    }
    if let Some(menu) = &app.menu {
        return stack![window_view(app), responsive(move |size| menu::view(app, menu, size, app.colors()))].into();
    }
    let Some(photo) = &app.viewer else { return window_view(app) };
    let photo = container(image(photo.clone()).content_fit(ContentFit::Contain)).center(Fill).padding(24).style(fill(Color::BLACK.scale_alpha(0.88), 0.0));
    let bar = app.viewing.as_ref().map(|file| actions::viewing(file.clone(), app.colors()));
    stack![window_view(app), opaque(mouse_area(photo).on_press(Msg::CloseView))].push(bar).into()
}

fn window_view(app: &App) -> Element<'_, Msg> {
    responsive(move |size| {
        let c = app.colors();
        let narrow = size.width < 700.0;
        let talk = |narrow| {
            let c = app.chat_colors();
            container(conversation(app, c, narrow)).style(move |_| container::Style { text_color: Some(c.text), background: Some(c.background.into()), ..Default::default() })
        };
        if app.mini.is_some() && app.page.is_none() && app.linked && app.open.is_some() && app.tab != Tab::Status {
            return talk(true).into();
        }
        let mut panes = row![rail(app, c)];
        if let Some(page) = &app.page {
            let account = match (&app.link, app.linked) {
                (_, false) => "No account is linked.",
                (Link::Online, _) => "Linked and connected.",
                _ => "Linked, not connected right now.",
            };
            let online = matches!(app.link, Link::Online);
            return panes.push(page.view(&app.settings, account, app.look.as_deref(), online, c).map(Msg::Settings)).into();
        }
        if !app.linked {
            return panes.push(login(app, c)).into();
        }
        let reading = if app.tab == Tab::Status { app.poster.is_some() || app.composing } else { app.open.is_some() };
        if !narrow || !reading {
            panes = panes.push(container(side(app, c)).width(if narrow { Fill } else { (size.width * 0.42).clamp(320.0, 540.0).into() }));
        }
        if !narrow || reading {
            panes = panes.push(if app.tab == Tab::Status { status(app, c, narrow) } else { talk(narrow).into() });
        }
        panes.into()
    })
    .into()
}

fn rgb(hex: u32) -> Color {
    theme::Hex(hex).color()
}

fn fill(color: Color, radius: f32) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(color.into()),
        border: Border::default().rounded(radius),
        ..Default::default()
    }
}

/// A box to type in, without the hard edge.
fn field(c: Colors, radius: f32) -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
    move |_, status| text_input::Style {
        background: c.background.into(),
        border: Border {
            color: if matches!(status, text_input::Status::Focused { .. }) { c.accent } else { c.text.scale_alpha(0.15) },
            width: 1.0,
            radius: radius.into(),
        },
        icon: c.text.scale_alpha(0.6),
        placeholder: c.text.scale_alpha(0.6),
        value: c.text,
        selection: c.accent.scale_alpha(0.35),
    }
}

/// The message box lies in a frame that it shares with its buttons.
fn bare(c: Colors) -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
    move |theme, status| text_input::Style { background: Color::TRANSPARENT.into(), border: Border::default(), ..field(c, 0.0)(theme, status) }
}

/// An icon without a square of its own, except while it is on or under the pointer.
fn flat<'a>(code: char, name: &'a str, on: bool, c: Colors, msg: Msg) -> Element<'a, Msg> {
    let face = button(container(icon::icon(code, 18.0)).center(22)).padding(9).on_press(msg).style(move |_, status| button::Style {
        background: (on || status == button::Status::Hovered).then(|| c.text.scale_alpha(0.12).into()),
        text_color: c.text,
        border: Border::default().rounded(10),
        ..Default::default()
    });
    let name = container(text(name).size(12).color(theme::ink(c.text))).padding([4, 9]).style(fill(c.text, 6.0));
    iced::widget::tooltip(face, name, Position::Top).gap(6).into()
}

fn pill<'a, M: Clone + 'a>(label: impl text::IntoFragment<'a>, on: bool, c: Colors, msg: M) -> Element<'a, M> {
    button(text(label).size(13))
        .padding([5, 12])
        .style(move |_, _| button::Style {
            background: Some(if on { c.accent } else { c.background }.into()),
            text_color: if on { theme::ink(c.accent) } else { c.text },
            border: Border::default().rounded(8),
            ..Default::default()
        })
        .on_press(msg)
        .into()
}

/// A list row that is highlighted when selected or hovered.
fn row_style(selected: bool, c: Colors) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| button::Style {
        background: (selected || status == button::Status::Hovered).then(|| c.background.into()),
        text_color: c.text,
        border: Border::default().rounded(10),
        ..Default::default()
    }
}

fn rail(app: &App, c: Colors) -> Element<'_, Msg> {
    let settings = app.page.is_some();
    let tab = |code, name, tab| icon_button(code, name, !settings && app.tab == tab, c, Position::Right, Msg::Tab(tab));
    container(column![
        text("W").size(24).color(c.accent),
        space().height(16),
        tab(icon::CHATS, "Chats", Tab::Chats),
        tab(icon::STATUS, "Status", Tab::Status),
        tab(icon::COMMUNITY, "Communities", Tab::Communities),
        tab(icon::FOLDER, "Files, photos and links", Tab::Files),
        (app.faces.len() > 1).then(|| tab(icon::INBOX, "New messages in all accounts", Tab::Inbox)),
        space().height(Fill),
        (app.faces.len() > 1).then(|| column(app.faces.iter().map(|face| account(face, face.id == app.id, c))).spacing(6)),
        icon_button(if app.settings.blur { icon::HIDE } else { icon::SHOW }, if app.settings.blur { "Stop blurring" } else { "Blur names and messages" }, app.settings.blur, c, Position::Right, Msg::Blur),
        icon_button(icon::MOON, "Focus mode", app.focusing(), c, Position::Right, Msg::FocusPage(true)),
        icon_button(icon::SETTINGS, "Settings", settings, c, Position::Right, Msg::ShowSettings),
    ].spacing(6).align_x(Center))
    .padding([16, 4])
    .center_x(64)
    .height(Fill)
    .style(fill(c.background, 0.0))
    .into()
}

/// One of my accounts: its first letter, and how many of its chats have new messages.
fn account<'a>(face: &'a Face, on: bool, c: Colors) -> Element<'a, Msg> {
    let first = face.name.chars().find(|ch| ch.is_alphanumeric()).unwrap_or('?').to_uppercase().to_string();
    let square = button(container(text(first).size(16)).center(36)).padding(2).on_press(Msg::Account(face.id)).style(move |_, status| button::Style {
        background: Some(if on { c.accent.scale_alpha(0.25) } else { c.text.scale_alpha(if status == button::Status::Hovered { 0.2 } else { 0.1 }) }.into()),
        text_color: c.text,
        border: Border { color: if on { c.accent } else { Color::TRANSPARENT }, width: 2.0, radius: 20.0.into() },
        ..Default::default()
    });
    let unread = face.unread.len();
    let count = (unread > 0 && !on).then(|| {
        let count = text(if unread > 99 { "99+".into() } else { unread.to_string() }).size(10).color(theme::ink(c.accent));
        container(container(count).padding([1, 5]).style(fill(c.accent, 7.0))).align_right(40)
    });
    let name = container(text(&face.name).size(12).color(theme::ink(c.text))).padding([4, 9]).style(fill(c.text, 6.0));
    iced::widget::tooltip(stack![square].push(count), name, Position::Right).gap(6).into()
}

const WARNING: &str = "Waless is an unofficial app. WhatsApp's terms do not allow unofficial apps, and it can ban a number that uses one. Use a spare number first.";

fn login(app: &App, c: Colors) -> Element<'_, Msg> {
    let mut card = match &app.phone {
        Some(phone) => with_number(phone, c),
        None => with_qr(app, c),
    };
    if !app.notice.is_empty() {
        card = card.push(text(&app.notice).center());
    }
    if app.faces.len() > 1 {
        card = card.push(labeled(icon::CLOSE, "Remove this account", false, c, Msg::RemoveAccount));
        if app.me.is_some() {
            card = card.push(text("Its saved chats stay on this PC.").size(13));
        }
    }
    container(scrollable(container(card).padding(32).style(fill(c.panel, 16.0)))).center(Fill).into()
}

fn with_number(phone: &Phone, c: Colors) -> iced::widget::Column<'_, Msg> {
    let mut card = column![text("Link with your phone number").size(24)].spacing(16).align_x(Center).max_width(460);
    if let Step::Code(code) = &phone.step {
        let (first, last) = code.split_at_checked(4).unwrap_or((code, ""));
        card = card
            .push(container(text(format!("{first}-{last}")).size(38).color(c.accent)).padding([14, 26]).style(fill(c.background, 12.0)))
            .push(text("On your phone, open WhatsApp, go to Linked devices, choose Link a device, then Link with phone number instead. Type this code there within 3 minutes.").center());
    } else {
        let mut number = text_input("62 812 3456 7890", &phone.number).id("phone").style(field(c, 10.0)).size(18).padding(12).width(340);
        if phone.step == Step::Type {
            number = number.on_input(|n| Msg::Phone(Some(n))).on_submit(Msg::GetCode);
        }
        card = card.push(text("Type the number of this WhatsApp account, starting with the country code.").center()).push(number);
    }
    if !phone.notice.is_empty() {
        card = card.push(text(&phone.notice).center());
    }
    card = match phone.step {
        Step::Type => card.push(text(WARNING).size(13).center()).push(labeled(icon::PHONE, "Get a code", true, c, Msg::GetCode)),
        Step::Wait => card.push(text("Connecting to WhatsApp...")),
        Step::Asked => card.push(text("Asking for a code...")),
        Step::Code(_) => card.push(labeled(icon::RETRY, "Get a new code", false, c, Msg::GetCode)),
    };
    card.push(labeled(icon::QR, "Use a QR code instead", false, c, Msg::Phone(None)))
}

fn with_qr(app: &App, c: Colors) -> iced::widget::Column<'_, Msg> {
    let mut card = column![text("Link your account").size(24)].spacing(16).align_x(Center).max_width(460);
    card = match &app.link {
        Link::Qr(data) => card
            .push(container(qr_code(data).cell_size(5).style(|_| qr_code::Style { cell: Color::BLACK, background: Color::WHITE })).padding(14).style(fill(Color::WHITE, 12.0)))
            .push(text("On your phone, open WhatsApp, go to Linked devices, choose Link a device, and scan this code. It changes every few moments.").center()),
        Link::Off(why) => {
            if !why.is_empty() {
                card = card.push(text(why).center());
            }
            card.push(text(WARNING).center())
                .push(labeled(icon::QR, "Show QR code", true, c, Msg::Connect))
        }
        _ => card.push(text("Connecting to WhatsApp...")),
    };
    card.push(labeled(icon::PHONE, "Use a phone number instead", false, c, Msg::Phone(Some(String::new()))))
}

/// Someone's photo, or their first letter until there is one.
fn avatar<'a>(app: &App, jid: &str, name: &str, size: u32, c: Colors) -> Element<'a, Msg> {
    let pic = Pic::Avatar(jid.into());
    let face: Element<_> = match app.pictures.get(&pic) {
        Some(photo) => image(photo.clone()).width(size).height(size).into(),
        None => {
            let first = name.chars().find(|ch| ch.is_alphanumeric()).unwrap_or('?');
            container(text(first.to_uppercase().to_string()).size(size as f32 * 0.4).color(theme::ink(c.accent)))
                .center(size)
                .style(fill(c.accent, 14.0))
                .into()
        }
    };
    // Every sensor that comes into view rebuilds the window, so settled ones go.
    if app.pictures.contains_key(&pic) || app.failed.contains(&pic) {
        return face;
    }
    sensor(face).key(jid.to_string()).on_show(move |_| Msg::Need { pic: pic.clone(), fetch: true }).into()
}

fn local(time: i64, format: &str) -> String {
    let time = jiff::Timestamp::from_second(time).unwrap_or_default();
    time.to_zoned_datetime(TimeZone::system()).strftime(format).to_string()
}

fn day(time: i64) -> String {
    const DAY: &str = "%d %B %Y";
    let now = jiff::Timestamp::now().as_second();
    let day = local(time, DAY);
    if day == local(now, DAY) {
        "Today".into()
    } else if day == local(now - 86_400, DAY) {
        "Yesterday".into()
    } else {
        day
    }
}

/// The short date for a list: a time today, a weekday this week, then a date.
fn when(time: i64) -> String {
    match day(time).as_str() {
        "Today" => local(time, "%H:%M"),
        "Yesterday" => "Yesterday".into(),
        _ if jiff::Timestamp::now().as_second() - time < 6 * 86_400 => local(time, "%A"),
        _ => local(time, "%d/%m/%y"),
    }
}

/// Whether someone waits in this chat: `Some(true)` when it is me who waits, `Some(false)` when it is them.
fn waits(chat: &Chat, now: i64) -> Option<bool> {
    let age = now - chat.time;
    let talk = !chat.group && !chat.archived && !chat.settled && !chat.blocked && !chat.last.is_empty() && !chat.name.ends_with(" (You)");
    // Older than two weeks is over, and nobody has to answer within the hour.
    (talk && age < 14 * 86_400 && (!chat.mine || age > 3600)).then_some(chat.mine)
}

fn visible<'a>(chats: &'a [Chat], lists: &[List], search: &str, filter: &Filter, archived: bool) -> Vec<&'a Chat> {
    let search = search.trim().to_lowercase();
    let now = jiff::Timestamp::now().as_second();
    chats
        .iter()
        .filter(|chat| {
            // Searching looks everywhere, archived chats too.
            !chat.community
                && (chat.archived == archived || !search.is_empty())
                && (chat.time > 0 || chat.archived || !search.is_empty())
                && chat.name.to_lowercase().contains(&search)
                && match filter {
                    Filter::All => true,
                    Filter::Unread => chat.unread > 0 || chat.marked,
                    Filter::Favorites => chat.favorite,
                    Filter::Groups => chat.group,
                    Filter::Waiting => waits(chat, now).is_some(),
                    Filter::List(id) => lists.iter().any(|list| list.id == *id && list.chats.contains(&chat.jid)),
                }
        })
        .collect()
}

/// One line that ends with the last word that fits. Cutting it with `clip` instead would
/// make the CPU renderer clear a mask as large as the window, for every row, in every frame.
fn one_line<'a>(words: impl text::IntoFragment<'a>, size: f32) -> iced::widget::Text<'a> {
    text(words).size(size).width(Fill).height(size * 1.3 - 3.0).wrapping(text::Wrapping::WordOrGlyph)
}

fn list_row<'a>(face: Element<'a, Msg>, name: &'a str, last: String, side: Element<'a, Msg>, on: bool, c: Colors, msg: Msg) -> Element<'a, Msg> {
    button(row![
        face,
        column![
            one_line(name, 17.0),
            one_line(last, 14.0).color(c.text.scale_alpha(0.75)),
        ].spacing(8).width(Fill),
        side,
    ].spacing(14).align_y(Center))
    .padding(12)
    .width(Fill)
    .style(row_style(on, c))
    .on_press(msg)
    .into()
}

fn chat_row<'a>(app: &App, chat: &'a Chat, c: Colors) -> Element<'a, Msg> {
    let fresh = chat.unread > 0;
    let mut marks = row![].spacing(6).align_y(Center);
    if chat.pinned {
        marks = marks.push(icon::icon(icon::PIN, 13.0));
    }
    if chat.muted {
        marks = marks.push(icon::icon(icon::SILENT, 13.0));
    }
    if !fresh && chat.marked {
        marks = marks.push(container(space().width(12).height(12)).style(fill(c.accent, 6.0)));
    }
    if fresh {
        let count = if chat.unread > 999 { "999+".into() } else { chat.unread.to_string() };
        marks = marks.push(container(text(count).size(12).color(theme::ink(c.accent))).padding([2, 8]).style(fill(c.accent, 7.0)));
    }
    let time = if chat.time > 0 { when(chat.time) } else { String::new() };
    let side = column![text(time).size(12).color(if fresh { c.accent } else { c.text.scale_alpha(0.75) }), marks].spacing(7).align_x(Right);
    let last = if chat.mine { format!("You: {}", chat.last) } else { chat.last.clone() };
    let on = app.open.as_ref().is_some_and(|open| open.jid == chat.jid);
    // In its community's list, this group is known by what it does.
    let (face, name) = if chat.announce && app.tab == Tab::Communities {
        (container(icon::icon(icon::MEGAPHONE, 20.0).color(c.accent)).center(52).style(fill(c.accent.scale_alpha(0.18), 14.0)).into(), "Announcements")
    } else {
        (avatar(app, &chat.jid, &chat.name, 52, c), chat.name.as_str())
    };
    let row = list_row(face, name, last, side.into(), on, c, Msg::Open(chat.clone()));
    // Someone found by searching my contacts has no chat to change yet.
    if chat.time == 0 && !chat.archived {
        return veil(app.settings.blur, c.text, row);
    }
    let row = veil(app.settings.blur, c.text, row);
    mouse_area(row).on_right_press(Msg::Menu(menu::Msg::Open(chat.clone()))).into()
}

fn poster_row<'a>(app: &App, p: &'a Poster, c: Colors) -> Element<'a, Msg> {
    let on = app.poster.as_ref().is_some_and(|open| open.jid == p.jid);
    let posted = format!("{} at {}", day(p.time), local(p.time, "%H:%M"));
    // The ring says there is something new; without it the space stays, so names line up.
    let ring = if p.unseen > 0 { c.accent } else { Color::TRANSPARENT };
    let face = container(avatar(app, &p.jid, &p.name, 46, c)).padding(3).style(move |_| container::Style {
        border: Border { color: ring, width: 2.0, radius: 16.0.into() },
        ..Default::default()
    });
    veil(app.settings.blur, c.text, list_row(face.into(), &p.name, posted, text(p.count).size(12).into(), on, c, Msg::Poster(p.clone())))
}

fn note<'a>(words: &'a str) -> Element<'a, Msg> {
    container(text(words)).padding(16).into()
}

fn side(app: &App, c: Colors) -> Element<'_, Msg> {
    let title = match app.tab {
        Tab::Chats if app.archive => "Archived",
        Tab::Chats => "Chats",
        Tab::Status => "Status",
        Tab::Communities => "Communities",
        Tab::Files => "Files",
        Tab::Inbox => "All accounts",
    };
    let mut head = row![].spacing(10).align_y(Center);
    if app.archive {
        head = head.push(icon_button(icon::BACK, "Back to chats", false, c, Position::Right, Msg::Archive(false)));
    }
    let mut list = column![head.push(text(title).size(24))].spacing(12);
    if app.tab == Tab::Status {
        list = column![row![
            container(text("Status").size(24)).width(Fill),
            icon_button(icon::PLUS, "Add a status", app.poster.is_none(), c, Position::Bottom, Msg::Compose),
        ].align_y(Center)].spacing(12);
    }
    if app.tab == Tab::Communities {
        list = column![row![
            container(text("Communities").size(24)).width(Fill),
            icon_button(icon::PLUS, "New community", app.naming.is_some(), c, Position::Bottom, Msg::Naming(Some(String::new()))),
        ].align_y(Center)].spacing(12);
    }
    if !app.notice.is_empty() {
        list = list.push(text(&app.notice).size(13));
    }
    list = match &app.link {
        Link::Off(why) if !demo() => list.push(text(why).size(13)).push(labeled(icon::RETRY, "Reconnect", true, c, Msg::Connect)),
        Link::Starting => list.push(text("Connecting...").size(13)),
        Link::Offline => list.push(text("No connection. Trying again...").size(13)),
        _ => list,
    };
    list = list.push(focus::alerts(app, c));
    let rows = match app.tab {
        Tab::Files => {
            let (top, rows) = files::view(app, c);
            list = list.push(top);
            rows
        }
        Tab::Inbox => focus::inbox(app, c),
        Tab::Chats => {
            list = list.push(text_input("Search or start a chat", &app.search).id("search").on_input(Msg::Search).style(field(c, 10.0)).padding(11).icon(text_input::Icon {
                font: icon::FONT,
                code_point: icon::SEARCH,
                size: Some(14.into()),
                spacing: 8.0,
                side: text_input::Side::Left,
            }));
            if !app.archive {
                let now = jiff::Timestamp::now().as_second();
                let count = |groups: bool| app.chats.iter().filter(|chat| !chat.archived && !chat.community && (chat.unread > 0 || chat.marked) && (chat.group || !groups)).count();
                let label = |name: &str, n: usize| if n > 0 { format!("{name} {n}") } else { name.to_string() };
                let choice = |name: String, filter: Filter| pill(name, app.filter == filter, c, Msg::Filter(filter));
                let mut pills = vec![
                    choice("All".into(), Filter::All),
                    choice(label("Unread", count(false)), Filter::Unread),
                    choice(label("Waiting", app.chats.iter().filter(|chat| waits(chat, now) == Some(false)).count()), Filter::Waiting),
                    choice("Favorites".into(), Filter::Favorites),
                    choice(label("Groups", count(true)), Filter::Groups),
                ];
                pills.extend(app.lists.iter().map(|list| choice(list.name.clone(), Filter::List(list.id.clone()))));
                list = list.push(row(pills).spacing(6).wrap());
            }
            chat_rows(app, c)
        }
        Tab::Status if app.posters.is_empty() => note("Status updates from the last 24 hours appear here."),
        Tab::Status => {
            let (mine, others): (Vec<_>, Vec<_>) = app.posters.iter().partition(|p| p.jid == store::STATUS);
            let mut rows = column(mine.into_iter().map(|p| poster_row(app, p, c)));
            if !others.is_empty() {
                rows = rows.push(container(text("Recent").size(13).color(c.accent)).padding([10, 12]));
            }
            rows.extend(others.into_iter().map(|p| poster_row(app, p, c))).into()
        }
        Tab::Communities => communities(app, c),
    };
    container(list.push(smooth(scrollable(rows).spacing(4).height(Fill)))).padding(14).height(Fill).style(fill(c.panel, 0.0)).into()
}

fn communities(app: &App, c: Colors) -> Element<'_, Msg> {
    let mut rows = column![].spacing(4);
    rows = rows.push(match &app.naming {
        Some(name) => Element::from(row![
            text_input("Community name", name).on_input(|n| Msg::Naming(Some(n))).on_submit(Msg::Create).style(field(c, 10.0)).padding(11),
            labeled(icon::PLUS, "Create", true, c, Msg::Create),
            labeled(icon::CLOSE, "Cancel", false, c, Msg::Naming(None)),
        ].spacing(8).padding(12).align_y(Center)),
        None => button(row![
            container(icon::icon(icon::COMMUNITY, 22.0).color(theme::ink(c.accent))).center(48).style(fill(c.accent, 14.0)),
            text("New community").size(16),
        ].spacing(14).align_y(Center)).padding(12).width(Fill).style(row_style(false, c)).on_press(Msg::Naming(Some(String::new()))).into(),
    });
    for (i, community) in app.chats.iter().filter(|chat| chat.community).enumerate() {
        if i > 0 {
            rows = rows.push(container(space().width(Fill).height(1)).style(fill(c.text.scale_alpha(0.15), 0.0)));
        }
        rows = rows.push(row![
            avatar(app, &community.jid, &community.name, 48, c),
            one_line(&community.name, 17.0).font(Font { weight: iced::font::Weight::Semibold, ..Font::with_name("Segoe UI") }),
        ].spacing(14).padding(12).align_y(Center));
        let (first, others): (Vec<_>, Vec<_>) = app.chats.iter().filter(|chat| chat.parent.as_ref() == Some(&community.jid)).partition(|chat| chat.announce);
        let all = app.expanded.contains(&community.jid);
        let shown = if all { others.len() } else { 1 };
        rows = rows.extend(first.into_iter().chain(others.iter().take(shown).copied()).map(|chat| chat_row(app, chat, c)));
        if others.len() > 1 {
            let label = if all { "Show less" } else { "View all" };
            rows = rows.push(button(text(label).size(15).color(c.accent)).padding(iced::Padding::from(12).left(78)).width(Fill).style(row_style(false, c)).on_press(Msg::Expand(community.jid.clone())));
        }
    }
    rows.into()
}

/// A picture that an early version did not keep; my phone may still have it.
fn lost(m: &Message) -> bool {
    m.kind == Kind::Text && (m.text.starts_with("📷 Photo") || m.text.starts_with("🎬 Video") || m.text == "Sticker (open on your phone)")
}

fn chat_rows(app: &App, c: Colors) -> Element<'_, Msg> {
    let searching = !app.search.trim().is_empty();
    let shown = visible(&app.chats, &app.lists, &app.search, &app.filter, app.archive);
    let mut rows = column![];
    if app.filter == Filter::Waiting && !searching {
        rows = rows.push(focus::reminders(app, c));
    }
    let mut archived = app.chats.iter().filter(|chat| chat.archived && !chat.community).peekable();
    if archived.peek().is_some() && !app.archive && !searching && app.filter == Filter::All {
        let unread = archived.filter(|chat| chat.unread > 0 || chat.marked).count();
        let unread = (unread > 0).then(|| text(unread).size(13));
        rows = rows.push(
            button(row![container(icon::icon(icon::ARCHIVE, 19.0)).center_x(52), text("Archived").size(16).width(Fill), unread].spacing(14).align_y(Center))
                .padding(12)
                .width(Fill)
                .style(row_style(false, c))
                .on_press(Msg::Archive(true)),
        );
    }
    let new: Vec<_> = app.contacts.iter().filter(|person| !shown.iter().any(|chat| chat.jid == person.jid)).collect();
    if shown.is_empty() && new.is_empty() {
        let none = app.chats.is_empty() && !searching;
        return rows.push(note(if none { "Your chats will appear here. The first time can take a few minutes." } else if app.filter == Filter::Waiting && !searching { "Nobody is waiting for an answer." } else { "No chats match." })).into();
    }
    if app.filter == Filter::Waiting && !searching {
        // Whoever has waited longest comes first.
        let (mut me, mut them): (Vec<_>, Vec<_>) = shown.into_iter().partition(|chat| chat.mine);
        for (title, list) in [("You have not answered", &mut them), ("They have not answered", &mut me)] {
            if !list.is_empty() {
                list.sort_by_key(|chat| chat.time);
                rows = rows.push(container(text(title).size(13).color(c.accent)).padding([10, 12]));
                rows = rows.extend(list.iter().map(|chat| chat_row(app, chat, c)));
            }
        }
        return rows.into();
    }
    rows = rows.extend(shown.into_iter().map(|chat| chat_row(app, chat, c)));
    if !new.is_empty() {
        rows = rows.push(container(text("Contacts").size(13).color(c.accent)).padding([10, 12]));
        rows = rows.extend(new.into_iter().map(|person| chat_row(app, person, c)));
    }
    rows.into()
}

/// The page for writing a status.
fn composer(app: &App, c: Colors, narrow: bool) -> Element<'_, Msg> {
    let status = &app.composer;
    let back = rgb(BACKGROUNDS[status.color]);
    let mut page = column![].spacing(16).max_width(460);
    if narrow {
        page = page.push(icon_button(icon::BACK, "Back", false, c, Position::Bottom, Msg::Back));
    }
    page = page.push(text("Share a status").size(24)).push(text("It disappears after 24 hours.").size(14));
    let hint = if let Some(preview) = &status.preview {
        page = page.push(container(image(preview.clone())).center_x(Fill));
        "Add a caption"
    } else {
        let words = if status.text.trim().is_empty() { "Your words appear here" } else { status.text.trim() };
        page = page.push(container(text(words).size(22).color(Color::WHITE).center()).center_x(Fill).center_y(190).padding(20).clip(true).style(fill(back, 14.0)));
        page = page.push(row(BACKGROUNDS.iter().enumerate().map(|(i, color)| {
            let color = rgb(*color);
            let edge = if i == status.color { c.text } else { Color::TRANSPARENT };
            button(space().width(26).height(26))
                .padding(0)
                .style(move |_, _| button::Style {
                    background: Some(color.into()),
                    border: Border { color: edge, width: 2.0, radius: 8.0.into() },
                    ..Default::default()
                })
                .on_press(Msg::StatusColor(i))
                .into()
        })).spacing(8));
        "Type a status"
    };
    page = page.push(text_input(hint, &status.text).on_input(Msg::StatusText).style(field(c, 10.0)).padding(11));
    let mut actions = row![].spacing(8);
    actions = actions.push(if status.photo.is_some() {
        labeled(icon::DELETE, "Remove photo", false, c, Msg::DropPhoto)
    } else {
        labeled(icon::PHOTO, "Add a photo", false, c, Msg::PickPhoto)
    });
    let ready = matches!(status.audience, Some(Ok(_))) && (!status.text.trim().is_empty() || status.photo.is_some());
    if status.posting {
        actions = actions.push(text("Posting...").size(13));
    } else if ready {
        actions = actions.push(labeled(icon::SEND, "Post status", true, c, Msg::Post));
    }
    page = page.push(actions.align_y(Center));
    page = page.push(text(match &status.audience {
        Some(Ok(who)) => who,
        Some(Err(why)) => why,
        None if matches!(app.link, Link::Online) => "Checking who can see your status...",
        None => "Connect first to post a status.",
    }).size(13));
    page = page.push(text(&status.notice).size(13));
    scrollable(container(page).center_x(Fill).padding(24)).height(Fill).width(Fill).into()
}

/// One person's status updates.
fn status(app: &App, c: Colors, narrow: bool) -> Element<'_, Msg> {
    let Some(poster) = &app.poster else {
        return composer(app, c, narrow);
    };
    let mut header = row![].spacing(12).align_y(Center);
    if narrow {
        header = header.push(icon_button(icon::BACK, "Back", false, c, Position::Bottom, Msg::Back));
    }
    header = header.push(avatar(app, &poster.jid, &poster.name, 40, c)).push(text(&poster.name).size(17));
    let updates = column(app.messages.iter().map(|m| bubble(app, store::STATUS, m, false, c))).spacing(10).padding([16, 24]);
    column![
        container(header).padding(10).width(Fill).style(fill(c.panel, 0.0)),
        smooth(scrollable(updates).id("messages").anchor_bottom().height(Fill)),
    ]
    .width(Fill)
    .into()
}

fn conversation(app: &App, c: Colors, narrow: bool) -> Element<'_, Msg> {
    let Some(chat) = &app.open else {
        return container(text("Pick a chat to start.")).center(Fill).into();
    };
    let mut header = row![].spacing(12).align_y(Center);
    if narrow {
        header = header.push(icon_button(icon::BACK, "Back", false, c, Position::Bottom, Msg::Back));
    }
    let who = row![avatar(app, &chat.jid, &chat.name, 40, c), one_line(&chat.name, 17.0)].spacing(12).align_y(Center);
    header = header.push(container(veil(app.settings.blur, c.text, who)).width(Fill));
    let mini = app.mini.is_some();
    if !mini {
        header = header.push(icon_button(icon::NOTE, "Private note", !app.note.is_empty(), c, Position::Bottom, Msg::Noting(None)));
    }
    if chat.time > 0 && !mini {
        let pin = if chat.pinned { "Unpin" } else { "Pin to top" };
        let archive = if chat.archived { "Move out of archive" } else { "Archive" };
        header = header
            .push(icon_button(icon::PIN, pin, chat.pinned, c, Position::Bottom, Msg::SetPinned(chat.jid.clone(), !chat.pinned)))
            .push(icon_button(icon::ARCHIVE, archive, chat.archived, c, Position::Bottom, Msg::SetArchived(chat.jid.clone(), !chat.archived)));
    }

    header = header.push(if mini { icon_button(icon::FULL, "Normal window", false, c, Position::Bottom, Msg::Mini(false)) } else { icon_button(icon::MINI, "Small window on top", false, c, Position::Bottom, Msg::Mini(true)) });

    let mut lines = column![].spacing(6).padding([12, 24]);
    // Something always stands here, so the messages keep their places.
    let older = app.messages.len() as u32 == app.limit && app.at.is_none();
    lines = lines.push(container(older.then(|| pill("Show older messages", false, c, Msg::Older))).center_x(Fill));
    let mut before: Option<(&Message, String)> = None;
    for m in &app.messages {
        let today = day(m.time);
        let new_day = before.as_ref().is_none_or(|(_, d)| *d != today);
        if new_day {
            let label = container(text(today.clone()).size(12)).padding([3, 10]).style(fill(c.panel, 8.0));
            lines = lines.push(container(label).center_x(Fill));
        }
        let named = chat.group && !m.mine && (new_day || before.as_ref().is_none_or(|(b, _)| b.sender != m.sender || b.mine));
        lines = lines.push(bubble(app, &chat.jid, m, named, c));
        before = Some((m, today));
    }
    if app.messages.is_empty() {
        lines = lines.push(container(text(if app.catching { "Nothing here mentions you, and there are no links, files or polls." } else { "No messages yet." }).color(c.text.scale_alpha(0.75))).center_x(Fill).padding(24));
    }
    // Bars come and go in columns of their own: a widget whose place changes forgets its cursor and scroll position.
    let mut above = column![container(header).padding(10).width(Fill).style(fill(c.panel, 0.0))].width(Fill);
    if let Some(note) = &app.noting {
        let edit = text_input("Only you can see this note", note).id("note").on_input(|n| Msg::Noting(Some(n))).on_submit(Msg::SaveNote).style(field(c, 8.0)).size(14).padding(8);
        above = above.push(container(row![icon::icon(icon::NOTE, 14.0), edit, labeled(icon::SAVE, "Save", true, c, Msg::SaveNote)].spacing(12).align_y(Center)).padding([6, 14]).style(fill(c.panel, 0.0)));
    } else if !app.note.is_empty() {
        let line = container(row![icon::icon(icon::NOTE, 14.0).color(c.accent), text(&app.note).size(13).width(Fill)].spacing(12).align_y(Center)).padding([6, 14]);
        above = above.push(container(veil(app.settings.blur, c.text, mouse_area(line).on_press(Msg::Noting(None)))).width(Fill).style(fill(c.panel, 0.0)));
    }
    if let Some(m) = &app.pinned {
        above = above.push(veil(app.settings.blur, c.text, actions::pinned(m, c)));
    }
    if app.at.is_some() {
        let bar = row![one_line("These are older messages.", 13.0), labeled(icon::DOWN, "Go to the newest", true, c, Msg::Newest)].spacing(8).align_y(Center);
        above = above.push(container(bar).padding([6, 14]).style(fill(c.panel, 0.0)));
    }
    if app.missed.contains_key(&chat.jid) {
        let words = if app.catching { "Mentions, answers to you, links, files, polls and popular messages" } else { "You missed a lot here." };
        let show = if app.catching { labeled(icon::CHATS, "Show all", false, c, Msg::Catching(false)) } else { labeled(icon::CATCH_UP, "Only what matters", true, c, Msg::Catching(true)) };
        let bar = row![one_line(words, 13.0), show, labeled(icon::CLOSE, "Done", false, c, Msg::Caught)].spacing(8).align_y(Center);
        above = above.push(container(bar).padding([6, 14]).style(fill(c.panel, 0.0)));
    }
    // A click beside the messages goes on writing.
    let talk = mouse_area(smooth(scrollable(lines).id("messages").anchor_bottom().height(Fill))).on_press(Msg::Write);
    let talk = stack![talk].push(app.adding.as_ref().map(|page| attach::view(page, c)));
    let mut below = column![];
    // The list, where it usually stands, is not on screen now.
    if narrow && !app.notice.is_empty() {
        below = below.push(container(text(&app.notice).size(13)).padding([6, 14]).width(Fill).style(fill(c.panel, 0.0)));
    }
    if let Some(m) = &app.replying {
        below = below.push(veil(app.settings.blur, c.text, actions::replying(m, c)));
    }
    if !app.attached.is_empty() {
        let files = app.attached.iter().enumerate().map(|(i, (file, preview))| {
            let mut face = row![].spacing(8).height(72).align_y(Center);
            if let Some(preview) = preview {
                face = face.push(image(preview.clone()).height(72));
                if media::is_video(&file.path) {
                    face = face.push(icon::icon(icon::PLAY, 16.0));
                }
            } else {
                let name = file.path.file_name().unwrap_or_default().to_string_lossy().chars().take(40).collect::<String>();
                face = face.push(icon::icon(if file.plain { icon::DOCUMENT } else { icon::AUDIO }, 20.0)).push(text(name).size(14));
            }
            face.push(icon_button(icon::CLOSE, "Remove", false, c, Position::Top, Msg::Detach(i))).into()
        });
        below = below.push(container(row(files).spacing(14).wrap()).padding([8, 14]).width(Fill).style(fill(c.panel, 0.0)));
    }
    if let Some(panel) = &app.panel {
        below = below.push(stickers::view(app, panel, c));
    }
    below = below.push(focus::replies_view(app, c));
    let write = container(container(row![
        flat(icon::PLUS, "Attach", app.adding.is_some(), c, Msg::Adding(attach::Msg::Toggle)),
        flat(icon::STICKER, "Stickers and emoji", app.panel.is_some(), c, Msg::Panel(stickers::Msg::Toggle)),
        text_input(if app.attached.is_empty() { "Type a message" } else { "Add a caption" }, &app.draft).id("draft").on_input(Msg::Draft).on_submit(Msg::Send).style(bare(c)).size(15).padding([10, 8]),
        icon_button(icon::SEND, "Send", true, c, Position::Top, Msg::Send),
    ].spacing(2).align_y(Center)).padding(5).style(fill(c.background, 14.0)))
        .padding([8, 14])
        .style(fill(c.panel, 0.0));
    column![above, talk, below, write].width(Fill).into()
}

/// A sticker, or an empty space of the same size while it loads.
/// With `auto` it moves whenever it is in view, otherwise under the pointer.
fn picture<'a>(app: &App, pic: Pic, size: Size, auto: bool) -> Element<'a, Msg> {
    let face: Element<_> = match (app.moving.get(&pic), app.pictures.get(&pic)) {
        (Some(reel), _) => moving(reel.clone(), size, app.focused),
        (_, Some(found)) => image(found.clone()).width(size.width).height(size.height).content_fit(ContentFit::Contain).into(),
        _ => container(icon::icon(icon::STICKER, 22.0)).center_x(size.width).center_y(size.height).into(),
    };
    if auto {
        let shown = pic.clone();
        return sensor(face).key(pic.clone()).on_show(move |_| Msg::Play(shown.clone())).on_hide(Msg::Rest(pic)).into();
    }
    let face = mouse_area(face).on_enter(Msg::Play(pic.clone())).on_exit(Msg::Rest(pic.clone()));
    sensor(face).key(pic.clone()).on_show(move |_| Msg::Need { pic: pic.clone(), fetch: true }).into()
}

/// A GIF that plays in its bubble.
fn gif<'a>(app: &App, pic: Pic) -> Element<'a, Msg> {
    let shape = match app.pictures.get(&pic) {
        Some(Handle::Rgba { width, height, .. }) => *height as f32 / *width as f32,
        _ => 0.7,
    };
    picture(app, pic, Size::new(240.0, (240.0 * shape).min(320.0)), true)
}

/// A photo to open. It downloads by itself once it is in view; the button is for when that failed.
fn photo<'a>(app: &App, pic: Pic, c: Colors) -> Element<'a, Msg> {
    let face: Element<_> = match app.pictures.get(&pic) {
        Some(found) => mouse_area(image(found.clone())).on_press(Msg::View(pic.clone())).interaction(iced::mouse::Interaction::Pointer).into(),
        None if app.shapes.contains_key(&pic) => space().width(app.shapes[&pic].width).height(app.shapes[&pic].height).into(),
        None if app.asked.contains(&pic) => container(text("Downloading...").size(13)).center_x(200).padding(24).into(),
        None => labeled(icon::PHOTO, if app.failed.contains(&pic) { "Could not load. Try again" } else { "Show photo" }, false, c, Msg::Need { pic: pic.clone(), fetch: true }),
    };
    // Read a little before it comes into view, and dropped once it is well out of it.
    let gone = Msg::Gone(pic.clone());
    sensor(face).key(pic.clone()).anticipate(800).on_show(move |_| Msg::Need { pic: pic.clone(), fetch: true }).on_hide(gone).into()
}

/// A button that downloads a video once, then opens it in the PC's player.
fn video<'a>(app: &App, pic: Pic, name: &'a str, c: Colors) -> Element<'a, Msg> {
    if app.asked.contains(&pic) {
        return container(text("Downloading...").size(13)).center_x(200).padding(24).into();
    }
    let label = if app.failed.contains(&pic) { "Could not open. Try again" } else { name };
    labeled(icon::PLAY, label, false, c, Msg::Need { pic, fetch: true })
}

/// The blue of ticks and web addresses, readable on this color.
fn blue(under: Color) -> Color {
    rgb(if theme::ink(under) == Color::WHITE { 0x53bdeb } else { 0x0277bd })
}

/// How far my message got: a clock while it waits, one tick when sent, two when delivered, two blue ones when read.
fn ticks<'a>(status: i64, soft: Color, under: Color) -> Element<'a, Msg> {
    let blue = blue(under);
    let tick = |color, pad: iced::Padding| container(icon::icon(icon::TICK, 12.0).color(color)).padding(pad);
    let two = |color| stack![tick(color, iced::Padding::ZERO.right(5)), tick(color, iced::Padding::ZERO.left(5))].into();
    match status {
        store::FAILED => text("Not sent").size(11).color(soft).into(),
        store::SENDING => icon::icon(icon::WAITING, 11.0).color(soft).into(),
        store::DELIVERED => two(soft),
        store::READ => two(blue),
        _ => tick(soft, iced::Padding::ZERO).into(),
    }
}

fn bubble<'a>(app: &'a App, chat: &str, m: &'a Message, named: bool, c: Colors) -> Element<'a, Msg> {
    let soft = c.text.scale_alpha(0.75);
    let pic = Pic::Media { chat: chat.into(), id: m.id.clone() };
    let is_gif = m.kind == Kind::Video && m.text.starts_with("GIF");
    // Pictures fill their bubble up to a thin edge; words keep some room around them.
    let framed = is_gif || (m.kind == Kind::Photo && (app.pictures.contains_key(&pic) || app.shapes.contains_key(&pic)));
    let inset = if framed { iced::Padding::from([2, 8]) } else { iced::Padding::ZERO };
    let mut body = column![].spacing(3);
    if named {
        body = body.push(container(text(&m.sender).size(13).color(c.accent)).padding(inset));
    }
    if let Some(quote) = &m.quote {
        body = body.push(container(text(quote).size(13).color(soft)).padding([5, 9]).style(fill(c.text.scale_alpha(0.1), 6.0)));
    }
    let caption = match m.kind {
        Kind::Photo => m.text.strip_prefix("📷 Photo: "),
        Kind::Video => m.text.strip_prefix(if is_gif { "GIF: " } else { "🎬 Video: " }),
        _ => None,
    };
    let over = framed && caption.is_none();
    let soft = if over { Color::WHITE } else { soft };
    let mut foot = row![].spacing(5).align_y(Center);
    if m.pinned {
        foot = foot.push(icon::icon(icon::PIN, 10.0).color(soft));
    }
    if m.starred {
        foot = foot.push(icon::icon(icon::STARRED, 10.0).color(soft));
    }
    let foot = foot.push(text(local(m.time, "%H:%M")).size(11).color(soft));
    // On a photo the time lies on black.
    let under = if over { Color::BLACK } else { c.mine };
    let foot = foot.push(m.mine.then(|| ticks(if chat == store::STATUS { m.status.min(store::SENT) } else { m.status }, soft, under)));
    let back = if m.mine { c.mine } else { c.theirs };
    let say = |what: &'a str| words(what, 15.0, blue(back), c.accent.scale_alpha(0.45));
    let face: Element<_> = match m.kind {
        Kind::Sticker => picture(app, pic, Size::new(150.0, 150.0), true),
        Kind::Photo => photo(app, pic, c),
        Kind::Video if is_gif => gif(app, Pic::Loop { chat: chat.into(), id: m.id.clone() }),
        Kind::Video => video(app, Pic::Video { chat: chat.into(), id: m.id.clone() }, "Play video", c),
        Kind::File => {
            let name = if m.text.starts_with("📄") { "Open" } else { "Play" };
            column![text(&m.text).size(15), video(app, Pic::File { chat: chat.into(), id: m.id.clone() }, name, c)].spacing(6).into()
        }
        Kind::Text if lost(m) => column![
            text(m.text.trim_end_matches(store::AWAY)).size(15),
            labeled(icon::RETRY, "Load from phone", false, c, Msg::Recover),
        ].spacing(3).into(),
        Kind::Text => say(&m.text),
    };
    let mut whole = if over {
        // The time lies on the picture.
        let time = container(foot).padding([2, 7]).style(fill(Color::BLACK.scale_alpha(0.5), 8.0));
        column![body.push(stack![face, container(time).padding(5).align_right(Fill).align_bottom(Fill)])]
    } else {
        body = body.push(face);
        if let Some(caption) = caption {
            body = body.push(container(say(caption)).padding(inset).max_width(320));
        }
        column![body, container(foot).padding(inset)]
    }
    .align_x(Right)
    .spacing(2);
    if m.mine && m.status == store::FAILED {
        whole = whole.push(labeled(icon::RETRY, "Retry", false, c, Msg::Retry(m.id.clone())));
    }
    let edge = if framed { iced::Padding::new(3.0) } else { iced::Padding::from([7, 12]) };
    let mut bubble: Element<_> = container(whole).padding(edge).max_width(460).style(fill(back, 12.0)).into();
    bubble = veil(app.settings.blur, c.text, bubble);
    if app.at.as_ref() == Some(&m.id) {
        bubble = container(bubble).padding(3).style(move |_| container::Style { border: Border { color: c.accent, width: 2.0, radius: 14.0.into() }, ..Default::default() }).into();
    }
    if chat != store::STATUS {
        let open = |page| Msg::Actions(actions::Msg::Open(m.id.clone(), page));
        let small = |code, page| button(icon::icon(code, 12.0)).padding(5).style(row_style(false, c)).on_press(open(page));
        // Beside the bubble there is always room for the smiley, so nothing moves when it appears.
        let slot = || space().width(36);
        let smiley: Element<_> = if m.text == store::DELETED || (m.mine && m.status < store::SENT) {
            slot().into()
        } else {
            container(button(icon::icon(icon::STICKER, 18.0)).padding(6).style(row_style(false, c)).on_press(open(actions::Page::React))).width(36).center_y(Fill).into()
        };
        let arrow = container(container(small(icon::DOWN, actions::Page::Main)).style(fill(back, 8.0))).padding(3);
        let gap = space().width(Fill);
        let (base, top) = if m.mine { (row![slot(), bubble], row![smiley, gap, arrow]) } else { (row![bubble, slot()], row![gap, arrow, smiley]) };
        bubble = mouse_area(hover(base, top.height(Fill))).on_right_press(open(actions::Page::Main)).into();
        if !m.reactions.is_empty() {
            let mut kinds: Vec<&str> = Vec::new();
            for r in &m.reactions {
                if !kinds.contains(&r.emoji.as_str()) {
                    kinds.push(&r.emoji);
                }
            }
            let mut face = row(kinds.into_iter().take(4).map(|emoji| text(emoji).size(14).into())).spacing(3).align_y(Center);
            if m.reactions.len() > 1 {
                face = face.push(text(m.reactions.len()).size(12));
            }
            let chips = container(button(face).padding([2, 8]).style(row_style(false, c)).on_press(open(actions::Page::Info))).style(fill(c.panel, 10.0));
            bubble = column![bubble, chips].spacing(2).align_x(if m.mine { Right } else { iced::Left }).into();
        }
    }
    let line = container(bubble).width(Fill);
    if m.mine { line.align_right(Fill) } else { line }.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_ignores_case_and_filters_apply() {
        let chat = |name: &str, group, unread| Chat { jid: name.into(), name: name.into(), group, unread, time: 1, ..Default::default() };
        let old = Chat { archived: true, ..chat("Old club", true, 2) };
        let chats = [chat("Family", true, 3), chat("Andi", false, 0), chat("Sari", false, 1), old];
        let names = |search, filter| visible(&chats, &[], search, &filter, false).iter().map(|c| c.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(" ANDI ", Filter::All), ["Andi"]);
        assert_eq!(names("", Filter::Unread), ["Family", "Sari"]);
        assert_eq!(names("", Filter::Groups), ["Family"]);
        let now = jiff::Timestamp::now().as_second();
        let last = |mine, ago: i64| Chat { last: "hi".into(), mine, time: now - ago, ..chat("A", false, 0) };
        assert_eq!((waits(&last(false, 5), now), waits(&last(true, 5), now), waits(&last(true, 7200), now)), (Some(false), None, Some(true)));
        assert_eq!((waits(&last(false, 15 * 86_400), now), waits(&Chat { settled: true, ..last(false, 5) }, now), waits(&Chat { group: true, ..last(false, 5) }, now)), (None, None, None));
        assert_eq!(waits(&Chat { blocked: true, ..last(false, 5) }, now), None);
        assert_eq!(names("club", Filter::All), ["Old club"]);
        assert_eq!(visible(&chats, &[], "", &Filter::All, true).len(), 1);
        assert!(names("nobody", Filter::All).is_empty());
    }

    /// Uses the real window in memory. With WALESS_SHOTS set to a folder it also saves what it saw.
    struct Hand {
        renderer: iced::Renderer,
        cache: Option<iced_runtime::user_interface::Cache>,
        shown: u32,
        name: &'static str,
        dir: PathBuf,
        /// What was copied, and the web address that would have opened.
        copied: Board,
        opened: Option<String>,
        /// Whether the cursor would have gone to the message box.
        wrote: bool,
    }

    #[derive(Default)]
    struct Board(String);

    impl iced::advanced::Clipboard for Board {
        fn read(&self, _: iced::advanced::clipboard::Kind) -> Option<String> {
            None
        }

        fn write(&mut self, _: iced::advanced::clipboard::Kind, words: String) {
            self.0 = words;
        }
    }

    const ROOM: Size = Size::new(1400.0, 900.0);

    fn window(name: &'static str) -> (Hand, App) {
        use iced::advanced::renderer::Headless;
        use_emoji("none".as_ref());
        let dir = std::env::temp_dir().join(format!("waless-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::open(&dir).unwrap();
        store::fill_demo(&store).unwrap();
        let mut app = new(0, store, Settings::default());
        app.linked = true;
        app.link = Link::Online;
        app.reload();
        let renderer = futures::executor::block_on(<iced::Renderer as Headless>::new(Font::with_name("Segoe UI"), 16.0.into(), None)).unwrap();
        (Hand { renderer, cache: Some(Default::default()), shown: 0, name, dir, copied: Board::default(), opened: None, wrote: false }, app)
    }

    impl Hand {
        fn act(&mut self, app: &mut App, at: iced::Point, then: &[iced::Event]) {
            use iced::{Event, mouse};
            use iced_runtime::user_interface::UserInterface;
            let mut events = vec![vec![Event::Mouse(mouse::Event::CursorMoved { position: at })]];
            events.extend(then.iter().map(|event| vec![event.clone()]));
            for events in events {
                let mut messages = Vec::new();
                let mut ui = UserInterface::build(view(app), ROOM, self.cache.take().unwrap(), &mut self.renderer);
                let _ = ui.update(&events, mouse::Cursor::Available(at), &mut self.renderer, &mut self.copied, &mut messages);
                self.cache = Some(ui.into_cache());
                for message in messages.into_iter().filter(|m| !matches!(m, Msg::Need { .. } | Msg::Play(_) | Msg::Rest(_) | Msg::Gone(_))) {
                    match message {
                        // Not in a real browser.
                        Msg::Files(files::Msg::Link(url)) => self.opened = Some(url),
                        Msg::Write => self.wrote = true,
                        message => drop(update(app, message)),
                    }
                }
            }
            if let Some(folder) = std::env::var_os("WALESS_SHOTS") {
                let c = app.colors();
                let mut ui = UserInterface::build(view(app), ROOM, self.cache.take().unwrap(), &mut self.renderer);
                ui.draw(&mut self.renderer, &look(app), &iced::advanced::renderer::Style { text_color: c.text }, mouse::Cursor::Available(at));
                self.cache = Some(ui.into_cache());
                let pixels = iced::advanced::renderer::Headless::screenshot(&mut self.renderer, iced::Size::new(1400, 900), 1.0, c.background);
                image_file(PathBuf::from(folder).join(format!("{}{:02}.png", self.name, self.shown)), pixels);
                self.shown += 1;
            }
        }
    }

    impl Drop for Hand {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn key(name: &str, modifiers: keyboard::Modifiers) -> iced::Event {
        use iced::keyboard::{Location, key::{NativeCode, Physical}};
        let (key, text) = if name == "Esc" { (keyboard::Key::Named(Named::Escape), None) } else { (keyboard::Key::Character(name.into()), Some(name.into())) };
        let physical_key = Physical::Unidentified(NativeCode::Unidentified);
        iced::Event::Keyboard(keyboard::Event::KeyPressed { modified_key: key.clone(), key, physical_key, location: Location::Standard, modifiers, text, repeat: false })
    }

    #[test]
    fn a_theme_chosen_in_settings_always_shows() {
        let (_, mut app) = window("theme");
        let [light, .., forest] = &theme::presets()[..] else { panic!() };
        let _ = update(&mut app, Msg::ShowSettings);
        for choice in [settings::Msg::Use(light.clone()), settings::Msg::Pick(theme::Hex(0x123456)), settings::Msg::Channel(0, 9), settings::Msg::Hex("#654321".into()), settings::Msg::Reset] {
            let _ = update(&mut app, Msg::Settings(settings::Msg::AccountTheme(Some(forest.name.clone()))));
            assert_eq!(app.colors().background, forest.colors().background);
            let _ = update(&mut app, Msg::Settings(settings::Msg::Blur(false)));
            assert!(app.look.is_some(), "other settings leave it alone");
            let _ = update(&mut app, Msg::Settings(choice));
            assert_eq!((app.colors().background, app.colors().accent), (app.settings.theme.colors().background, app.settings.theme.colors().accent));
            assert_eq!(app.store.extras("").1, None);
        }
    }

    #[test]
    fn typing_goes_on_when_bars_appear() {
        use iced::{Event, Point, mouse};
        let (mut hand, mut app) = window("typing");
        app.settings.replies = vec![("ab".into(), "test".into())];
        let _ = update(&mut app, Msg::Goto("101@s.whatsapp.net".into(), None));
        let input = Point::new(900.0, 868.0);
        hand.act(&mut app, input, &[Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)), Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))]);
        for name in ["/", "a", "x"] {
            hand.act(&mut app, input, &[key(name, keyboard::Modifiers::empty())]);
        }
        assert_eq!(app.draft, "/ax", "the list of saved texts came and went");
        app.note = "A note above".into();
        app.replying = app.messages.first().cloned();
        hand.act(&mut app, input, &[]);
        hand.act(&mut app, input, &[key("y", keyboard::Modifiers::empty())]);
        assert_eq!(app.draft, "/axy");
    }

    #[test]
    fn words_can_be_selected_and_links_open() {
        use iced::{Event, Point, mouse};
        let (mut hand, mut app) = window("words");
        let (press, release) = (Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)), Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)));
        let copy = [key("c", keyboard::Modifiers::CTRL)];
        let jid = "101@s.whatsapp.net";
        let words = "Read https://example.com/page now 👍";
        let now = jiff::Timestamp::now().as_second();
        app.store.add(jid, &Message { id: "link".into(), sender: jid.into(), text: words.into(), time: now, ..Default::default() }, false).unwrap();
        let _ = update(&mut app, Msg::Goto(jid.into(), None));
        let at = |x| Point::new(x, 790.0);
        hand.act(&mut app, at(642.0), std::slice::from_ref(&press));
        hand.act(&mut app, at(1100.0), std::slice::from_ref(&release));
        hand.act(&mut app, at(1100.0), &copy);
        assert_eq!((hand.copied.0.as_str(), &hand.opened), (words, &None), "a drag over a link does not open it");
        hand.act(&mut app, at(720.0), &[press.clone(), release.clone()]);
        assert_eq!(hand.opened.take().as_deref(), Some("https://example.com/page"));
        assert!(!hand.wrote);
        hand.act(&mut app, at(642.0), &[press.clone(), release.clone()]);
        assert!(hand.wrote, "a click on words goes on writing");
        hand.act(&mut app, at(642.0), std::slice::from_ref(&press));
        hand.act(&mut app, at(1100.0), std::slice::from_ref(&release));
        // A link to a number opens the chat here, not the browser.
        let link = |number: &str| Msg::Files(files::Msg::Link(format!("wa.me/{number}")));
        let (orders, mut inbox) = futures::channel::mpsc::unbounded();
        app.orders = Some(orders);
        let _ = update(&mut app, link("6281234567890"));
        assert!(std::iter::from_fn(|| inbox.try_recv().ok()).any(|order| matches!(order, Order::Number(number) if number == "6281234567890")));
        let _ = update(&mut app, Msg::Wa(Update::Number("6281234567890@s.whatsapp.net".into())));
        assert_eq!(app.open.as_ref().map(|chat| chat.name.as_str()), Some("+6281234567890"));
        app.draft = "hi".into();
        let _ = update(&mut app, Msg::Send);
        assert!(std::iter::from_fn(|| inbox.try_recv().ok()).any(|order| matches!(order, Order::Send { chat, .. } if chat == "6281234567890@s.whatsapp.net")));
        app.orders = None;
        let _ = update(&mut app, Msg::Goto(jid.into(), None));
        hand.act(&mut app, Point::new(1200.0, 300.0), &[press.clone(), release.clone()]);
        hand.copied.0.clear();
        hand.act(&mut app, at(720.0), &copy);
        assert_eq!(hand.copied.0, "", "a click elsewhere ends the selection");

        // In a chat with more messages than are loaded, a new one does not end the selection.
        for i in 0..60 {
            app.store.add("55@s.whatsapp.net", &Message { id: format!("{i:02}"), sender: "55@s.whatsapp.net".into(), text: "some words".into(), time: now - 100 + i, ..Default::default() }, false).unwrap();
        }
        app.reload();
        let _ = update(&mut app, Msg::Goto("55@s.whatsapp.net".into(), None));
        hand.act(&mut app, at(642.0), std::slice::from_ref(&press));
        hand.act(&mut app, at(1100.0), std::slice::from_ref(&release));
        hand.act(&mut app, at(1100.0), &copy);
        assert_eq!(std::mem::take(&mut hand.copied.0), "some words");
        app.store.add("55@s.whatsapp.net", &Message { id: "new".into(), sender: "55@s.whatsapp.net".into(), text: "another".into(), time: now, ..Default::default() }, false).unwrap();
        app.reload();
        hand.act(&mut app, at(1100.0), &copy);
        assert_eq!((std::mem::take(&mut hand.copied.0).as_str(), app.messages.len()), ("some words", 51));

        let long = "https://github.com/kayetsx/Waless-Desktop/releases/download/v0.1.1/Waless-setup-0.1.1.exe";
        app.store.add("1@g.us", &Message { id: "mine".into(), mine: true, text: format!("{long}\nPlease try it"), time: now, status: store::SENT, ..Default::default() }, false).unwrap();
        for (i, who) in ["100", "101", "102", "5001", "5002", "5003"].into_iter().enumerate() {
            app.store.receipt("1@g.us", "mine", &format!("{who}@s.whatsapp.net"), i < 2, now - 60 * i as i64).unwrap();
        }
        app.store.react("1@g.us", "mine", &store::Reaction { sender: "101@s.whatsapp.net".into(), emoji: "🔥".into(), time: now }).unwrap();
        let _ = update(&mut app, Msg::Goto("1@g.us".into(), None));
        let _ = update(&mut app, Msg::Actions(actions::Msg::Open("mine".into(), actions::Page::Info)));
        hand.act(&mut app, Point::new(1390.0, 5.0), &[]);
        app.store.receipt(jid, "10", jid, false, now - 700).unwrap();
        let _ = update(&mut app, Msg::Goto(jid.into(), None));
        let _ = update(&mut app, Msg::Actions(actions::Msg::Open("10".into(), actions::Page::Info)));
        app.settings.theme = theme::presets()[0].clone();
        hand.act(&mut app, Point::new(1390.0, 5.0), &[]);
    }

    #[test]
    fn message_menu_and_panel_open_by_mouse() {
        use iced::{Event, Point, mouse};
        let (mut hand, mut app) = window("mouse");
        let chat = app.chats.iter().find(|c| c.name == "Andi").unwrap().clone();
        let _ = update(&mut app, Msg::Open(chat));
        let click = |button| [Event::Mouse(mouse::Event::ButtonPressed(button)), Event::Mouse(mouse::Event::ButtonReleased(button))];
        let (left, right) = (click(mouse::Button::Left), click(mouse::Button::Right));

        // The last message is at the bottom left of the conversation.
        let last = Point::new(660.0, 815.0);
        hand.act(&mut app, last, &[]);
        hand.act(&mut app, last, &right);
        assert!(app.actions.is_some(), "right-click opens the menu");
        let _ = update(&mut app, Msg::Actions(actions::Msg::Page(actions::Page::Info)));
        hand.act(&mut app, last, &[]);
        let _ = update(&mut app, Msg::Actions(actions::Msg::Page(actions::Page::Forward)));
        hand.act(&mut app, last, &[]);
        let _ = update(&mut app, Msg::Actions(actions::Msg::Page(actions::Page::Emoji)));
        hand.act(&mut app, last, &[]);
        hand.act(&mut app, Point::new(1390.0, 20.0), &left);
        assert!(app.actions.is_none(), "a click beside it closes it");
        let id = app.messages.last().unwrap().id.clone();
        let _ = update(&mut app, Msg::Actions(actions::Msg::Open(id, actions::Page::React)));
        hand.act(&mut app, last, &[]);
        let _ = update(&mut app, Msg::Actions(actions::Msg::Reply));
        assert!(app.replying.is_some() && app.actions.is_none());
        hand.act(&mut app, last, &[]);
        hand.act(&mut app, Point::new(SMILEY.0, SMILEY.1), &left);
        assert!(app.panel.is_some(), "the smiley opens the panel");
        let _ = update(&mut app, Msg::Panel(stickers::Msg::Face(stickers::Face::Gif)));
        hand.act(&mut app, last, &[]);
        let group = app.chats.iter().find(|c| c.name == "Family group").unwrap().clone();
        let _ = update(&mut app, Msg::Open(group));
        let mut png = Vec::new();
        let blend = ::image::RgbImage::from_fn(600, 1300, |x, y| ::image::Rgb([(x / 3) as u8, 120, (y / 6) as u8]));
        blend.write_to(&mut std::io::Cursor::new(&mut png), ::image::ImageFormat::Png).unwrap();
        app.pictures.insert(Pic::Media { chat: "1@g.us".into(), id: "996".into() }, handle(media::decode_photo(&png).unwrap()));
        hand.act(&mut app, last, &[]);
        app.viewer = Some(handle(media::decode(&png, LARGE).unwrap()));
        app.viewing = Some("x".into());
        hand.act(&mut app, last, &[]);
        hand.act(&mut app, last, &left);
        assert!(app.viewer.is_none(), "a click closes the photo");

        // Keys go through the same window, with the message box focused, which would swallow them.
        use iced::keyboard::Modifiers;
        let input = Point::new(900.0, 865.0);
        let [press, release] = left.clone();
        let none = Modifiers::empty();
        hand.act(&mut app, input, &[press, release, key("h", none), key("r", Modifiers::ALT)]);
        assert_eq!((app.draft.as_str(), app.replying.is_some()), ("h", true), "Alt+R replies and types nothing");
        hand.act(&mut app, input, &[key("e", Modifiers::CTRL | Modifiers::ALT)]);
        assert!(app.panel.is_some());
        let picture = media::decode(&png, SMALL);
        let file = |name: &str| File { path: name.into(), plain: false };
        let _ = update(&mut app, Msg::Attached(Attached { chat: "1@g.us".into(), files: vec![(file("a.png"), picture.clone()), (file("b.mp4"), picture.clone()), (File { path: "c.pdf".into(), plain: true }, None)], more: true }));
        assert_eq!((app.attached.len(), app.notice.is_empty()), (3, false));
        hand.act(&mut app, input, &[key("Esc", none)]);
        assert!(app.panel.is_none() && app.attached.len() == 3, "Escape closes one thing at a time");
        hand.act(&mut app, input, &[]);
        hand.act(&mut app, input, &[key("Esc", none), key("Esc", none)]);
        assert!(app.attached.is_empty() && app.replying.is_none() && app.open.is_some());
        hand.act(&mut app, input, &[key("Esc", none)]);
        assert!(app.open.is_none(), "the last one closes the chat");
        let _ = update(&mut app, Msg::Archive(true));
        hand.act(&mut app, input, &[key("Esc", none)]);
        assert!(!app.archive, "Escape leaves the archive");
        hand.act(&mut app, input, &[key("]", Modifiers::CTRL | Modifiers::ALT | Modifiers::SHIFT)]);
        assert_eq!(app.open.as_ref().map(|c| c.name.as_str()), Some("Andi"));
        hand.act(&mut app, input, &[key("]", Modifiers::CTRL | Modifiers::ALT | Modifiers::SHIFT)]);
        assert_eq!((app.open.as_ref().unwrap().name.as_str(), app.draft.as_str()), ("Family group", "h"), "unsent words are kept");
        // Files that were chosen for another chat, and what could not be sent, wait in their own chat.
        let _ = update(&mut app, Msg::Attached(Attached { chat: "101@s.whatsapp.net".into(), files: vec![(file("a.png"), picture)], more: false }));
        let _ = update(&mut app, Msg::Wa(Update::Unsent { chat: "101@s.whatsapp.net".into(), text: "words".into(), files: Vec::new(), about: None }));
        let _ = update(&mut app, Msg::Wa(Update::Unsent { chat: "1@g.us".into(), text: "again".into(), files: Vec::new(), about: Some("999".into()) }));
        assert_eq!((app.attached.len(), app.draft.as_str(), app.replying.is_some()), (0, "again h", true));
        let andi = app.chats.iter().find(|c| c.name == "Andi").unwrap().clone();
        let _ = update(&mut app, Msg::Open(andi));
        assert_eq!((app.attached.len(), app.draft.as_str()), (1, "words"));
        hand.act(&mut app, input, &[]);
        // The menu behind the +, and its pages.
        hand.act(&mut app, Point::new(PLUS.0, PLUS.1), &left);
        assert!(app.adding.is_some(), "the + opens its menu");
        hand.act(&mut app, input, &[]);
        for page in [attach::Msg::Contact, attach::Msg::Poll] {
            let _ = update(&mut app, Msg::Adding(page));
            hand.act(&mut app, input, &[]);
        }
        hand.act(&mut app, Point::new(1300.0, 300.0), &left);
        assert!(app.adding.is_none(), "a click beside it closes it");
        // The two lists of who waits, catching up with a busy group, and the news.
        let _ = update(&mut app, Msg::Filter(Filter::Waiting));
        hand.act(&mut app, Point::new(300.0, 300.0), &[]);
        let _ = update(&mut app, Msg::Filter(Filter::All));
        let busy = app.chats.iter().find(|c| c.name == "Family group").unwrap().clone();
        let _ = update(&mut app, Msg::Open(busy));
        // It fills up while the window is hidden.
        let (orders, _inbox) = futures::channel::mpsc::unbounded();
        app.orders = Some(orders);
        app.focused = false;
        app.open.as_mut().unwrap().unread = 900;
        let _ = update(&mut app, Msg::Focus(true));
        app.orders = None;
        hand.act(&mut app, input, &[]);
        let all = app.messages.len();
        let _ = update(&mut app, Msg::Catching(true));
        hand.act(&mut app, input, &[]);
        assert!(app.messages.len() < all);
        let _ = update(&mut app, Msg::Caught);
        assert!(app.messages.len() == all && app.missed.is_empty());
        app.news = true;
        app.settings.seen = news::VERSION.into(); // so the test does not write my real settings
        hand.act(&mut app, input, &[]);
        hand.act(&mut app, input, &[key("Esc", none)]);
        assert!(!app.news && app.open.is_some(), "Escape closes the news first");
        // A photo that left the view gives its memory back but keeps its place.
        let pic = Pic::Media { chat: "1@g.us".into(), id: "996".into() };
        app.asked.insert(pic.clone());
        let _ = update(&mut app, Msg::Decoded(pic.clone(), media::decode_photo(&png)));
        assert!(app.pictures.contains_key(&pic));
        let _ = update(&mut app, Msg::Gone(pic.clone()));
        assert!(!app.pictures.contains_key(&pic) && app.shapes.contains_key(&pic));
        hand.act(&mut app, input, &[key(",", Modifiers::CTRL | Modifiers::ALT)]);
        assert!(app.page.is_some());
        let wheel = Event::Mouse(mouse::Event::WheelScrolled { delta: mouse::ScrollDelta::Pixels { x: 0.0, y: -9999.0 } });
        hand.act(&mut app, input, &[wheel]);
    }

    #[test]
    fn my_own_tools_and_linking_work() {
        use iced::{Event, Point, mouse};
        let (mut hand, mut app) = window("tools");
        let input = Point::new(900.0, 865.0);
        let none = keyboard::Modifiers::empty();
        let _ = update(&mut app, Msg::Goto("102@s.whatsapp.net".into(), None));
        hand.act(&mut app, input, &[]);
        // Everything of my own: reminders, notes, colors, saved texts, statistics and the rest.
        let _ = update(&mut app, Msg::Tab(Tab::Chats));
        let _ = update(&mut app, Msg::Goto("1@g.us".into(), Some("300".into())));
        assert_eq!((app.messages.len(), app.messages[5].id.as_str()), (50, "300"));
        let _ = update(&mut app, Msg::Remind("1@g.us".into(), "300".into(), Some(5)));
        let _ = update(&mut app, Msg::Remind("101@s.whatsapp.net".into(), "9".into(), Some(i64::MAX / 2_000_000_000)));
        app.remind(6);
        assert_eq!(app.reminders.iter().filter(|r| r.told).count(), 1);
        let _ = update(&mut app, Msg::Noting(None));
        let _ = update(&mut app, Msg::Noting(Some("Birthday 3 May".into())));
        let _ = update(&mut app, Msg::SaveNote);
        let _ = update(&mut app, Msg::ThemeFor("1@g.us".into(), Some("Forest".into())));
        app.settings.replies = vec![("address".into(), "Jalan Mawar 1".into()), ("bank".into(), "Account 123".into())];
        app.draft = "/a".into();
        hand.act(&mut app, input, &[]);
        assert!(app.note == "Birthday 3 May" && app.chat_look.is_some());
        app.draft = "/Address".into();
        let _ = update(&mut app, Msg::Send);
        assert_eq!(app.draft, "Jalan Mawar 1", "Enter shows the text before anything is sent");
        let _ = update(&mut app, Msg::Newest);
        assert_eq!(app.messages.last().unwrap().id, "999");
        app.settings.blur = true;
        hand.act(&mut app, Point::new(300.0, 300.0), &[]);
        app.settings.blur = false;
        app.settings.focus = i64::MAX;
        app.announce("2@g.us".into(), "Work".into(), "hi".into());
        app.announce("2@g.us".into(), "Work".into(), "hi".into());
        app.announce("101@s.whatsapp.net".into(), "Andi".into(), "a favorite gets through".into());
        assert_eq!((app.held.len(), app.held[0].count), (1, 2));
        app.settings.focus = 0;
        let _ = update(&mut app, Msg::Filter(Filter::Waiting));
        hand.act(&mut app, input, &[]);
        let _ = update(&mut app, Msg::Seen);
        let _ = update(&mut app, Msg::Filter(Filter::All));
        let _ = update(&mut app, Msg::Tab(Tab::Files));
        let _ = update(&mut app, Msg::Files(files::Msg::Find(store::Find::Photos)));
        assert!(!app.files.found.is_empty());
        hand.act(&mut app, input, &[]);
        let _ = update(&mut app, Msg::Stats(true));
        hand.act(&mut app, input, &[]);
        hand.act(&mut app, input, &[key("Esc", none)]);
        assert!(app.stats.is_none());
        let _ = update(&mut app, Msg::FocusPage(true));
        hand.act(&mut app, input, &[]);
        app.focus_page = false;
        app.mini = Some(Size::new(1100.0, 720.0));
        hand.act(&mut app, input, &[]);
        app.mini = None;
        let _ = update(&mut app, Msg::Tab(Tab::Inbox));
        app.faces = (0..2).map(|id| Face { id, name: ["Rina", "Shop"][id as usize].into(), unread: app.fresh.clone(), waits: false }).collect();
        hand.act(&mut app, input, &[]);
        let _ = update(&mut app, Msg::Tab(Tab::Chats));
        let _ = update(&mut app, Msg::Actions(actions::Msg::Open("999".into(), actions::Page::Remind)));
        hand.act(&mut app, input, &[]);
        let chat = app.open.clone().unwrap();
        app.actions = None;
        let _ = update(&mut app, Msg::Menu(menu::Msg::Open(chat)));
        hand.act(&mut app, input, &[]);
        let _ = update(&mut app, Msg::Menu(menu::Msg::Page(menu::Page::Theme)));
        hand.act(&mut app, input, &[]);
        app.menu = None;
        let _ = update(&mut app, Msg::ShowSettings);
        let wheel = Event::Mouse(mouse::Event::WheelScrolled { delta: mouse::ScrollDelta::Pixels { x: 0.0, y: -760.0 } });
        hand.act(&mut app, input, &[wheel]);
        app.settings.sound = "A long name of a ding that I chose myself.mp3".into();
        hand.act(&mut app, input, &[]);
        // Linking another account with a phone number.
        app.page = None;
        app.linked = false;
        app.link = Link::Off(String::new());
        app.faces = vec![Face { id: 0, name: "Rina".into(), unread: Arc::default(), waits: false }, Face { id: 1, name: "Work".into(), unread: Arc::new(app.chats[..12].to_vec()), waits: false }];
        hand.act(&mut app, input, &[]);
        let _ = update(&mut app, Msg::Phone(Some("0812 3456".into())));
        let _ = update(&mut app, Msg::GetCode);
        assert!(matches!(app.link, Link::Off(_)), "a number without its country code goes nowhere");
        hand.act(&mut app, input, &[]);
        let _ = update(&mut app, Msg::Phone(Some("+62 812-3456-7890".into())));
        let _ = update(&mut app, Msg::GetCode);
        let (orders, mut inbox) = futures::channel::mpsc::unbounded();
        let _ = on_wa(&mut app, Update::Ready(orders));
        let _ = on_wa(&mut app, Update::Qr("1".into()));
        let _ = on_wa(&mut app, Update::Qr("2".into()));
        assert!(matches!(inbox.try_recv(), Ok(Order::Code(number)) if number == "6281234567890"));
        assert!(inbox.try_recv().is_err(), "the next QR code does not ask for a second one");
        let _ = on_wa(&mut app, Update::Code(Ok("ABCD1234".into())));
        hand.act(&mut app, input, &[]);
        let _ = on_wa(&mut app, Update::Code(Err("Too late.".into())));
        let _ = update(&mut app, Msg::Phone(None));
        assert!(matches!(inbox.try_recv(), Ok(Order::Stop)), "no old QR code is shown again");
        app.phone = Some(Phone::default());
        let _ = on_wa(&mut app, Update::Online);
        assert!(app.linked && app.phone.is_none());
    }

    const PLUS: (f32, f32) = (643.0, 867.0);
    const SMILEY: (f32, f32) = (685.0, 867.0);

    fn image_file(path: PathBuf, pixels: Vec<u8>) {
        ::image::RgbaImage::from_raw(1400, 900, pixels).unwrap().save(path).unwrap();
    }
}
