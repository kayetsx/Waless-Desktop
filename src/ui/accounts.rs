//! Several accounts in one window. Each is an `App` of its own, with its own folder, chats,
//! drafts and connection, so nothing of one account can end up in another.

use futures::StreamExt;
use iced::{Element, Subscription, Task, Theme, window};

use super::{App, Face, Filter, Link, Msg as Inner, Tab, menu, news, quit, to_end};
use crate::settings::{self, Settings, demo, enter, folder, root};
use crate::store::Store;
use crate::{media, tray, wa};

/// Whose message it is, and the message.
pub type Msg = (u32, Inner);

/// Stands for the account on screen: keys, clicks on the window and the icon beside the clock.
const SHOWN: u32 = u32::MAX;

pub struct Shell {
    apps: Vec<App>,
    shown: usize,
}

pub fn boot() -> (Shell, Task<Msg>) {
    let _ = std::fs::remove_dir_all(media::gifs_dir());
    let settings = Settings::load(&root());
    let apps = settings::accounts(&root()).into_iter().map(|id| {
        super::new(id, Store::open(&folder(id)).expect("main opened this database a moment ago"), settings.clone())
    });
    let mut shell = Shell::new(apps.collect());
    let app = &mut shell.apps[0];
    app.news = app.settings.seen != news::VERSION;
    let first = app.chats.first().filter(|_| demo()).cloned();
    (shell, first.map_or_else(Task::none, |chat| Task::done((SHOWN, Inner::Open(chat)))))
}

pub fn view(shell: &Shell) -> Element<'_, Msg> {
    enter(shell.app().id);
    super::view(shell.app()).map(|msg| (SHOWN, msg))
}

pub fn look(shell: &Shell) -> Theme {
    super::look(shell.app())
}

pub fn scale(shell: &Shell) -> f32 {
    f32::from(shell.app().settings.size) / 100.0
}

pub fn subscription(shell: &Shell) -> Subscription<Msg> {
    let connected = shell.apps.iter().filter(|app| !matches!(app.link, Link::Off(_)));
    let connections = connected.map(|app| Subscription::run_with(app.id, |id| {
        let id = *id;
        wa::connect(id).map(move |update| (id, Inner::Wa(update)))
    }));
    Subscription::batch(connections.chain([super::subscription(shell.app()).map(|msg| (SHOWN, msg))]))
}

pub fn update(shell: &mut Shell, (id, msg): Msg) -> Task<Msg> {
    let id = if id == SHOWN { shell.app().id } else { id };
    // It may have been removed meanwhile.
    let Some(i) = shell.find(id) else { return Task::none() };
    let task = match msg {
        Inner::Account(to) => shell.show(to),
        Inner::NewAccount => shell.add(),
        Inner::RemoveAccount => shell.remove(i),
        Inner::Quit => shell.close(),
        Inner::Tray(tray::Event::Open(Some(subject))) => {
            let switch = shell.show(subject.0);
            Task::batch([switch, shell.pass(shell.shown, Inner::Tray(tray::Event::Open(Some(subject))))])
        }
        Inner::Visit(to, chat) => {
            let switch = shell.show(to);
            Task::batch([switch, shell.pass(shell.shown, Inner::Goto(chat, None))])
        }
        Inner::Clock => {
            shell.beat(jiff::Timestamp::now().as_second());
            Task::none()
        }
        msg => shell.pass(i, msg),
    };
    shell.sync();
    // The small window is for one chat, and closing that chat closes it.
    let app = shell.app();
    if app.mini.is_some() && app.open.is_none() {
        return Task::batch([task, shell.pass(shell.shown, Inner::Mini(false))]);
    }
    task
}

impl Shell {
    fn new(mut apps: Vec<App>) -> Self {
        for app in &mut apps {
            enter(app.id);
            app.reload();
            app.focused = false;
        }
        apps[0].focused = true;
        let mut shell = Self { apps, shown: 0 };
        shell.sync();
        shell
    }

    fn app(&self) -> &App {
        &self.apps[self.shown]
    }

    fn find(&self, id: u32) -> Option<usize> {
        self.apps.iter().position(|app| app.id == id)
    }

    fn pass(&mut self, i: usize, msg: Inner) -> Task<Msg> {
        let id = self.apps[i].id;
        enter(id);
        super::update(&mut self.apps[i], msg).map(move |msg| (id, msg))
    }

    /// Every account knows the others' names and unread counts, and has the same settings.
    fn sync(&mut self) {
        let faces: Vec<_> = self.apps.iter().map(|app| Face {
            id: app.id,
            name: app.me.clone().unwrap_or_else(|| "New account".into()),
            unread: app.fresh.clone(),
            waits: app.reminders.iter().any(|r| !r.told),
        }).collect();
        let settings = self.app().settings.clone();
        for app in &mut self.apps {
            app.faces.clone_from(&faces);
            if faces.len() < 2 && app.tab == Tab::Inbox {
                app.tab = Tab::Chats;
            }
            if app.settings != settings {
                app.settings.clone_from(&settings);
            }
        }
        enter(self.app().id);
    }

    /// Announces reminders that are due, and ends focus mode in time.
    fn beat(&mut self, now: i64) {
        for app in &mut self.apps {
            app.remind(now);
        }
        let shown = &mut self.apps[self.shown];
        if shown.settings.focus > 0 && shown.settings.focus <= now {
            shown.settings.focus = 0;
            shown.save_settings();
            let missed: u32 = self.apps.iter().flat_map(|app| &app.held).map(|held| held.count).sum();
            if missed > 0 {
                tray::notify("Focus mode is over", &format!("You missed {missed} messages. Open Waless to see from whom."), None);
            }
        }
    }

    fn show(&mut self, to: u32) -> Task<Msg> {
        let Some(next) = self.find(to).filter(|next| *next != self.shown) else { return Task::none() };
        let old = &mut self.apps[self.shown];
        let (focused, told, mini) = (std::mem::take(&mut old.focused), old.told, old.mini.take());
        old.hide();
        self.shown = next;
        let app = &mut self.apps[next];
        (app.focused, app.told, app.mini) = (focused, told, mini);
        enter(app.id);
        app.reload();
        to_end().map(|msg| (SHOWN, msg))
    }

    fn add(&mut self) -> Task<Msg> {
        // One that waits to be linked is enough.
        if let Some(id) = self.apps.iter().find(|app| !app.linked).map(|app| app.id) {
            let app = &mut self.apps[self.shown];
            app.page = None;
            return self.show(id);
        }
        let id = settings::free(&root());
        match Store::open(&folder(id)) {
            Ok(store) => {
                self.apps.push(super::new(id, store, self.app().settings.clone()));
                self.show(id)
            }
            Err(problem) => {
                let app = &mut self.apps[self.shown];
                (app.page, app.notice) = (None, format!("Could not add an account: {problem}"));
                Task::none()
            }
        }
    }

    /// Takes an account that is not linked off the list. Chats it has stay on the disk.
    fn remove(&mut self, i: usize) -> Task<Msg> {
        let app = &self.apps[i];
        if app.linked || self.apps.len() < 2 {
            return Task::none();
        }
        if let Err(problem) = settings::retire(&folder(app.id), app.me.is_some() || !app.chats.is_empty()) {
            self.apps[i].notice = format!("Could not remove it: {problem}");
            return Task::none();
        }
        let next = self.apps[if i == 0 { 1 } else { 0 }].id;
        let task = if i == self.shown { self.show(next) } else { Task::none() };
        let shown = self.app().id;
        self.apps.remove(i); // its connection ends with it
        self.shown = self.find(shown).unwrap_or(0);
        task
    }

    /// Quits once every connection has saved its keys.
    fn close(&mut self) -> Task<Msg> {
        if self.apps.iter().all(|app| matches!(app.link, Link::Off(_))) {
            return quit();
        }
        for app in &mut self.apps {
            app.closing = true;
            app.orders = None; // ends the connection, which answers with Closed
        }
        // Saving takes a few seconds, and nobody needs to watch.
        window::latest().and_then(|id| window::set_mode(id, window::Mode::Hidden))
    }
}

impl App {
    /// Another account takes the window: closes what lies over it and gives back memory.
    fn hide(&mut self) {
        (self.page, self.viewer, self.viewing, self.story) = (None, None, None, None);
        (self.menu, self.actions, self.panel, self.adding) = (None::<menu::Menu>, None, None, None);
        (self.news, self.focus_page, self.stats) = (false, false, None);
        self.files = Default::default();
        self.search.clear();
        self.contacts.clear();
        self.filter = Filter::All;
        self.forget_pictures();
        self.pictures.clear();
        self.asked.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{Kind, Message, SENT};
    use crate::wa::{Order, Update};

    #[test]
    fn accounts_stay_apart() {
        let dir = std::env::temp_dir().join(format!("waless-accounts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let open = |id: u32| {
            let store = Store::open(&dir.join(id.to_string())).unwrap();
            let m = Message { id: format!("m{id}"), text: format!("for {id}"), time: 5, status: SENT, kind: Kind::Text, ..Default::default() };
            store.add("1@s.whatsapp.net", &m, true).unwrap();
            store.set_linked(true).unwrap();
            super::super::new(id, store, Settings::default())
        };
        let mut shell = Shell::new(vec![open(0), open(1)]);
        let mut inbox: Vec<_> = (0..2).map(|id| {
            let (orders, inbox) = futures::channel::mpsc::unbounded();
            let _ = update(&mut shell, (id, Inner::Wa(Update::Ready(orders))));
            let _ = update(&mut shell, (id, Inner::Wa(Update::Online)));
            inbox
        }).collect();
        let mut orders = |id: usize| std::iter::from_fn(|| inbox[id].try_recv().ok()).filter(|order| matches!(order, Order::Send { .. })).count();
        let chat = shell.app().chats[0].clone();
        let _ = update(&mut shell, (SHOWN, Inner::Open(chat.clone())));
        let _ = update(&mut shell, (SHOWN, Inner::Draft("secret".into())));
        // The other account has the same chat, but not my words.
        let _ = update(&mut shell, (SHOWN, Inner::Account(1)));
        assert_eq!((shell.app().id, settings::account(), shell.app().draft.as_str()), (1, 1, ""));
        let _ = update(&mut shell, (SHOWN, Inner::Open(chat)));
        assert_eq!(shell.app().messages[0].text, "for 1");
        let _ = update(&mut shell, (SHOWN, Inner::Draft("hello".into())));
        let _ = update(&mut shell, (SHOWN, Inner::Send));
        assert_eq!((orders(0), orders(1)), (0, 1));
        // What comes back for the hidden one does not touch the one on screen.
        let _ = update(&mut shell, (0, Inner::Wa(Update::Unsent { chat: "1@s.whatsapp.net".into(), text: "old".into(), files: Vec::new(), about: None })));
        assert_eq!((shell.app().draft.as_str(), settings::account()), ("", 1));
        // A notification opens its own account.
        let _ = update(&mut shell, (SHOWN, Inner::Tray(tray::Event::Open(Some((0, "1@s.whatsapp.net".into(), None))))));
        assert_eq!((shell.app().id, shell.app().draft.as_str()), (0, "old secret"));
        // A linked account cannot be removed, and logging one out leaves the other alone.
        let _ = update(&mut shell, (SHOWN, Inner::RemoveAccount));
        assert_eq!(shell.apps.len(), 2);
        let _ = update(&mut shell, (0, Inner::Wa(Update::LoggedOut { confirmed: true })));
        assert!(!shell.apps[0].linked && shell.apps[1].linked);
        // Quitting waits for every connection.
        let _ = update(&mut shell, (SHOWN, Inner::Quit));
        assert!(shell.apps.iter().all(|app| app.closing && app.orders.is_none()));
        let _ = update(&mut shell, (1, Inner::Wa(Update::Closed)));
        assert!(matches!(shell.apps[1].link, Link::Off(_)));
        enter(0);
        drop(shell);
        let _ = std::fs::remove_dir_all(dir);
    }
}
