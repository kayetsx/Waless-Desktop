//! Chat history on disk, separate from the WhatsApp library's own session database.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Duration;

use rusqlite::functions::FunctionFlags;
use rusqlite::{Connection, OptionalExtension, Result, params};

pub const FAILED: i64 = -1;
pub const SENDING: i64 = 0;
pub const SENT: i64 = 1;
pub const DELIVERED: i64 = 2;
pub const READ: i64 = 3;

/// Where WhatsApp posts everyone's status updates.
pub const STATUS: &str = "status@broadcast";

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Kind {
    #[default]
    Text = 0,
    Photo = 1,
    Sticker = 2,
    Video = 3,
    /// A document or sound.
    File = 4,
}

fn kind(n: i64) -> Kind {
    match n {
        1 => Kind::Photo,
        2 => Kind::Sticker,
        3 => Kind::Video,
        4 => Kind::File,
        _ => Kind::Text,
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Chat {
    pub jid: String,
    pub name: String,
    pub group: bool,
    pub unread: u32,
    pub last: String,
    /// The last message is mine.
    pub mine: bool,
    pub time: i64,
    pub archived: bool,
    pub pinned: bool,
    /// The community this group belongs to.
    pub parent: Option<String>,
    /// This is a community itself, not a chat.
    pub community: bool,
    /// The group where a community's admins post announcements.
    pub announce: bool,
    pub muted: bool,
    pub favorite: bool,
    /// I marked it as unread myself.
    pub marked: bool,
    /// I said its last message needs no answer.
    pub settled: bool,
    /// I blocked this person. Filled in by the window, which hears it from WhatsApp.
    pub blocked: bool,
}

/// A list of chats that I made on my phone.
#[derive(Debug, Clone, Default)]
pub struct List {
    pub id: String,
    pub name: String,
    pub chats: HashSet<String>,
}

/// A message to come back to. `told` once it was announced.
#[derive(Debug, Clone, PartialEq)]
pub struct Reminder {
    pub chat: String,
    pub id: String,
    pub text: String,
    pub due: i64,
    pub told: bool,
}

/// A person, their name, and when they got and read a message.
pub type Receipt = (String, String, Option<i64>, Option<i64>);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Find {
    Files,
    Photos,
    Videos,
    Links,
}

/// A photo, video, file or link in any chat.
#[derive(Debug, Clone)]
pub struct Found {
    pub chat: String,
    /// The name of the chat.
    pub title: String,
    pub id: String,
    pub sender: String,
    pub mine: bool,
    pub text: String,
    pub time: i64,
    pub kind: Kind,
}

#[derive(Debug, Clone, Default)]
pub struct Stats {
    pub sent: u32,
    pub received: u32,
    /// The time of the oldest message.
    pub since: i64,
    /// Direct chats with the most messages.
    pub people: Vec<(String, u32)>,
    pub hours: [u32; 24],
    /// The emoji I use most.
    pub emoji: Vec<(String, u32)>,
}

/// The emoji in a text, each with its skin tone and joined parts.
fn emoji(text: &str) -> Vec<String> {
    let flag = |c: char| ('\u{1F1E6}'..='\u{1F1FF}').contains(&c);
    let tone = |c: char| ('\u{1F3FB}'..='\u{1F3FF}').contains(&c);
    let base = |c: char| matches!(c, '\u{1F300}'..='\u{1FAFF}' | '\u{2600}'..='\u{27BF}' | '\u{2B50}' | '\u{2B55}' | '\u{231A}' | '\u{231B}' | '\u{23F0}'..='\u{23F3}') && !tone(c);
    let mut found: Vec<String> = Vec::new();
    let mut letters = text.chars().peekable();
    while let Some(c) = letters.next() {
        if !base(c) && !flag(c) {
            continue;
        }
        let mut one = String::from(c);
        if flag(c) {
            one.extend(letters.next_if(|c| flag(*c)));
        }
        while let Some(c) = letters.next_if(|c| tone(*c) || matches!(c, '\u{FE0F}' | '\u{200D}')) {
            one.push(c);
            if c == '\u{200D}' {
                one.extend(letters.next());
            }
        }
        found.push(one);
    }
    found
}

/// A sticker I can send.
#[derive(Debug, Clone, PartialEq)]
pub struct Sticker {
    pub hash: String,
    pub favorite: bool,
    /// When it was last seen in a chat; 0 for one only known as a favorite.
    pub used: i64,
    /// Emoji and names that describe it.
    pub tags: String,
}

/// What asking the phone for a lost picture needs to know about a message.
pub struct Outline {
    pub id: String,
    pub sender: String,
    pub mine: bool,
    pub time: i64,
    pub lost: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Poster {
    pub jid: String,
    pub name: String,
    pub count: u32,
    /// Updates I have not opened here.
    pub unseen: u32,
    pub time: i64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Message {
    pub id: String,
    /// Who wrote it; empty for my own messages.
    pub sender: String,
    pub mine: bool,
    pub text: String,
    pub quote: Option<String>,
    pub time: i64,
    pub status: i64,
    pub kind: Kind,
    /// The original message, kept only to download its picture.
    pub media: Option<Vec<u8>>,
    pub starred: bool,
    pub pinned: bool,
    pub reactions: Vec<Reaction>,
    /// It mentions me or answers me. Known only while it is stored.
    pub to_me: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reaction {
    /// Empty for my own.
    pub sender: String,
    pub emoji: String,
    pub time: i64,
}

/// Ends the text of a message whose content stayed on the phone.
pub const AWAY: &str = " (open on your phone)";
pub const DELETED: &str = "Message deleted";

/// How sure we are of a name: one from my contacts beats one people give themselves.
#[derive(Clone, Copy)]
pub enum NameSource {
    Profile = 1,
    Contact = 2,
}

/// The name of `n`, a row of `names`. One people gave themselves is marked with ~, because anyone can pick any name.
const NAME: &str = "CASE WHEN n.source = 2 THEN n.name ELSE '~' || n.name END";
/// The same as a chat's title: someone I never saved shows as their number, when it is known.
const TITLE: &str = "CASE WHEN n.source = 2 THEN n.name WHEN n.jid NOT LIKE '%@s.whatsapp.net' THEN '~' || n.name END";

/// The most read receipts one opened chat sends. Beyond that the chat as a whole is marked as read:
/// thousands at once look like a robot.
const RECEIPTS: u32 = 300;

pub struct Store(Connection);

impl Store {
    pub fn open(dir: &Path) -> Result<Self> {
        let _ = std::fs::create_dir_all(dir); // opening reports the real problem
        let db = Connection::open(dir.join("chats.db"))?;
        // The window reads while the connection thread writes.
        db.busy_timeout(Duration::from_secs(5))?;
        let flags = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC;
        // SQLite's own knows only A to Z.
        db.create_scalar_function("lower", 1, flags, |c| Ok(c.get::<Option<String>>(0)?.map(|text| text.to_lowercase())))?;
        db.create_scalar_function("linked", 1, flags, |c| Ok(crate::ui::links(&c.get::<String>(0)?).next().is_some()))?;
        db.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             CREATE TABLE IF NOT EXISTS chats (
               jid TEXT PRIMARY KEY, name TEXT, unread INTEGER NOT NULL DEFAULT 0, time INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE IF NOT EXISTS messages (
               chat TEXT NOT NULL, id TEXT NOT NULL, sender TEXT NOT NULL, mine INTEGER NOT NULL,
               text TEXT NOT NULL, quote TEXT, time INTEGER NOT NULL, status INTEGER NOT NULL,
               PRIMARY KEY (chat, id)) WITHOUT ROWID;
             CREATE INDEX IF NOT EXISTS by_time ON messages (chat, time);
             CREATE TABLE IF NOT EXISTS names (jid TEXT PRIMARY KEY, name TEXT NOT NULL, source INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY);",
        )?;
        let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version < 1 {
            db.execute_batch(
                "BEGIN;
                 ALTER TABLE chats ADD COLUMN archived INTEGER NOT NULL DEFAULT 0;
                 ALTER TABLE chats ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;
                 ALTER TABLE chats ADD COLUMN parent TEXT;
                 ALTER TABLE chats ADD COLUMN community INTEGER NOT NULL DEFAULT 0;
                 ALTER TABLE messages ADD COLUMN kind INTEGER NOT NULL DEFAULT 0;
                 ALTER TABLE messages ADD COLUMN media BLOB;
                 PRAGMA user_version = 1;
                 COMMIT;",
            )?;
        }
        if version < 2 {
            db.execute_batch("BEGIN; ALTER TABLE chats ADD COLUMN muted INTEGER NOT NULL DEFAULT 0; PRAGMA user_version = 2; COMMIT;")?;
        }
        if version < 3 {
            db.execute_batch(
                "BEGIN;
                 ALTER TABLE chats ADD COLUMN announce INTEGER NOT NULL DEFAULT 0;
                 CREATE TABLE stickers (
                   hash TEXT PRIMARY KEY, media BLOB NOT NULL, used INTEGER NOT NULL DEFAULT 0,
                   favorite INTEGER NOT NULL DEFAULT 0, tags TEXT NOT NULL DEFAULT '');
                 PRAGMA user_version = 3;
                 COMMIT;",
            )?;
        }
        if version < 4 {
            db.execute_batch(
                "BEGIN;
                 ALTER TABLE chats ADD COLUMN marked INTEGER NOT NULL DEFAULT 0;
                 CREATE TABLE favorites (place INTEGER PRIMARY KEY, id TEXT NOT NULL, jid TEXT NOT NULL);
                 CREATE TABLE lists (id TEXT PRIMARY KEY, name TEXT NOT NULL);
                 CREATE TABLE listed (list TEXT NOT NULL, jid TEXT NOT NULL, PRIMARY KEY (list, jid)) WITHOUT ROWID;
                 PRAGMA user_version = 4;
                 COMMIT;",
            )?;
        }
        if version < 5 {
            db.execute_batch(
                "BEGIN;
                 ALTER TABLE messages ADD COLUMN starred INTEGER NOT NULL DEFAULT 0;
                 ALTER TABLE messages ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;
                 CREATE INDEX pins ON messages (chat) WHERE pinned > 0;
                 CREATE TABLE reactions (
                   chat TEXT NOT NULL, id TEXT NOT NULL, sender TEXT NOT NULL, emoji TEXT NOT NULL, time INTEGER NOT NULL,
                   PRIMARY KEY (chat, id, sender)) WITHOUT ROWID;
                 CREATE TABLE receipts (
                   chat TEXT NOT NULL, id TEXT NOT NULL, jid TEXT NOT NULL, delivered INTEGER, read INTEGER,
                   PRIMARY KEY (chat, id, jid)) WITHOUT ROWID;
                 PRAGMA user_version = 5;
                 COMMIT;",
            )?;
        }
        if version < 6 {
            // `place` tells messages of the same second apart: a later one is larger.
            // `owed` are read receipts WhatsApp has not taken yet; an empty id means the whole chat.
            db.execute_batch(
                "BEGIN;
                 ALTER TABLE messages ADD COLUMN place INTEGER NOT NULL DEFAULT 0;
                 CREATE TABLE owed (chat TEXT NOT NULL, id TEXT NOT NULL, sender TEXT NOT NULL, PRIMARY KEY (chat, id)) WITHOUT ROWID;
                 PRAGMA user_version = 6;
                 COMMIT;",
            )?;
        }
        if version < 7 {
            db.execute_batch(
                "BEGIN;
                 ALTER TABLE messages ADD COLUMN to_me INTEGER NOT NULL DEFAULT 0;
                 ALTER TABLE chats ADD COLUMN settled INTEGER NOT NULL DEFAULT 0;
                 PRAGMA user_version = 7;
                 COMMIT;",
            )?;
        }
        if version < 8 {
            // `extras` is mine alone and never sent: a note about a chat, and its theme.
            // The row without a chat holds the theme of the whole account.
            db.execute_batch(
                "BEGIN;
                 CREATE TABLE reminders (
                   chat TEXT NOT NULL, id TEXT NOT NULL, due INTEGER NOT NULL, told INTEGER NOT NULL DEFAULT 0,
                   PRIMARY KEY (chat, id)) WITHOUT ROWID;
                 ALTER TABLE chats ADD COLUMN size INTEGER NOT NULL DEFAULT 0;
                 CREATE TABLE extras (chat TEXT PRIMARY KEY, note TEXT NOT NULL DEFAULT '', theme TEXT);
                 PRAGMA user_version = 8;
                 COMMIT;",
            )?;
        }
        Ok(Self(db))
    }

    /// Reminds me of a message at a time, or not any more.
    pub fn remind(&self, chat: &str, id: &str, due: Option<i64>) -> Result<()> {
        match due {
            Some(due) => self.0.execute("INSERT OR REPLACE INTO reminders (chat, id, due) VALUES (?1, ?2, ?3)", params![chat, id, due]),
            None => self.0.execute("DELETE FROM reminders WHERE chat = ?1 AND id = ?2", [chat, id]),
        }
        .map(drop)
    }

    pub fn reminded(&self, chat: &str, id: &str) -> Result<()> {
        self.0.execute("UPDATE reminders SET told = 1 WHERE chat = ?1 AND id = ?2", [chat, id]).map(drop)
    }

    /// The next one first. A message that is gone takes its reminder with it.
    pub fn reminders(&self) -> Result<Vec<Reminder>> {
        let mut query = self.0.prepare("SELECT r.chat, r.id, m.text, r.due, r.told FROM reminders r JOIN messages m ON m.chat = r.chat AND m.id = r.id ORDER BY r.due")?;
        query.query_map([], |r| Ok(Reminder { chat: r.get(0)?, id: r.get(1)?, text: r.get(2)?, due: r.get(3)?, told: r.get(4)? }))?.collect()
    }

    /// My private note about a chat, and the name of its theme.
    pub fn extras(&self, chat: &str) -> (String, Option<String>) {
        self.0.query_row("SELECT note, theme FROM extras WHERE chat = ?1", [chat], |r| Ok((r.get(0)?, r.get(1)?))).unwrap_or_default()
    }

    pub fn set_note(&self, chat: &str, note: &str) -> Result<()> {
        self.0.execute("INSERT INTO extras (chat, note) VALUES (?1, ?2) ON CONFLICT DO UPDATE SET note = ?2", [chat, note]).map(drop)
    }

    pub fn set_theme(&self, chat: &str, theme: Option<&str>) -> Result<()> {
        self.0.execute("INSERT INTO extras (chat, theme) VALUES (?1, ?2) ON CONFLICT DO UPDATE SET theme = ?2", params![chat, theme]).map(drop)
    }

    /// Searches all chats, the newest first. Words can be in the text, the names, or the date as 27/12/2026.
    pub fn find(&self, what: Find, words: &str, limit: u32) -> Result<Vec<Found>> {
        let kinds = match what {
            Find::Files => "(m.kind = 4 OR m.text LIKE '📄 %')",
            Find::Photos => "m.kind = 1",
            Find::Videos => "m.kind = 3",
            Find::Links => "linked(m.text)",
        };
        let mut query = self.0.prepare(&format!(
            "SELECT * FROM (
               SELECT m.chat, coalesce((SELECT coalesce(CASE WHEN c.jid LIKE '%@g.us' THEN c.name END, {TITLE}, c.name)
                 FROM chats c LEFT JOIN names n ON n.jid = c.jid WHERE c.jid = m.chat), '') AS title,
                 m.id, m.sender, coalesce({NAME}, '') AS name, m.mine, m.text, m.time, m.kind, m.place
               FROM messages m LEFT JOIN names n ON n.jid = m.sender WHERE m.chat != '{STATUS}' AND {kinds})
             WHERE ?1 = '' OR instr(lower(text), ?1) OR instr(lower(title), ?1) OR instr(lower(name), ?1)
               OR instr(strftime('%d/%m/%Y', time, 'unixepoch', 'localtime'), ?1)
             ORDER BY time DESC, place DESC LIMIT ?2"
        ))?;
        query
            .query_map(params![words.trim().to_lowercase(), limit], |r| {
                let named = |name: String, jid: &str| if name.is_empty() { number(jid) } else { name };
                let (chat, sender): (String, String) = (r.get(0)?, r.get(3)?);
                Ok(Found { title: named(r.get(1)?, &chat), id: r.get(2)?, sender: named(r.get(4)?, &sender), mine: r.get(5)?, text: r.get(6)?, time: r.get(7)?, kind: kind(r.get(8)?), chat })
            })?
            .collect()
    }

    pub fn stats(&self) -> Result<Stats> {
        let mut stats = self.0.query_row("SELECT coalesce(sum(mine), 0), coalesce(sum(NOT mine), 0), coalesce(min(time), unixepoch()) FROM messages WHERE chat != ?1", [STATUS], |r| {
            Ok(Stats { sent: r.get(0)?, received: r.get(1)?, since: r.get(2)?, ..Default::default() })
        })?;
        let mut query = self.0.prepare(&format!(
            "SELECT m.chat, {TITLE}, count(*) FROM messages m LEFT JOIN names n ON n.jid = m.chat
             WHERE m.chat NOT LIKE '%@g.us' AND m.chat != ?1 AND coalesce(n.name, '') NOT LIKE '% (You)' GROUP BY m.chat ORDER BY count(*) DESC LIMIT 5"
        ))?;
        stats.people = query.query_map([STATUS], |r| Ok((r.get::<_, Option<String>>(1)?.unwrap_or(number(&r.get::<_, String>(0)?)), r.get(2)?)))?.collect::<Result<_>>()?;
        let mut query = self.0.prepare("SELECT CAST(strftime('%H', time, 'unixepoch', 'localtime') AS INTEGER), count(*) FROM messages WHERE chat != ?1 GROUP BY 1")?;
        for hour in query.query_map([STATUS], |r| Ok((r.get::<_, u32>(0)?, r.get(1)?)))? {
            let (hour, count) = hour?;
            stats.hours[hour as usize % 24] = count;
        }
        let mut count: HashMap<String, u32> = HashMap::new();
        let mut query = self.0.prepare("SELECT text FROM messages WHERE mine AND kind = 0 AND chat != ?1")?;
        for text in query.query_map([STATUS], |r| r.get::<_, String>(0))? {
            // Labels such as the paper sheet of a document were not typed by me.
            let text = text?;
            if !["📄 ", "📷 ", "🎬 ", "🎤 ", "📊 ", "👤 ", "📍 "].iter().any(|label| text.starts_with(label)) {
                emoji(&text).into_iter().for_each(|e| *count.entry(e).or_default() += 1);
            }
        }
        stats.emoji = count.into_iter().collect();
        stats.emoji.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        stats.emoji.truncate(8);
        Ok(stats)
    }

    /// The messages around one of them, oldest first. It is the sixth, unless fewer came before it.
    pub fn around(&self, chat: &str, id: &str) -> Result<Vec<Message>> {
        let sql = "SELECT count(*) FROM messages m, messages x WHERE m.chat = ?1 AND x.chat = ?1 AND x.id = ?2 AND (m.time, m.place, m.id) > (x.time, x.place, x.id)";
        let newer: u32 = self.0.query_row(sql, [chat, id], |r| r.get(0))?;
        self.list(chat, None, 0, newer.min(44) + 6, false, newer.saturating_sub(44))
    }

    /// Runs `work` as one transaction: all of it is stored, or none.
    pub fn together<T>(&self, work: impl FnOnce(&Self) -> Result<T>) -> Result<T> {
        let tx = self.0.unchecked_transaction()?;
        let out = work(self)?;
        tx.commit()?;
        Ok(out)
    }

    pub fn linked(&self) -> bool {
        self.has("linked")
    }

    pub fn set_linked(&self, linked: bool) -> Result<()> {
        // These belong to the account that is leaving.
        self.0.execute_batch(if linked {
            "INSERT OR IGNORE INTO meta VALUES ('linked')"
        } else {
            "DELETE FROM meta WHERE key NOT LIKE 'account %'; DELETE FROM stickers; DELETE FROM favorites; DELETE FROM lists; DELETE FROM listed; DELETE FROM owed"
        })
    }

    /// Notes whose chats these are. If they are someone else's, they move to a file of their own in `dir` first.
    pub fn belongs_to(&self, account: &str, dir: &Path) -> Result<()> {
        let mark = format!("account {account}");
        let before: Option<String> = self.0.query_row("SELECT key FROM meta WHERE key LIKE 'account %'", [], |r| r.get(0)).optional()?;
        if before.as_ref().is_some_and(|before| *before != mark) {
            let old = dir.join(format!("chats-old-{}.db", jiff::Timestamp::now().as_millisecond()));
            self.0.execute("VACUUM INTO ?1", [old.to_string_lossy()])?;
            self.together(|s| {
                let mut tables = s.0.prepare("SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")?;
                let tables: Vec<String> = tables.query_map([], |r| r.get(0))?.collect::<Result<_>>()?;
                tables.iter().try_for_each(|table| s.0.execute(&format!("DELETE FROM {table}"), []).map(drop))?;
                s.set_linked(true)
            })?;
        }
        self.mark(&mark)
    }

    /// Whether something was marked as done for the account linked now.
    pub fn has(&self, mark: &str) -> bool {
        self.0.query_row("SELECT 1 FROM meta WHERE key = ?1", [mark], |_| Ok(())).is_ok()
    }

    pub fn mark(&self, mark: &str) -> Result<()> {
        self.0.execute("INSERT OR IGNORE INTO meta VALUES (?1)", [mark]).map(drop)
    }

    /// Stores a message once. Returns whether it was new.
    pub fn add(&self, chat: &str, m: &Message, unread: bool) -> Result<bool> {
        let new = self.0.execute(
            "INSERT OR IGNORE INTO messages (chat, id, sender, mine, text, quote, time, status, kind, media, starred, place, to_me)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![chat, m.id, m.sender, m.mine, m.text, m.quote, m.time, m.status, m.kind as i64, m.media, m.starred, jiff::Timestamp::now().as_nanosecond() as i64, m.to_me],
        )? > 0;
        if !new {
            // Saved by a version that did not keep pictures.
            let sql = "UPDATE messages SET kind = ?3, media = ?4, text = ?5 WHERE chat = ?1 AND id = ?2 AND media IS NULL
                       AND mine = ?7 AND text != 'Message deleted' AND (mine OR sender = ?6) AND (?4 IS NOT NULL OR text LIKE '%(open on your phone)')";
            self.0.execute(sql, params![chat, m.id, m.kind as i64, m.media, m.text, m.sender, m.mine])?;
        }
        for r in &m.reactions {
            self.react(chat, &m.id, r)?;
        }
        if new {
            self.0.execute(
                "INSERT INTO chats (jid, unread, time) VALUES (?1, ?2, ?3)
                 ON CONFLICT (jid) DO UPDATE SET unread = unread + ?2, time = max(time, ?3)",
                params![chat, unread as u32, m.time],
            )?;
        }
        Ok(new)
    }

    pub fn set_chat(&self, jid: &str, name: Option<&str>, unread: Option<u32>) -> Result<()> {
        self.0
            .execute(
                "INSERT INTO chats (jid, name, unread) VALUES (?1, ?2, coalesce(?3, 0))
                 ON CONFLICT (jid) DO UPDATE SET name = coalesce(?2, name), unread = coalesce(?3, unread)",
                params![jid, name.filter(|n| !n.trim().is_empty()), unread],
            )
            .map(drop)
    }

    /// Mutes a chat until this time in seconds; 0 means it is not muted.
    pub fn mute(&self, jid: &str, until: i64) -> Result<()> {
        let sql = "INSERT INTO chats (jid, muted) VALUES (?1, ?2) ON CONFLICT (jid) DO UPDATE SET muted = ?2";
        self.0.execute(sql, params![jid, until]).map(drop)
    }

    /// The chat's name, if a message arriving now deserves a notification.
    pub fn announces(&self, jid: &str, now: i64) -> Option<String> {
        let sql = format!(
            "SELECT coalesce({TITLE}, c.name) FROM chats c LEFT JOIN names n ON n.jid = c.jid
             WHERE c.jid = ?1 AND NOT c.archived AND c.muted <= ?2"
        );
        let name: Option<String> = self.0.query_row(&sql, params![jid, now], |r| r.get(0)).ok()?;
        Some(name.unwrap_or_else(|| number(jid)))
    }

    /// Remembers that I opened this person's status updates.
    pub fn see_status(&self, jid: &str) -> Result<()> {
        self.0.execute("UPDATE messages SET status = ?3 WHERE chat = ?1 AND sender = ?2 AND NOT mine", params![STATUS, jid, READ]).map(drop)
    }

    /// Everyone in my phone's contacts.
    pub fn all_contacts(&self) -> Result<Vec<String>> {
        let mut query = self.0.prepare("SELECT jid FROM names WHERE source = 2 AND jid LIKE '%@s.whatsapp.net'")?;
        query.query_map([], |r| r.get(0))?.collect()
    }

    /// Keeps the name but no longer counts it as a contact: one person, or everyone.
    pub fn not_contact(&self, jid: Option<&str>) -> Result<()> {
        self.0.execute("UPDATE names SET source = 1 WHERE ?1 IS NULL OR jid = ?1", [jid]).map(drop)
    }

    /// Changes only what is given.
    pub fn arrange(&self, jid: &str, archived: Option<bool>, pinned: Option<bool>) -> Result<()> {
        self.0
            .execute(
                "INSERT INTO chats (jid, archived, pinned) VALUES (?1, coalesce(?2, 0), coalesce(?3, 0))
                 ON CONFLICT (jid) DO UPDATE SET archived = coalesce(?2, archived), pinned = coalesce(?3, pinned)",
                params![jid, archived, pinned],
            )
            .map(drop)
    }

    pub fn set_group(&self, jid: &str, name: Option<&str>, parent: Option<&str>, community: bool, announce: bool) -> Result<()> {
        self.set_chat(jid, name, None)?;
        self.0.execute("UPDATE chats SET parent = ?2, community = ?3, announce = ?4 WHERE jid = ?1", params![jid, parent, community, announce]).map(drop)
    }

    /// People in my contacts whose name contains `search`.
    pub fn contacts(&self, search: &str) -> Result<Vec<Chat>> {
        let mut query = self.0.prepare(
            "SELECT jid, name FROM names WHERE source = 2 AND instr(lower(name), lower(?1)) AND jid LIKE '%@s.whatsapp.net' ORDER BY name LIMIT 30",
        )?;
        query.query_map([search], |r| Ok(Chat { jid: r.get(0)?, name: r.get(1)?, ..Default::default() }))?.collect()
    }

    /// The name known for a person, if any.
    pub fn name(&self, jid: &str) -> Option<String> {
        self.0.query_row(&format!("SELECT {NAME} FROM names n WHERE jid = ?1"), [jid], |r| r.get(0)).ok()
    }

    pub fn media(&self, chat: &str, id: &str) -> Option<Vec<u8>> {
        self.0.query_row("SELECT media FROM messages WHERE chat = ?1 AND id = ?2", [chat, id], |r| r.get(0)).ok().flatten()
    }

    /// The stickers in stored messages, with their times.
    pub fn sticker_messages(&self) -> Result<Vec<(Vec<u8>, i64)>> {
        let mut query = self.0.prepare("SELECT media, time FROM messages WHERE kind = 2 AND media IS NOT NULL AND chat != ?1")?;
        query.query_map([STATUS], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
    }

    /// Adds a sticker to the collection, or notes that it was seen again.
    pub fn keep_sticker(&self, hash: &str, media: &[u8], used: i64, tags: &str) -> Result<()> {
        self.0
            .execute(
                "INSERT INTO stickers (hash, media, used, tags) VALUES (?1, ?2, ?3, ?4) ON CONFLICT (hash) DO UPDATE SET
                   media = CASE WHEN ?3 >= used THEN ?2 ELSE media END, used = max(used, ?3), tags = CASE WHEN ?4 = '' THEN tags ELSE ?4 END",
                params![hash, media, used, tags],
            )
            .map(drop)
    }

    pub fn tag_sticker(&self, hash: &str, tags: &str) -> Result<()> {
        self.0.execute("UPDATE stickers SET tags = tags || ' ' || ?2 WHERE hash = ?1 AND instr(tags, ?2) = 0", [hash, tags]).map(drop)
    }

    pub fn favor(&self, hash: &str, on: bool, media: &[u8]) -> Result<()> {
        if on {
            let sql = "INSERT INTO stickers (hash, media, favorite) VALUES (?1, ?2, 1) ON CONFLICT (hash) DO UPDATE SET favorite = 1";
            self.0.execute(sql, params![hash, media]).map(drop)
        } else {
            self.0.execute("UPDATE stickers SET favorite = 0 WHERE hash = ?1", [hash]).map(drop)
        }
    }

    pub fn sticker(&self, hash: &str) -> Option<Vec<u8>> {
        self.0.query_row("SELECT media FROM stickers WHERE hash = ?1", [hash], |r| r.get(0)).ok()
    }

    /// My stickers, the newest first.
    pub fn stickers(&self) -> Result<Vec<Sticker>> {
        let mut query = self.0.prepare("SELECT hash, favorite, used, tags FROM stickers WHERE used > 0 OR favorite ORDER BY used DESC LIMIT 1000")?;
        query.query_map([], |r| Ok(Sticker { hash: r.get(0)?, favorite: r.get(1)?, used: r.get(2)?, tags: r.get(3)? }))?.collect()
    }

    pub fn mark_unread(&self, chat: &str, on: bool) -> Result<()> {
        self.0.execute("UPDATE chats SET marked = ?2, unread = CASE WHEN ?2 THEN unread ELSE 0 END WHERE jid = ?1", params![chat, on]).map(drop)
    }

    /// Notes that the last message of a chat needs no answer, or that it does after all.
    pub fn settle(&self, chat: &str, on: bool) -> Result<()> {
        self.0.execute("UPDATE chats SET settled = iif(?2, time, 0) WHERE jid = ?1", params![chat, on]).map(drop)
    }

    /// The time of the oldest of a chat's `unread` newest messages from others.
    pub fn unread_since(&self, chat: &str, unread: u32) -> i64 {
        let sql = "SELECT time FROM messages WHERE chat = ?1 AND NOT mine ORDER BY time DESC, place DESC, id DESC LIMIT 1 OFFSET ?2";
        self.0.query_row(sql, params![chat, unread.saturating_sub(1)], |r| r.get(0)).unwrap_or(0)
    }

    /// Removes a chat's messages up to a time, and with `starred` those too. With `delete` the chat leaves the list, unless newer ones are left.
    pub fn clear(&self, chat: &str, delete: bool, starred: bool, upto: i64) -> Result<()> {
        self.0.execute("DELETE FROM messages WHERE chat = ?1 AND time <= ?2 AND (?3 OR NOT starred)", params![chat, upto, starred])?;
        for table in ["reactions", "receipts", "reminders"] {
            self.0.execute(&format!("DELETE FROM {table} WHERE chat = ?1 AND id NOT IN (SELECT id FROM messages WHERE chat = ?1)"), [chat])?;
        }
        let left = "(SELECT count(*) FROM messages WHERE chat = ?1 AND NOT mine)";
        self.0.execute(&format!("UPDATE chats SET unread = min(unread, {left}), marked = 0 WHERE jid = ?1"), [chat])?;
        if delete {
            let newest = "(SELECT coalesce(max(time), 0) FROM messages WHERE chat = ?1)";
            self.0.execute(&format!("UPDATE chats SET time = {newest}, archived = 0, pinned = 0 WHERE jid = ?1"), [chat])?;
        }
        Ok(())
    }

    /// Keeps someone's reaction to a message, or takes it back when its emoji is empty.
    pub fn react(&self, chat: &str, id: &str, r: &Reaction) -> Result<()> {
        // An empty one stays stored, so that an older one arriving late does not come back.
        let sql = "INSERT INTO reactions VALUES (?1, ?2, ?3, ?4, ?5)
                   ON CONFLICT DO UPDATE SET emoji = excluded.emoji, time = excluded.time WHERE excluded.time >= time";
        self.0.execute(sql, params![chat, id, r.sender, r.emoji, r.time]).map(drop)
    }

    /// Videos that were stored before Waless knew which of them are GIFs: (chat, id, message).
    pub fn videos(&self) -> Result<Vec<(String, String, Vec<u8>)>> {
        let mut query = self.0.prepare("SELECT chat, id, media FROM messages WHERE kind = ?1 AND media IS NOT NULL")?;
        query.query_map([Kind::Video as i64], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect()
    }

    pub fn call_gif(&self, chat: &str, id: &str) -> Result<()> {
        self.0.execute("UPDATE messages SET text = replace(text, '🎬 Video', 'GIF') WHERE chat = ?1 AND id = ?2", [chat, id]).map(drop)
    }

    pub fn star(&self, chat: &str, id: &str, on: bool) -> Result<()> {
        self.0.execute("UPDATE messages SET starred = ?3 WHERE chat = ?1 AND id = ?2", params![chat, id, on]).map(drop)
    }

    /// Pins a message until this time; 0 unpins it.
    pub fn pin(&self, chat: &str, id: &str, until: i64) -> Result<()> {
        self.0.execute("UPDATE messages SET pinned = ?3 WHERE chat = ?1 AND id = ?2", params![chat, id, until]).map(drop)
    }

    /// The newest pinned message of a chat: its id and text.
    pub fn pinned(&self, chat: &str) -> Option<(String, String)> {
        let sql = "SELECT id, text FROM messages WHERE chat = ?1 AND pinned > 0 AND pinned > unixepoch() ORDER BY time DESC LIMIT 1";
        self.0.query_row(sql, [chat], |r| Ok((r.get(0)?, r.get(1)?))).ok()
    }

    /// Removes one message here.
    pub fn delete(&self, chat: &str, id: &str) -> Result<()> {
        ["messages", "reactions", "receipts"].iter().try_for_each(|table| self.0.execute(&format!("DELETE FROM {table} WHERE chat = ?1 AND id = ?2"), [chat, id]).map(drop))
    }

    /// Its writer, or with `admin` an admin of the group, deleted a message for everyone.
    /// Returns false when it was someone who may not.
    pub fn revoke(&self, chat: &str, id: &str, mine: bool, sender: &str, admin: bool) -> Result<bool> {
        let sql = "UPDATE messages SET text = ?5, quote = NULL, kind = 0, media = NULL, starred = 0, pinned = 0
                   WHERE chat = ?1 AND id = ?2 AND (?6 OR (mine = ?3 AND (mine OR sender = ?4)))";
        let done = self.0.execute(sql, params![chat, id, mine, sender, DELETED, admin])? > 0;
        if done {
            self.0.execute("DELETE FROM reactions WHERE chat = ?1 AND id = ?2", [chat, id])?;
        }
        Ok(done)
    }

    /// Notes when someone got or read a message of mine.
    pub fn receipt(&self, chat: &str, id: &str, jid: &str, read: bool, time: i64) -> Result<()> {
        let sql = "INSERT INTO receipts SELECT ?1, ?2, ?3, iif(?4, NULL, ?5), iif(?4, ?5, NULL)
                   WHERE EXISTS (SELECT 1 FROM messages WHERE chat = ?1 AND id = ?2 AND mine)
                   ON CONFLICT DO UPDATE SET delivered = coalesce(delivered, excluded.delivered), read = coalesce(read, excluded.read)";
        self.0.execute(sql, params![chat, id, jid, read, time]).map(drop)
    }

    /// Notes how many people are in a group, me too.
    pub fn set_size(&self, chat: &str, size: usize) -> Result<()> {
        self.0.execute("UPDATE chats SET size = ?2 WHERE jid = ?1", params![chat, size as i64]).map(drop)
    }

    /// A receipt came in. In a group a message counts as delivered or read once that is true for everyone else in it.
    pub fn arrive(&self, chat: &str, id: &str, status: i64) -> Result<()> {
        let mut status = status;
        if chat.ends_with("@g.us") {
            let others: i64 = self.0.query_row("SELECT size - 1 FROM chats WHERE jid = ?1", [chat], |r| r.get(0)).optional()?.unwrap_or(-1);
            let (got, read): (i64, i64) = self.0.query_row("SELECT count(*), count(read) FROM receipts WHERE chat = ?1 AND id = ?2", [chat, id], |r| Ok((r.get(0)?, r.get(1)?)))?;
            status = if others < 1 || got < others { SENT } else if read < others { DELIVERED } else { READ };
        }
        self.raise_status(chat, id, status)
    }

    /// Who got and who read a message: (jid, name, delivered, read).
    pub fn receipts(&self, chat: &str, id: &str) -> Result<Vec<Receipt>> {
        let mut query = self.0.prepare(
            &format!("SELECT r.jid, {NAME}, r.delivered, r.read FROM receipts r LEFT JOIN names n ON n.jid = r.jid
             WHERE r.chat = ?1 AND r.id = ?2 ORDER BY r.read IS NULL, r.read, r.delivered"),
        )?;
        query.query_map([chat, id], |r| {
            let jid: String = r.get(0)?;
            Ok((jid.clone(), r.get::<_, Option<String>>(1)?.unwrap_or(number(&jid)), r.get(2)?, r.get(3)?))
        })?.collect()
    }

    /// The ids of messages that may have a picture on disk.
    pub fn pictured(&self, chat: &str, starred: bool, upto: i64) -> Result<Vec<String>> {
        self.0.prepare("SELECT id FROM messages WHERE chat = ?1 AND kind != 0 AND time <= ?2 AND (?3 OR NOT starred)")?.query_map(params![chat, upto, starred], |r| r.get(0))?.collect()
    }

    /// My favorite chats in order: (WhatsApp's id, the chat here).
    pub fn favorites(&self) -> Result<Vec<(String, String)>> {
        self.0.prepare("SELECT id, jid FROM favorites ORDER BY place")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
    }

    pub fn set_favorites(&self, all: &[(String, String)]) -> Result<()> {
        self.0.execute("DELETE FROM favorites", [])?;
        all.iter().try_for_each(|(id, jid)| self.0.execute("INSERT INTO favorites (id, jid) VALUES (?1, ?2)", [id, jid]).map(drop))
    }

    /// Names a list, or removes it.
    pub fn set_list(&self, id: &str, name: Option<&str>) -> Result<()> {
        let Some(name) = name else {
            self.0.execute("DELETE FROM listed WHERE list = ?1", [id])?;
            return self.0.execute("DELETE FROM lists WHERE id = ?1", [id]).map(drop);
        };
        self.0.execute("INSERT INTO lists VALUES (?1, ?2) ON CONFLICT (id) DO UPDATE SET name = ?2", [id, name]).map(drop)
    }

    pub fn put_in_list(&self, list: &str, jid: &str, on: bool) -> Result<()> {
        let sql = if on { "INSERT OR IGNORE INTO listed VALUES (?1, ?2)" } else { "DELETE FROM listed WHERE list = ?1 AND jid = ?2" };
        self.0.execute(sql, [list, jid]).map(drop)
    }

    pub fn lists(&self) -> Result<Vec<List>> {
        let mut query = self.0.prepare("SELECT l.id, l.name, d.jid FROM lists l LEFT JOIN listed d ON d.list = l.id ORDER BY l.name, l.id")?;
        let mut lists: Vec<List> = Vec::new();
        let mut rows = query.query([])?;
        while let Some(r) = rows.next()? {
            let id: String = r.get(0)?;
            if lists.last().is_none_or(|list| list.id != id) {
                lists.push(List { id, name: r.get(1)?, ..Default::default() });
            }
            if let (Some(list), Some(jid)) = (lists.last_mut(), r.get(2)?) {
                list.chats.insert(jid);
            }
        }
        Ok(lists)
    }

    /// The newest messages of a chat, newest first, and which of them miss their picture.
    pub fn outline(&self, chat: &str) -> Result<Vec<Outline>> {
        let mut query = self.0.prepare(
            "SELECT id, sender, mine, time, media IS NULL AND kind = 0 AND
               (text LIKE '📷 Photo%' OR text LIKE '🎬 Video%' OR text = 'Sticker (open on your phone)')
             FROM messages WHERE chat = ?1 ORDER BY time DESC, place DESC, id DESC LIMIT 500",
        )?;
        query.query_map([chat], |r| Ok(Outline { id: r.get(0)?, sender: r.get(1)?, mine: r.get(2)?, time: r.get(3)?, lost: r.get(4)? }))?.collect()
    }

    /// Who wrote a message, and whether that was me.
    pub fn writer(&self, chat: &str, id: &str) -> Option<(String, bool)> {
        self.0.query_row("SELECT sender, mine FROM messages WHERE chat = ?1 AND id = ?2", [chat, id], |r| Ok((r.get(0)?, r.get(1)?))).ok()
    }

    /// People with status updates from the last 24 hours, newest first. My own come first, under `STATUS`.
    pub fn posters(&self, now: i64) -> Result<Vec<Poster>> {
        let mut query = self.0.prepare(
            &format!("SELECT CASE WHEN m.mine THEN m.chat ELSE m.sender END AS who, m.mine, {TITLE}, count(*), max(m.time),
               sum(NOT m.mine AND m.status < 3) FROM messages m LEFT JOIN names n ON n.jid = m.sender
             WHERE m.chat = ?1 AND m.time > ?2 GROUP BY who ORDER BY m.mine DESC, max(m.time) DESC"),
        )?;
        query
            .query_map(params![STATUS, now - 86_400], |r| {
                let jid: String = r.get(0)?;
                let name: Option<String> = r.get(2)?;
                Ok(Poster {
                    name: if r.get(1)? { "My status".into() } else { name.unwrap_or_else(|| number(&jid)) },
                    jid,
                    count: r.get(3)?,
                    time: r.get(4)?,
                    unseen: r.get(5)?,
                })
            })?
            .collect()
    }

    pub fn has_chat_name(&self, jid: &str) -> bool {
        self.0.query_row("SELECT 1 FROM chats WHERE jid = ?1 AND name IS NOT NULL", [jid], |_| Ok(())).is_ok()
    }

    pub fn set_name(&self, jid: &str, name: &str, source: NameSource) -> Result<()> {
        if name.trim().is_empty() {
            return Ok(());
        }
        self.0
            .execute(
                "INSERT INTO names VALUES (?1, ?2, ?3)
                 ON CONFLICT (jid) DO UPDATE SET name = ?2, source = ?3 WHERE ?3 >= source",
                params![jid, name, source as i64],
            )
            .map(drop)
    }

    /// Moves a message's status forward. Late receipts never move it back.
    pub fn raise_status(&self, chat: &str, id: &str, status: i64) -> Result<()> {
        self.0
            .execute(
                "UPDATE messages SET status = ?3 WHERE chat = ?1 AND id = ?2 AND mine AND status < ?3",
                params![chat, id, status],
            )
            .map(drop)
    }

    /// Marks a message that is still being sent as failed, or a failed one as being sent again.
    pub fn swap_status(&self, chat: &str, id: &str, from: i64, to: i64) -> Result<bool> {
        let sql = "UPDATE messages SET status = ?4 WHERE chat = ?1 AND id = ?2 AND mine AND status = ?3";
        Ok(self.0.execute(sql, params![chat, id, from, to])? > 0)
    }

    /// Messages that were on their way out when the app stopped.
    pub fn fail_unsent(&self) -> Result<()> {
        self.0.execute("UPDATE messages SET status = ?1 WHERE status = ?2 AND mine", [FAILED, SENDING]).map(drop)
    }

    /// Changes the text of a message, only when `sender` is the one who wrote it. Returns whether it did.
    pub fn rewrite(&self, chat: &str, id: &str, mine: bool, sender: &str, text: &str) -> Result<bool> {
        self.0
            .execute(
                "UPDATE messages SET text = ?5 WHERE chat = ?1 AND id = ?2 AND mine = ?3 AND (mine OR sender = ?4)",
                params![chat, id, mine, sender, text],
            )
            .map(|changed| changed > 0)
    }

    pub fn set_media(&self, chat: &str, id: &str, media: &[u8]) -> Result<()> {
        self.0.execute("UPDATE messages SET media = ?3 WHERE chat = ?1 AND id = ?2", params![chat, id, media]).map(drop)
    }

    /// Whose chats these are: the number, and the name I gave myself if it is known.
    pub fn me(&self) -> Option<(String, Option<String>)> {
        let number: String = self.0.query_row("SELECT substr(key, 9) FROM meta WHERE key LIKE 'account %'", [], |r| r.get(0)).ok()?;
        let name: Option<String> = self.0.query_row("SELECT name FROM names WHERE jid = ?1", [format!("{number}@s.whatsapp.net")], |r| r.get(0)).ok();
        let name = name.map(|name| name.trim_end_matches(" (You)").trim().to_string()).filter(|name| !name.is_empty());
        Some((number, name))
    }

    /// Clears the unread count, and notes which senders are still to be told.
    pub fn read(&self, chat: &str) -> Result<()> {
        let sql = "INSERT OR IGNORE INTO owed SELECT chat, id, sender FROM messages WHERE chat = ?1 AND NOT mine
                   ORDER BY time DESC, place DESC, id DESC LIMIT coalesce((SELECT min(unread, ?2) FROM chats WHERE jid = ?1), 0)";
        self.0.execute(sql, params![chat, RECEIPTS])?;
        self.0.execute("INSERT OR IGNORE INTO owed SELECT jid, '', '' FROM chats WHERE jid = ?1 AND (marked OR unread > ?2)", params![chat, RECEIPTS])?;
        self.0.execute("UPDATE chats SET unread = 0, marked = 0 WHERE jid = ?1", [chat]).map(drop)
    }

    /// Read receipts still to be sent, for one chat or all: (chat, sender, id).
    pub fn owed(&self, chat: Option<&str>) -> Result<Vec<(String, String, String)>> {
        let mut query = self.0.prepare("SELECT chat, sender, id FROM owed WHERE ?1 IS NULL OR chat = ?1 ORDER BY chat, sender")?;
        query.query_map([chat], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect()
    }

    pub fn told(&self, chat: &str, ids: &[String]) -> Result<()> {
        ids.iter().try_for_each(|id| self.0.execute("DELETE FROM owed WHERE chat = ?1 AND id = ?2", [chat, id]).map(drop))
    }

    pub fn text(&self, chat: &str, id: &str) -> Result<String> {
        self.0.query_row("SELECT text FROM messages WHERE chat = ?1 AND id = ?2", [chat, id], |r| r.get(0))
    }

    /// Every chat, group and community; empty direct chats are left out.
    pub fn chats(&self) -> Result<Vec<Chat>> {
        let mut query = self.0.prepare(
            &format!("SELECT c.jid, coalesce(CASE WHEN c.jid LIKE '%@g.us' THEN c.name END, {TITLE}, c.name), c.unread, c.time, l.text, coalesce(l.mine, 0),
               c.archived, c.pinned, c.parent, c.community, c.announce, c.muted > unixepoch(),
               c.marked, EXISTS (SELECT 1 FROM favorites f WHERE f.jid = c.jid), c.settled >= c.time
             FROM chats c LEFT JOIN names n ON n.jid = c.jid
             LEFT JOIN messages l ON l.chat = c.jid AND l.id = (SELECT id FROM messages m WHERE m.chat = c.jid ORDER BY time DESC, place DESC, id DESC LIMIT 1)
             WHERE c.jid != 'status@broadcast' AND (l.id IS NOT NULL OR c.time > 0 OR c.parent IS NOT NULL OR c.community OR c.archived)
             ORDER BY c.pinned DESC, c.time DESC"),
        )?;
        query
            .query_map([], |r| {
                let jid: String = r.get(0)?;
                let group = jid.ends_with("@g.us");
                let name: Option<String> = r.get(1)?;
                let last: Option<String> = r.get(4)?;
                Ok(Chat {
                    name: name.unwrap_or_else(|| if group { "Group".into() } else { number(&jid) }),
                    group,
                    unread: r.get(2)?,
                    time: r.get(3)?,
                    last: last.unwrap_or_default().chars().take(120).collect::<String>().replace('\n', " "),
                    mine: r.get(5)?,
                    archived: r.get(6)?,
                    pinned: r.get(7)?,
                    parent: r.get(8)?,
                    community: r.get(9)?,
                    announce: r.get(10)?,
                    muted: r.get(11)?,
                    marked: r.get(12)?,
                    favorite: r.get(13)?,
                    settled: r.get(14)?,
                    blocked: false,
                    jid,
                })
            })?
            .collect()
    }

    /// The newest `limit` messages, oldest first.
    pub fn messages(&self, chat: &str, limit: u32) -> Result<Vec<Message>> {
        self.list(chat, None, 0, limit, false, 0)
    }

    /// Messages from others since a time that probably matter to me, oldest first.
    pub fn catch_up(&self, chat: &str, since: i64, limit: u32) -> Result<Vec<Message>> {
        self.list(chat, None, since - 1, limit, true, 0)
    }

    /// One person's status updates from the last 24 hours, oldest first.
    pub fn status_of(&self, jid: &str, now: i64) -> Result<Vec<Message>> {
        self.list(STATUS, Some(jid), now - 86_400, 200, false, 0)
    }

    fn list(&self, chat: &str, sender: Option<&str>, after: i64, limit: u32, matters: bool, skip: u32) -> Result<Vec<Message>> {
        let mut query = self.0.prepare(
            &format!("SELECT m.id, m.sender, m.mine, m.text, m.quote, m.time, m.status, {NAME}, m.kind, m.starred, m.pinned > unixepoch()
             FROM messages m LEFT JOIN names n ON n.jid = m.sender
             WHERE m.chat = ?1 AND (?3 IS NULL OR CASE WHEN m.mine THEN m.chat ELSE m.sender END = ?3) AND m.time > ?4
               AND (NOT ?5 OR (NOT m.mine AND (m.to_me OR linked(m.text) OR m.text LIKE '📄 %' OR m.text LIKE '📊 %'
                 OR (SELECT count(*) FROM reactions r WHERE r.chat = m.chat AND r.id = m.id AND r.emoji != '') >= 3)))
             ORDER BY m.time DESC, m.place DESC, m.id DESC LIMIT ?2 OFFSET ?6"),
        )?;
        let mut rows: Vec<Message> = query
            .query_map(params![chat, limit, sender, after, matters, skip], |r| {
                let jid: String = r.get(1)?;
                let name: Option<String> = r.get(7)?;
                let mine = r.get(2)?;
                Ok(Message {
                    id: r.get(0)?,
                    sender: if mine { String::new() } else { name.unwrap_or_else(|| number(&jid)) },
                    mine,
                    text: r.get(3)?,
                    quote: r.get(4)?,
                    time: r.get(5)?,
                    status: r.get(6)?,
                    kind: kind(r.get(8)?),
                    media: None,
                    starred: r.get(9)?,
                    pinned: r.get(10)?,
                    reactions: Vec::new(),
                    to_me: false,
                })
            })?
            .collect::<Result<_>>()?;
        rows.reverse();
        let mut query = self.0.prepare(
            &format!("SELECT r.id, r.sender, {NAME}, r.emoji, r.time FROM reactions r LEFT JOIN names n ON n.jid = r.sender
             WHERE r.chat = ?1 AND r.emoji != '' ORDER BY r.time"),
        )?;
        let mut given: HashMap<String, Vec<Reaction>> = HashMap::new();
        let mut found = query.query([chat])?;
        while let Some(r) = found.next()? {
            let jid: String = r.get(1)?;
            let sender = if jid.is_empty() { jid } else { r.get::<_, Option<String>>(2)?.unwrap_or_else(|| number(&jid)) };
            given.entry(r.get(0)?).or_default().push(Reaction { sender, emoji: r.get(3)?, time: r.get(4)? });
        }
        for m in &mut rows {
            m.reactions = given.remove(&m.id).unwrap_or_default();
        }
        Ok(rows)
    }
}

/// A readable stand-in for someone without a name.
pub fn number(jid: &str) -> String {
    match jid.split_once('@') {
        Some((user, "s.whatsapp.net")) => format!("+{user}"),
        _ => "Unknown contact".into(),
    }
}

/// Made-up chats for `--demo`, so the window can be checked without an account.
pub fn fill_demo(store: &Store) -> Result<()> {
    let lines = [
        "Dinner at seven? 🍜",
        "On my way 🚲",
        "The parcel arrived this morning, I left it next to the door so it stays dry.",
        "Thank you! ❤️👍",
        "Sampai jumpa besok 😄",
    ];
    let people = [("100", "Rina"), ("101", "Andi"), ("102", "Sari")];
    let now = jiff::Timestamp::now().as_second();
    store.together(|s| {
        for (user, name) in people {
            s.set_name(&format!("{user}@s.whatsapp.net"), name, NameSource::Contact)?;
        }
        let chats = [("1@g.us", Some("Family group"), 1000, 3), ("101@s.whatsapp.net", None, 12, 0), ("2@g.us", Some("Work"), 40, 0), ("102@s.whatsapp.net", None, 13, 1)];
        for (c, (jid, name, count, unread)) in chats.into_iter().enumerate() {
            for i in 0..count {
                let mine = i % 3 == 1;
                let sender = if jid.ends_with("@g.us") { format!("{}@s.whatsapp.net", people[i % 3].0) } else { jid.into() };
                s.add(jid, &Message {
                    id: i.to_string(),
                    sender,
                    mine,
                    text: if jid == "1@g.us" && i == 997 { "GIF".into() } else { lines[i % lines.len()].into() },
                    quote: (i % 9 == 4).then(|| lines[0].into()),
                    time: now - (count - i) as i64 * 700 - c as i64 * 9000,
                    status: if jid == "102@s.whatsapp.net" { [READ, DELIVERED, SENT, SENDING][i / 3 % 4] } else if i % 2 == 0 { READ } else { DELIVERED },
                    kind: if jid == "1@g.us" && i == 998 { Kind::Sticker } else if jid == "1@g.us" && i == 997 { Kind::Video } else if jid == "1@g.us" && i > 994 && i % 2 == 0 { Kind::Photo } else { Kind::Text },
                    media: (jid == "1@g.us" && i == 998).then(|| vec![0]),
                    ..Default::default()
                }, false)?;
            }
            s.set_chat(jid, name, Some(unread))?;
        }
        // A list as long as a real one, or slowness would not show here.
        for i in 0..250 {
            let jid = format!("{}@s.whatsapp.net", 5000 + i);
            s.set_name(&jid, &format!("Person {i}"), NameSource::Contact)?;
            s.add(&jid, &Message { id: "p".into(), sender: jid.clone(), text: lines[i % lines.len()].into(), time: now - 90_000 - i as i64 * 4000, status: SENT, ..Default::default() }, i % 5 == 0)?;
        }
        s.arrange("101@s.whatsapp.net", None, Some(true))?;
        s.arrange("102@s.whatsapp.net", Some(true), None)?;
        s.set_group("9@g.us", Some("Neighborhood"), None, true, false)?;
        s.set_group("1@g.us", None, Some("9@g.us"), false, false)?;
        s.set_group("2@g.us", None, Some("9@g.us"), false, false)?;
        for (id, who, emoji) in [("9", "101@s.whatsapp.net", "❤️"), ("9", "", "👍"), ("10", "", "😂")] {
            s.react("101@s.whatsapp.net", id, &Reaction { sender: who.into(), emoji: emoji.into(), time: now })?;
        }
        s.receipt("101@s.whatsapp.net", "10", "101@s.whatsapp.net", true, now - 600)?;
        s.star("101@s.whatsapp.net", "10", true)?;
        s.pin("101@s.whatsapp.net", "8", i64::MAX)?;
        s.mute("3@g.us", i64::MAX)?;
        for i in 0..14 {
            s.keep_sticker(&format!("demo{i}"), &[0], now - i, if i % 3 == 0 { "Cats 😂" } else { "" })?;
        }
        s.favor("demo2", true, &[0])?;
        s.set_favorites(&[("101@s.whatsapp.net".into(), "101@s.whatsapp.net".into())])?;
        s.set_list("1", Some("Office"))?;
        s.set_list("2", Some("Neighbors"))?;
        s.put_in_list("1", "2@g.us", true)?;
        s.mark_unread("5001@s.whatsapp.net", true)?;
        s.set_group("3@g.us", Some("Announcements"), Some("9@g.us"), false, true)?;
        for (i, (user, _)) in people.iter().enumerate() {
            let sender = format!("{user}@s.whatsapp.net");
            let blend = image::RgbImage::from_fn(60, 100, |x, y| image::Rgb([60 + x as u8 * 3, 120, 40 + y as u8 * 2]));
            let mut png = Vec::new();
            let _ = blend.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png);
            let media = (i < 2).then(|| crate::wa::demo_photo(png));
            let (kind, text) = [(Kind::Photo, "📷 Photo: Bali"), (Kind::Video, "🎬 Video"), (Kind::Text, lines[2])][i.min(2)];
            s.add(STATUS, &Message { id: format!("s{i}"), sender, text: text.into(), time: now - 3000 * (i as i64 + 1), status: SENT, kind, media, ..Default::default() }, false)?;
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> (Store, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("waless-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        (Store::open(&dir).unwrap(), dir)
    }

    fn msg(id: &str, mine: bool, time: i64) -> Message {
        Message { id: id.into(), sender: "7@s.whatsapp.net".into(), mine, text: id.into(), time, ..Default::default() }
    }

    #[test]
    fn repeated_messages_count_once_and_reading_clears() {
        let (s, _) = temp("repeat");
        let chat = "7@s.whatsapp.net";
        assert!(s.add(chat, &msg("a", false, 1), true).unwrap());
        assert!(!s.add(chat, &msg("a", false, 1), true).unwrap());
        assert!(s.add(chat, &msg("b", false, 2), true).unwrap());
        assert_eq!(s.chats().unwrap()[0].unread, 2);
        assert_eq!(s.chats().unwrap()[0].last, "b");
        s.read(chat).unwrap();
        s.read(chat).unwrap();
        assert_eq!((s.chats().unwrap()[0].unread, s.owed(None).unwrap().len()), (0, 2));
        s.told(chat, &["a".into()]).unwrap();
        assert_eq!(s.owed(Some(chat)).unwrap(), [(chat.into(), "7@s.whatsapp.net".into(), "b".into())]);
        let newest = s.messages(chat, 1).unwrap();
        assert_eq!((newest.len(), newest[0].id.as_str()), (1, "b"));
    }

    #[test]
    fn messages_of_one_second_keep_the_order_they_came_in() {
        let (s, _) = temp("second");
        for id in ["m", "z", "a"] {
            s.add("7@s.whatsapp.net", &msg(id, false, 5), false).unwrap();
        }
        assert_eq!(s.messages("7@s.whatsapp.net", 9).unwrap().iter().map(|m| m.id.as_str()).collect::<String>(), "mza");
        assert_eq!((s.chats().unwrap()[0].last.as_str(), s.outline("7@s.whatsapp.net").unwrap()[0].id.as_str()), ("a", "a"));
    }

    #[test]
    fn catching_up_shows_only_what_matters() {
        let (s, _) = temp("catch");
        let c = "1@g.us";
        let say = |id: &str, text: &str, to_me, time| s.add(c, &Message { text: text.into(), to_me, ..msg(id, false, time) }, true).unwrap();
        say("old", "https://a.example", false, 1);
        say("chat", "haha", false, 2);
        say("me", "@Me look", true, 3);
        say("link", "see https://a.example", false, 4);
        say("file", "📄 a.pdf", false, 5);
        say("loved", "news", false, 6);
        for who in ["a", "b", "c"] {
            s.react(c, "loved", &Reaction { sender: who.into(), emoji: "👍".into(), time: 7 }).unwrap();
        }
        s.add(c, &Message { text: "https://mine.example".into(), ..msg("mine", true, 8) }, false).unwrap();
        let since = s.unread_since(c, 5);
        assert_eq!(since, 2);
        let ids: Vec<_> = s.catch_up(c, since, 50).unwrap().into_iter().map(|m| m.id).collect();
        assert_eq!(ids, ["me", "link", "file", "loved"]);
    }

    #[test]
    fn a_chat_is_settled_until_the_next_message() {
        let (s, _) = temp("settled");
        let c = "7@s.whatsapp.net";
        s.add(c, &msg("a", false, 5), true).unwrap();
        assert!(!s.chats().unwrap()[0].settled);
        s.settle(c, true).unwrap();
        assert!(s.chats().unwrap()[0].settled);
        s.add(c, &msg("b", false, 6), true).unwrap();
        assert!(!s.chats().unwrap()[0].settled);
    }

    #[test]
    fn a_huge_unread_count_sends_few_receipts() {
        let (s, _) = temp("huge");
        s.together(|s| (0..500).try_for_each(|i| s.add("1@g.us", &msg(&i.to_string(), false, i), true).map(drop))).unwrap();
        s.read("1@g.us").unwrap();
        let owed = s.owed(None).unwrap();
        assert_eq!((owed.len(), owed.iter().filter(|o| o.2.is_empty()).count()), (RECEIPTS as usize + 1, 1));
        assert!(owed.iter().any(|o| o.2 == "499") && !owed.iter().any(|o| o.2 == "0"), "the newest ones");
    }

    #[test]
    fn another_account_starts_empty_and_the_old_chats_are_kept_aside() {
        let (s, dir) = temp("accounts");
        let old = || std::fs::read_dir(&dir).unwrap().flatten().map(|f| f.path()).filter(|f| f.file_name().unwrap().to_string_lossy().starts_with("chats-old-")).collect::<Vec<_>>();
        s.add("7@s.whatsapp.net", &msg("a", false, 1), true).unwrap();
        s.set_linked(true).unwrap();
        s.belongs_to("1", &dir).unwrap();
        s.set_linked(false).unwrap();
        s.set_linked(true).unwrap();
        s.belongs_to("1", &dir).unwrap();
        assert_eq!((s.chats().unwrap().len(), old().len()), (1, 0), "the same number again");
        s.belongs_to("2", &dir).unwrap();
        assert!(s.chats().unwrap().is_empty() && s.linked());
        let kept: i64 = Connection::open(&old()[0]).unwrap().query_row("SELECT count(*) FROM messages", [], |r| r.get(0)).unwrap();
        assert_eq!(kept, 1);
        s.belongs_to("2", &dir).unwrap();
        assert_eq!(old().len(), 1);
    }

    #[test]
    fn status_only_moves_forward_and_unsent_becomes_failed() {
        let (s, _) = temp("status");
        s.add("c", &msg("a", true, 1), false).unwrap();
        s.add("c", &msg("b", true, 2), false).unwrap();
        s.raise_status("c", "a", READ).unwrap();
        s.raise_status("c", "a", DELIVERED).unwrap();
        s.fail_unsent().unwrap();
        let statuses: Vec<_> = s.messages("c", 9).unwrap().iter().map(|m| m.status).collect();
        assert_eq!(statuses, [READ, FAILED]);
        assert!(s.swap_status("c", "b", FAILED, SENDING).unwrap());
        assert!(!s.swap_status("c", "b", FAILED, SENDING).unwrap());
    }

    #[test]
    fn archive_pin_status_and_communities() {
        let (s, dir) = temp("arrange");
        s.add("7@s.whatsapp.net", &msg("a", false, 5), false).unwrap();
        s.add("8@s.whatsapp.net", &msg("a", false, 9), false).unwrap();
        s.arrange("7@s.whatsapp.net", None, Some(true)).unwrap();
        s.arrange("7@s.whatsapp.net", Some(true), None).unwrap();
        let chats = s.chats().unwrap();
        assert!(chats[0].pinned && chats[0].archived && chats[0].jid.starts_with('7'));
        s.set_group("1@g.us", Some("Club"), Some("2@g.us"), false, false).unwrap();
        assert_eq!(s.chats().unwrap().iter().find(|c| c.name == "Club").unwrap().parent.as_deref(), Some("2@g.us"));

        s.add(STATUS, &msg("old", false, 100), false).unwrap();
        s.add(STATUS, &msg("new", false, 90_000), false).unwrap();
        assert_eq!(s.posters(90_001).unwrap()[0].count, 1);
        assert_eq!(s.status_of("7@s.whatsapp.net", 90_001).unwrap()[0].id, "new");
        assert_eq!(s.posters(90_001).unwrap()[0].unseen, 1);
        s.see_status("7@s.whatsapp.net").unwrap();
        assert_eq!(s.posters(90_001).unwrap()[0].unseen, 0);
        // Mine come from my phone and from history under different senders, but are one row.
        s.add(STATUS, &msg("m1", true, 90_000), false).unwrap();
        s.add(STATUS, &Message { sender: STATUS.into(), ..msg("m2", true, 90_001) }, false).unwrap();
        let posters = s.posters(90_002).unwrap();
        assert_eq!((posters.len(), posters[0].name.as_str(), posters[0].count), (2, "My status", 2));
        assert_eq!(s.status_of(STATUS, 90_002).unwrap().len(), 2);
        assert_eq!(s.status_of("7@s.whatsapp.net", 90_002).unwrap().len(), 1);
        assert!(s.chats().unwrap().iter().all(|c| c.jid != STATUS));
        drop(s);
        // Opening again must not repeat the upgrade.
        assert_eq!(Store::open(&dir).unwrap().chats().unwrap().len(), 3);
    }

    #[test]
    fn archived_chats_show_without_messages_and_marks_end_with_the_link() {
        let (s, _) = temp("marks");
        s.set_chat("1@g.us", Some("Quiet"), None).unwrap();
        assert!(s.chats().unwrap().is_empty());
        s.arrange("1@g.us", Some(true), None).unwrap();
        assert_eq!(s.chats().unwrap()[0].name, "Quiet");
        s.set_linked(true).unwrap();
        s.mark("arranged").unwrap();
        assert!(s.linked() && s.has("arranged"));
        s.set_linked(false).unwrap();
        assert!(!s.linked() && !s.has("arranged"));
    }

    #[test]
    fn notifications_skip_muted_and_archived_chats() {
        let (s, _) = temp("mute");
        s.set_chat("1@g.us", Some("Club"), None).unwrap();
        assert_eq!(s.announces("1@g.us", 50).as_deref(), Some("Club"));
        s.mute("1@g.us", 100).unwrap();
        assert_eq!(s.announces("1@g.us", 50), None);
        assert!(s.announces("1@g.us", 101).is_some());
        s.arrange("1@g.us", Some(true), None).unwrap();
        assert_eq!(s.announces("1@g.us", 101), None);
    }

    #[test]
    fn logging_out_forgets_who_is_a_contact() {
        let (s, _) = temp("contacts");
        s.set_name("7@s.whatsapp.net", "Andi", NameSource::Contact).unwrap();
        s.set_name("8@s.whatsapp.net", "Rina", NameSource::Profile).unwrap();
        assert_eq!(s.all_contacts().unwrap(), ["7@s.whatsapp.net"]);
        s.not_contact(None).unwrap();
        assert!(s.all_contacts().unwrap().is_empty());
        assert_eq!(s.name("7@s.whatsapp.net").as_deref(), Some("~Andi"));
    }

    #[test]
    fn older_messages_gain_their_picture() {
        let (s, _) = temp("media");
        s.add("c", &msg("a", false, 1), true).unwrap();
        let sticker = Message { kind: Kind::Sticker, media: Some(vec![1, 2]), ..msg("a", false, 1) };
        assert!(!s.add("c", &sticker, true).unwrap());
        assert_eq!(s.messages("c", 5).unwrap()[0].kind, Kind::Sticker);
        assert_eq!(s.media("c", "a"), Some(vec![1, 2]));
        assert_eq!(s.sticker_messages().unwrap(), [(vec![1, 2], 1)]);
        // My own messages come from the phone and from here under different senders.
        let lost = Message { text: "📷 Photo (open on your phone)".into(), ..msg("b", true, 2) };
        s.add("c", &lost, false).unwrap();
        assert_eq!(s.outline("c").unwrap().iter().map(|m| m.lost).collect::<Vec<_>>(), [true, false]);
        s.add("c", &Message { sender: "8@s.whatsapp.net".into(), kind: Kind::Photo, media: Some(vec![3]), ..msg("b", true, 2) }, false).unwrap();
        assert!(!s.outline("c").unwrap()[0].lost);
        assert_eq!(s.chats().unwrap()[0].unread, 1);
    }

    #[test]
    fn stickers_keep_their_tags_and_favorites_until_logout() {
        let (s, _) = temp("stickers");
        s.keep_sticker("x", &[1], 5, "😂").unwrap();
        s.keep_sticker("x", &[2], 9, "").unwrap();
        s.tag_sticker("x", "Cats").unwrap();
        s.tag_sticker("x", "Cats").unwrap();
        s.favor("x", true, &[3]).unwrap();
        s.favor("y", true, &[4]).unwrap();
        assert_eq!(s.stickers().unwrap()[0], Sticker { hash: "x".into(), favorite: true, used: 9, tags: "😂 Cats".into() });
        assert_eq!((s.sticker("x"), s.sticker("y")), (Some(vec![2]), Some(vec![4])));
        s.favor("y", false, &[]).unwrap();
        assert_eq!(s.stickers().unwrap().len(), 1);
        s.set_linked(false).unwrap();
        assert!(s.stickers().unwrap().is_empty());
    }

    #[test]
    fn menu_actions_change_only_their_chat() {
        let (s, _) = temp("menu");
        let (a, b) = ("7@s.whatsapp.net", "8@s.whatsapp.net");
        for chat in [a, b] {
            s.add(chat, &msg("m", false, 5), true).unwrap();
        }
        let chat = |jid: &str| s.chats().unwrap().into_iter().find(|c| c.jid == jid);
        s.read(a).unwrap();
        s.mark_unread(a, true).unwrap();
        assert!(chat(a).unwrap().marked && !chat(b).unwrap().marked);
        s.read(a).unwrap();
        assert!(!chat(a).unwrap().marked);

        s.set_favorites(&[("x@lid".into(), a.into())]).unwrap();
        assert!(chat(a).unwrap().favorite && !chat(b).unwrap().favorite);
        s.set_list("1", Some("Office")).unwrap();
        s.set_list("2", Some("Empty")).unwrap();
        s.put_in_list("1", a, true).unwrap();
        let lists = s.lists().unwrap();
        assert_eq!((lists.len(), lists[0].chats.len(), lists[1].chats.contains(a)), (2, 0, true));
        s.set_list("1", None).unwrap();
        assert_eq!(s.lists().unwrap().len(), 1);

        s.add(a, &msg("late", false, 6), true).unwrap();
        s.clear(a, true, true, 5).unwrap();
        assert_eq!((chat(a).unwrap().unread, s.messages(a, 9).unwrap()[0].id.as_str()), (1, "late"), "one that arrives meanwhile stays");
        s.clear(a, false, false, 6).unwrap();
        assert_eq!((chat(a).unwrap().last.as_str(), s.messages(a, 9).unwrap().len()), ("", 0));
        s.clear(a, true, true, 6).unwrap();
        assert!(chat(a).is_none());
        assert_eq!((chat(b).unwrap().unread, s.messages(b, 9).unwrap().len()), (1, 1));
    }

    #[test]
    fn reminders_notes_and_themes_are_kept() {
        let (s, _) = temp("extras");
        let c = "7@s.whatsapp.net";
        s.add(c, &msg("a", false, 5), true).unwrap();
        s.add(c, &msg("b", false, 6), true).unwrap();
        s.remind(c, "b", Some(200)).unwrap();
        s.remind(c, "a", Some(100)).unwrap();
        s.reminded(c, "a").unwrap();
        assert_eq!(s.reminders().unwrap().iter().map(|r| (r.id.as_str(), r.due, r.told)).collect::<Vec<_>>(), [("a", 100, true), ("b", 200, false)]);
        s.remind(c, "a", Some(300)).unwrap();
        assert!(!s.reminders().unwrap().iter().any(|r| r.told), "a new time is announced again");
        s.remind(c, "a", None).unwrap();
        s.clear(c, false, true, 9).unwrap();
        assert!(s.reminders().unwrap().is_empty());
        s.set_note(c, "owes me 50k").unwrap();
        s.set_theme(c, Some("Forest")).unwrap();
        s.set_theme("", Some("Light")).unwrap();
        assert_eq!((s.extras(c), s.extras(""), s.extras("x")), (("owes me 50k".into(), Some("Forest".into())), (String::new(), Some("Light".into())), (String::new(), None)));
    }

    #[test]
    fn a_group_message_is_read_when_everyone_read_it() {
        let (s, _) = temp("ticks");
        let status = |chat: &str| s.messages(chat, 9).unwrap()[0].status;
        let mine = Message { id: "m".into(), mine: true, text: "x".into(), time: 5, status: SENT, ..Default::default() };
        s.add("1@g.us", &mine, false).unwrap();
        s.add("7@s.whatsapp.net", &mine, false).unwrap();
        let receipt = |chat: &str, who: &str, read| {
            s.receipt(chat, "m", who, read, 9).unwrap();
            s.arrive(chat, "m", if read { READ } else { DELIVERED }).unwrap();
            status(chat)
        };
        assert_eq!(receipt("1@g.us", "a", true), SENT, "the size of the group is not known yet");
        s.set_size("1@g.us", 3).unwrap();
        assert_eq!((receipt("1@g.us", "a", true), receipt("1@g.us", "b", false), receipt("1@g.us", "b", true)), (SENT, DELIVERED, READ));
        assert_eq!((receipt("7@s.whatsapp.net", "7", false), receipt("7@s.whatsapp.net", "7", true)), (DELIVERED, READ));
    }

    #[test]
    fn finds_files_counts_and_goes_back_to_a_message() {
        let (s, _) = temp("find");
        let c = "7@s.whatsapp.net";
        s.set_name(c, "Andi", NameSource::Contact).unwrap();
        for i in 0..200 {
            s.add(c, &Message { id: format!("{i:03}"), mine: i % 2 == 0, text: if i % 2 == 0 { "ok 👍🏽❤️".into() } else { "yes 😂".into() }, sender: c.into(), time: 86_400 * 10 + i, ..Default::default() }, false).unwrap();
        }
        s.add(c, &Message { id: "f".into(), sender: c.into(), text: "📄 Document: Invoice March.pdf".into(), kind: Kind::File, time: 86_400 * 20, ..Default::default() }, false).unwrap();
        s.add(c, &Message { id: "l".into(), sender: c.into(), text: "https://example.com".into(), time: 86_400 * 21, ..Default::default() }, false).unwrap();
        let find = |what, words: &str| s.find(what, words, 9).unwrap().into_iter().map(|f| f.id).collect::<Vec<_>>();
        assert_eq!((find(Find::Files, "invoice"), find(Find::Files, "ANDI"), find(Find::Files, "/01/1970")), (vec!["f".to_string()], vec!["f".into()], vec!["f".into()]));
        assert_eq!((find(Find::Files, "nobody").len(), find(Find::Links, ""), find(Find::Photos, "").len()), (0, vec!["l".to_string()], 0));
        s.add(c, &Message { id: "m".into(), sender: c.into(), text: "École: tokopedia.com/x".into(), time: 86_400 * 22, ..Default::default() }, false).unwrap();
        assert_eq!((find(Find::Links, "éCOLE"), find(Find::Links, "")), (vec!["m".to_string()], vec!["m".to_string(), "l".into()]));
        s.set_name("8@s.whatsapp.net", "Émile", NameSource::Contact).unwrap();
        assert_eq!(s.contacts("Émile").unwrap().len(), 1);
        for (id, first, place) in [("010", "005", 5), ("199", "194", 5), ("001", "000", 1)] {
            let around = s.around(c, id).unwrap();
            assert_eq!((around[0].id.as_str(), around[place].id.as_str()), (first, id));
            assert!(around.len() <= 50);
        }
        let stats = s.stats().unwrap();
        assert_eq!((stats.sent, stats.received, stats.people, stats.hours.iter().sum::<u32>()), (100, 103, vec![("Andi".into(), 203)], 203));
        assert_eq!(stats.emoji, [("❤️".to_string(), 100), ("👍🏽".to_string(), 100)]);
        assert_eq!(emoji("🇮🇩 x 👨‍👩‍👧 1"), ["🇮🇩", "👨‍👩‍👧"]);
    }

    #[test]
    fn clearing_can_spare_starred_messages() {
        let (s, _) = temp("starred");
        let c = "7@s.whatsapp.net";
        for id in ["a", "b"] {
            s.add(c, &msg(id, false, 5), true).unwrap();
        }
        s.star(c, "a", true).unwrap();
        s.clear(c, false, false, 9).unwrap();
        assert_eq!(s.messages(c, 9).unwrap().len(), 1);
        s.clear(c, false, true, 9).unwrap();
        assert!(s.messages(c, 9).unwrap().is_empty());
        assert!(s.chats().unwrap().iter().any(|chat| chat.jid == c), "the chat itself stays");
    }

    #[test]
    fn reactions_pins_and_deletes_stay_with_their_message() {
        let (s, _) = temp("actions");
        let c = "7@s.whatsapp.net";
        s.add(c, &Message { kind: Kind::Photo, media: Some(vec![1]), ..msg("a", false, 1) }, false).unwrap();
        s.add(c, &msg("b", true, 2), false).unwrap();
        let react = |sender: &str, emoji: &str, time| s.react(c, "a", &Reaction { sender: sender.into(), emoji: emoji.into(), time }).unwrap();
        react("", "👍", 5);
        react(c, "😂", 5);
        react("", "", 6);
        react("", "👍", 5); // late
        let list = s.messages(c, 9).unwrap();
        assert_eq!((list[0].reactions.len(), list[0].reactions[0].emoji.as_str(), list[1].reactions.len()), (1, "😂", 0));

        s.star(c, "a", true).unwrap();
        s.pin(c, "a", i64::MAX).unwrap();
        assert_eq!(s.pinned(c).unwrap().0, "a");
        assert!(s.messages(c, 9).unwrap()[0].starred);
        s.pin(c, "a", 1).unwrap(); // over
        assert!(s.pinned(c).is_none() && !s.messages(c, 9).unwrap()[0].pinned);

        s.receipt(c, "b", c, false, 10).unwrap();
        s.receipt(c, "b", c, true, 20).unwrap();
        s.receipt(c, "a", c, true, 20).unwrap(); // not mine
        assert_eq!(s.receipts(c, "b").unwrap(), [(c.to_string(), "+7".to_string(), Some(10), Some(20))]);
        assert!(s.receipts(c, "a").unwrap().is_empty());

        assert!(!s.revoke(c, "a", false, "8@s.whatsapp.net", false).unwrap());
        assert!(s.revoke(c, "a", false, c, false).unwrap());
        s.add(c, &msg("by an admin", false, 1), false).unwrap();
        assert!(s.revoke(c, "by an admin", false, "8@s.whatsapp.net", true).unwrap());
        s.delete(c, "by an admin").unwrap();
        let gone = &s.messages(c, 9).unwrap()[0];
        assert_eq!((gone.text.as_str(), gone.kind, gone.reactions.len(), s.media(c, "a")), (DELETED, Kind::Text, 0, None));
        s.delete(c, "b").unwrap();
        assert_eq!((s.messages(c, 9).unwrap().len(), s.receipts(c, "b").unwrap().len()), (1, 0));
    }

    #[test]
    fn contact_name_beats_profile_name_and_only_the_writer_can_edit() {
        let (s, _) = temp("names");
        let chat = "7@s.whatsapp.net";
        s.add(chat, &msg("a", false, 1), false).unwrap();
        assert_eq!(s.chats().unwrap()[0].name, "+7");
        s.set_name(chat, "budi", NameSource::Profile).unwrap();
        assert_eq!((s.chats().unwrap()[0].name.as_str(), s.announces(chat, 0).as_deref()), ("+7", Some("+7")), "never saved");
        assert_eq!((s.messages(chat, 1).unwrap()[0].sender.as_str(), s.name(chat).as_deref()), ("~budi", Some("~budi")));
        s.set_name(chat, "Budi K", NameSource::Contact).unwrap();
        s.set_name(chat, "budi123", NameSource::Profile).unwrap();
        assert_eq!(s.chats().unwrap()[0].name, "Budi K");
        s.rewrite(chat, "a", false, "8@s.whatsapp.net", "forged").unwrap();
        assert_eq!(s.text(chat, "a").unwrap(), "a");
        s.rewrite(chat, "a", false, chat, "fixed").unwrap();
        assert_eq!(s.text(chat, "a").unwrap(), "fixed");
    }
}
