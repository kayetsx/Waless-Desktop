//! Focus mode, reminders and what else asks for attention later.

use iced::widget::{button, column, container, row, text};
use iced::widget::tooltip::Position;
use iced::{Center, Element, Fill, Task};
use jiff::ZonedDateTime;

use super::icon::{self, icon_button, labeled};
use super::stats::over;
use super::veil::veil;
use super::{App, Msg, fill, local, one_line, row_style, when};
use crate::store::Reminder;
use crate::theme::Colors;
use crate::{sound, tray};

/// Messages that came in while nothing but favorites could notify me.
#[derive(Debug, Clone, PartialEq)]
pub struct Held {
    pub chat: String,
    pub title: String,
    pub count: u32,
}

/// When a reminder can come. "Tonight" is left out once it is evening.
pub fn times(now: &ZonedDateTime) -> Vec<(&'static str, i64)> {
    let at = |day: ZonedDateTime, hour| day.with().hour(hour).minute(0).second(0).subsec_nanosecond(0).build().ok();
    let mut times = vec![("In 1 hour", now.timestamp().as_second() + 3600)];
    if now.hour() < 18 {
        times.extend(at(now.clone(), 19).map(|t| ("Tonight at 19:00", t.timestamp().as_second())));
    }
    times.extend(now.tomorrow().ok().and_then(|day| at(day, 9)).map(|t| ("Tomorrow at 9:00", t.timestamp().as_second())));
    times
}

impl App {
    pub fn focusing(&self) -> bool {
        self.settings.focus > jiff::Timestamp::now().as_second()
    }

    pub fn title_of(&self, chat: &str) -> String {
        self.chats.iter().find(|c| c.jid == chat).map_or_else(|| crate::store::number(chat), |c| c.name.clone())
    }

    /// A new message came while the window is away.
    pub fn announce(&mut self, chat: String, title: String, body: String) {
        if !self.settings.notify {
            return;
        }
        if self.focusing() && !self.chats.iter().any(|c| c.jid == chat && c.favorite) {
            match self.held.iter_mut().find(|held| held.chat == chat) {
                Some(held) => held.count += 1,
                None => self.held.push(Held { title: self.title_of(&chat), chat, count: 1 }),
            }
            return;
        }
        self.notify(title, &body, chat, None);
    }

    fn notify(&self, title: String, body: &str, chat: String, message: Option<String>) {
        let (title, body) = if self.settings.blur { ("Waless".into(), "Something new. Open Waless to see it.") } else { (title, body) };
        let title = match &self.me {
            Some(me) if self.faces.len() > 1 => format!("{title} ({me})"),
            _ => title,
        };
        if tray::ready() {
            sound::play(&self.settings.sound);
        }
        tray::notify(&title, body, Some((self.id, chat, message)));
    }

    /// Reminds me of what is due. Each one is announced once and stays listed until it is done.
    pub fn remind(&mut self, now: i64) {
        let due: Vec<_> = self.reminders.iter().filter(|r| r.due <= now && !r.told).cloned().collect();
        for r in &due {
            self.notify(format!("Reminder: {}", self.title_of(&r.chat)), &r.text, r.chat.clone(), Some(r.id.clone()));
            if self.store.reminded(&r.chat, &r.id).is_err() {
                return; // the next beat tries again
            }
        }
        if !due.is_empty() {
            self.reminders = self.store.reminders().unwrap_or_default();
        }
    }
}

/// A row for one reminder.
fn reminder<'a>(app: &App, r: &'a Reminder, c: Colors) -> Element<'a, Msg> {
    let late = r.due <= jiff::Timestamp::now().as_second();
    let time = if late { "Now".into() } else { format!("{} {}", super::day(r.due), local(r.due, "%H:%M")) };
    let words = column![one_line(app.title_of(&r.chat), 15.0), one_line(r.text.replace('\n', " "), 13.0).color(c.text.scale_alpha(0.75)), text(time).size(12).color(c.accent)].spacing(4).width(Fill);
    let go = button(row![icon::icon(icon::BELL, 17.0).color(c.accent), words].spacing(12).align_y(Center)).padding(10).width(Fill).style(row_style(false, c)).on_press(Msg::Goto(r.chat.clone(), Some(r.id.clone())));
    let done = icon_button(icon::TICK, "Done", false, c, Position::Left, Msg::Remind(r.chat.clone(), r.id.clone(), None));
    row![veil(app.settings.blur, c.text, go), done].spacing(4).align_y(Center).into()
}

pub fn reminders<'a>(app: &'a App, c: Colors) -> Option<Element<'a, Msg>> {
    (!app.reminders.is_empty()).then(|| {
        let title = container(text("Reminders").size(13).color(c.accent)).padding([10, 12]);
        column![title].extend(app.reminders.iter().map(|r| reminder(app, r, c))).into()
    })
}

/// What needs a look now: reminders that are due, and what focus mode held back.
pub fn alerts<'a>(app: &'a App, c: Colors) -> Option<Element<'a, Msg>> {
    let now = jiff::Timestamp::now().as_second();
    let mut rows: Vec<Element<_>> = app.reminders.iter().filter(|r| r.due <= now).take(3).map(|r| reminder(app, r, c)).collect();
    if !app.held.is_empty() && !app.focusing() {
        rows.push(row![text("While you were focused").size(13).color(c.accent).width(Fill), labeled(icon::TICK, "Done", false, c, Msg::Seen)].align_y(Center).padding([4, 10]).into());
        rows.extend(app.held.iter().take(5).map(|held| {
            let line = row![one_line(&held.title, 14.0), text(held.count).size(13)].spacing(10);
            veil(app.settings.blur, c.text, button(line).padding([6, 10]).width(Fill).style(row_style(false, c)).on_press(Msg::Goto(held.chat.clone(), None)))
        }));
        if app.held.len() > 5 {
            rows.push(container(text(format!("and {} more chats", app.held.len() - 5)).size(13)).padding([4, 10]).into());
        }
    }
    (!rows.is_empty()).then(|| container(column(rows).spacing(2)).padding(4).style(fill(c.background, 12.0)).into())
}

pub fn view<'a>(app: &App, c: Colors) -> Element<'a, Msg> {
    let start = |name, hours: i64| labeled(icon::MOON, name, true, c, Msg::Focusing(hours));
    let page = if app.focusing() {
        column![
            text("Focus mode is on").size(22),
            text(format!("Only Favorites can notify you until {}, {}.", when(app.settings.focus), local(app.settings.focus, "%H:%M"))),
            row![labeled(icon::CLOSE, "Turn it off", true, c, Msg::Focusing(0)), labeled(icon::BACK, "Keep it on", false, c, Msg::FocusPage(false))].spacing(8),
        ]
    } else {
        column![
            text("Focus mode").size(22),
            text("Only Favorites can notify you. Everyone else waits, and afterwards you see what you missed. It applies to all your accounts."),
            text("To choose who may notify you, right-click a chat and pick Add to Favorites.").size(13),
            row![start("1 hour", 1), start("2 hours", 2), labeled(icon::CLOSE, "Cancel", false, c, Msg::FocusPage(false))].spacing(8),
        ]
    };
    over(page.spacing(14).padding(16).into(), 440.0, Msg::FocusPage(false), c)
}

/// All accounts at once: chats with new messages, whoever they belong to.
pub fn inbox<'a>(app: &'a App, c: Colors) -> Element<'a, Msg> {
    let mut all: Vec<_> = app.faces.iter().flat_map(|face| face.unread.iter().map(move |chat| (face, chat))).collect();
    if all.is_empty() {
        return super::note("No new messages in any account.");
    }
    all.sort_by_key(|(_, chat)| std::cmp::Reverse(chat.time));
    column(all.into_iter().map(|(face, chat)| {
        let first = chat.name.chars().find(|ch| ch.is_alphanumeric()).unwrap_or('?').to_uppercase().to_string();
        let letter = container(text(first).size(20)).center(48).style(fill(c.accent.scale_alpha(0.2), 14.0));
        let count = container(text(chat.unread).size(12).color(crate::theme::ink(c.accent))).padding([2, 8]).style(fill(c.accent, 7.0));
        let side = column![text(when(chat.time)).size(12).color(c.accent), count].spacing(7).align_x(iced::Right);
        let last = format!("{}: {}", face.name, chat.last);
        veil(app.settings.blur, c.text, super::list_row(letter.into(), &chat.name, last, side.into(), false, c, Msg::Visit(face.id, chat.jid.clone())))
    })).into()
}

/// Saved texts that fit what is being typed after a slash.
pub fn replies(app: &App) -> impl Iterator<Item = &(String, String)> {
    let typed = app.draft.strip_prefix('/').map(str::to_lowercase);
    app.settings.replies.iter().filter(move |(name, _)| typed.as_ref().is_some_and(|typed| name.starts_with(typed.as_str())))
}

pub fn replies_view<'a>(app: &'a App, c: Colors) -> Option<Element<'a, Msg>> {
    let rows: Vec<Element<_>> = replies(app).take(5).map(|(name, words)| {
        let line = row![text(format!("/{name}")).size(14).color(c.accent), one_line(words.replace('\n', " "), 14.0)].spacing(14);
        button(line).padding([7, 14]).width(Fill).style(row_style(false, c)).on_press(Msg::Insert(words.clone())).into()
    }).collect();
    (!rows.is_empty()).then(|| container(column(rows)).width(Fill).padding([4, 6]).style(fill(c.panel, 0.0)).into())
}

pub fn write_end() -> Task<Msg> {
    Task::batch([super::write(), iced::widget::operation::move_cursor_to_end("draft")])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reminder_times_are_in_the_future() {
        let at = |text: &str| text.parse::<ZonedDateTime>().unwrap();
        let names = |now: &ZonedDateTime| times(now).into_iter().map(|(name, t)| (name, t - now.timestamp().as_second())).collect::<Vec<_>>();
        assert_eq!(names(&at("2026-12-31T17:00:30[Asia/Jakarta]")), [("In 1 hour", 3600), ("Tonight at 19:00", 7170), ("Tomorrow at 9:00", 57570)]);
        assert_eq!(names(&at("2026-12-31T23:30:00[Asia/Jakarta]")), [("In 1 hour", 3600), ("Tomorrow at 9:00", 34200)]);
    }
}
