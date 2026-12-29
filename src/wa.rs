//! The only module that talks to WhatsApp. It runs on its own thread, writes what
//! arrives to the store, and tells the window when to look again.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::prelude::{BASE64_STANDARD, Engine};
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use futures::{Stream, StreamExt};
use whatsapp_rust::features::{CreateCommunityOptions, GroupHierarchy, MediaRetryResult, MediaReuploadRequest, SubgroupKind};
use whatsapp_rust::download::{DownloadParams, MediaType};
use whatsapp_rust::pair_code::PairCodeOptions;
use whatsapp_rust::prelude::*;
use whatsapp_rust::{AppStateResyncMode, ClearChatOptions, MediaDeletion, PinDuration, StarredMessages, StatusPrivacySetting, StatusSendOptions, WAPatchName, message_range, schemas};
use whatsapp_rust::wacore::store::DevicePropsOverride;
use whatsapp_rust::wacore::types::message::MessageSource;
use whatsapp_rust::wacore::types::presence::ReceiptType;
use whatsapp_rust::wacore_binary::jid::JidExt;

use crate::giphy::{self, Gif};
use crate::media::{File, Pic};
use crate::settings::{data_dir, enter};
use crate::store::{self, Kind, Message, NameSource, Reaction, Store};

#[derive(Debug, Clone)]
pub enum Update {
    /// The connection thread is up and takes orders here.
    Ready(UnboundedSender<Order>),
    Qr(String),
    /// The code to type on the phone, or why there is none.
    Code(Result<String, String>),
    Online,
    Offline,
    /// Stored chats or messages changed.
    Changed,
    /// A picture was fetched, or found not to exist.
    Fetched(Pic),
    /// A new message that deserves a notification.
    Notify { chat: String, title: String, body: String },
    /// Who a status would go to, or why none can be posted.
    Audience(Result<String, String>),
    /// A status was handed over, or the text says why not.
    Posted(Result<(), String>),
    /// Everyone I blocked.
    Blocked(Vec<String>),
    /// These were not sent, so they go back to the message box.
    Unsent { chat: String, text: String, files: Vec<File>, about: Option<String> },
    /// The number I asked for is on WhatsApp, and this is its chat.
    Number(String),
    /// Something I asked for did not work; the text says why.
    Notice(String),
    /// This person or group has a new profile photo, or none any more.
    NewPhoto(String),
    /// The account is no longer linked here; `confirmed` when WhatsApp knows it too.
    LoggedOut { confirmed: bool },
    /// The connection stopped for good; the text says why.
    Stopped(String),
    /// The connection thread has finished and saved its state.
    Closed,
}

#[derive(Debug, Clone)]
pub enum Act {
    /// An empty emoji takes my reaction back.
    React(String),
    Star(bool),
    /// For this many days, or nothing to unpin.
    Pin(Option<i64>),
    Delete { everyone: bool, time: i64 },
}

#[derive(Debug, Clone)]
pub enum Order {
    /// `about` is the message it answers.
    Send { chat: String, text: String, about: Option<String> },
    /// Do something with one message.
    Message { chat: String, id: String, act: Act },
    Forward { chat: String, id: String, to: String },
    Retry { chat: String, id: String },
    Read(String),
    Archive(String, bool),
    Pin(String, bool),
    /// Mute for this many seconds, 0 for always, or nothing to unmute.
    Mute(String, Option<i64>),
    /// Mark as unread.
    Unread(String),
    Favorite(String, bool),
    /// The last message of a chat needs no answer, or does after all.
    Settle(String, bool),
    /// Put a chat in one of my lists, or take it out.
    List { chat: String, list: String, on: bool },
    Block(String, bool),
    /// Remove a chat's messages, or the whole chat, on every device.
    Clear { chat: String, delete: bool },
    /// Send a sticker from my collection.
    Sticker { chat: String, hash: String },
    /// Send photos, videos, sound and documents.
    Files { chat: String, files: Vec<File>, text: String, about: Option<String> },
    /// Send someone's number.
    Contact { chat: String, name: String, jid: String },
    Poll { chat: String, question: String, answers: Vec<String>, many: bool },
    /// Send a GIF from GIPHY.
    Gif { chat: String, gif: Gif },
    /// Make a sticker from a picture file and send it.
    NewSticker { chat: String, file: PathBuf },
    /// Ask my phone again for pictures of this chat that were not kept.
    Recover(String),
    /// Look for this phone number on WhatsApp, to start a chat.
    Number(String),
    /// Create a community with this name.
    Community(String),
    Fetch(Pic),
    /// Answer a status update in the person's own chat.
    Reply { to: String, id: String, text: String },
    /// I opened this person's status updates.
    Seen(String),
    Audience,
    /// Post a status: words on a color, or a photo with the words as its caption.
    Post { text: String, color: u32, photo: Option<PathBuf> },
    /// Ask for a code to type on the phone with this number.
    Code(String),
    /// End this connection, which is not linked yet.
    Stop,
    LogOut,
}

/// Marks that archive, pins, favorites and lists were read once for this account.
const ARRANGED: &str = "arranged with lists";
/// Marks that my favorites are known, even if there are none.
const FAVORITES: &str = "favorites known";

type Problem = Box<dyn std::error::Error + Send + Sync>;

/// Every thread in it works on the files of this account.
fn runtime(account: u32) -> std::io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().on_thread_start(move || enter(account)).build()
}

/// Starts the connection. It ends when the window drops the stream's order sender.
pub fn connect(account: u32) -> impl Stream<Item = Update> + use<> {
    let (updates, stream) = unbounded();
    let (orders, inbox) = unbounded();
    let _ = updates.unbounded_send(Update::Ready(orders));
    std::thread::spawn(move || {
        enter(account);
        let done = runtime(account)
            .map_err(Problem::from)
            .and_then(|runtime| {
                let done = runtime.block_on(run(updates.clone(), inbox));
                // Dropping it would wait for photos that are still downloading, up to 20 seconds.
                runtime.shutdown_timeout(Duration::from_secs(1));
                done
            });
        if let Err(problem) = done {
            let _ = updates.unbounded_send(Update::Stopped(format!("Could not connect: {problem}")));
        }
        let _ = updates.unbounded_send(Update::Closed);
    });
    stream
}

/// Only the digits of a phone number, if it can be one that starts with a country code.
pub fn phone_number(typed: &str) -> Result<String, &'static str> {
    let digits: String = typed.chars().filter(char::is_ascii_digit).collect();
    let digits = digits.strip_prefix("00").unwrap_or(&digits);
    if digits.starts_with('0') {
        return Err("Start with the country code instead of 0, for example 62812... instead of 0812...");
    }
    if !(7..=15).contains(&digits.len()) {
        return Err("Type the whole number, with its country code.");
    }
    Ok(digits.into())
}

fn session_files() -> [PathBuf; 3] {
    ["session.db", "session.db-wal", "session.db-shm"].map(|f| data_dir().join(f))
}

struct Shared {
    store: Mutex<Store>,
    updates: UnboundedSender<Update>,
    stop: UnboundedSender<Update>,
    /// Pictures wait here and are fetched a few at a time, to stay gentle on the server.
    pictures: UnboundedSender<Pic>,
    /// The window is about to be told of a change.
    changed: AtomicBool,
}

impl Shared {
    /// Tells the window to look again. Changes come in bursts, and one look covers them all.
    fn changed(self: &Arc<Self>) {
        if !self.changed.swap(true, Ordering::AcqRel) {
            let shared = self.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(60)).await;
                shared.changed.store(false, Ordering::Release);
                shared.tell(Update::Changed);
            });
        }
    }

    fn read<T>(&self, work: impl FnOnce(&Store) -> T) -> T {
        work(&self.store.lock().unwrap_or_else(|e| e.into_inner()))
    }

    fn tell(&self, update: Update) {
        let _ = self.updates.unbounded_send(update);
    }

    /// Runs a store change and tells the window about it, or about its failure.
    fn change<T>(self: &Arc<Self>, work: impl FnOnce(&Store) -> rusqlite::Result<T>) -> Option<T> {
        let result = work(&self.store.lock().unwrap_or_else(|e| e.into_inner()));
        match result {
            Ok(value) => {
                self.changed();
                Some(value)
            }
            Err(problem) => {
                // Carrying on would lose messages without a word.
                let _ = self.stop.unbounded_send(Update::Stopped(format!("Could not save chats: {problem}")));
                None
            }
        }
    }
}

fn linked_as() -> DevicePropsOverride {
    DevicePropsOverride::new().with_os("Waless").with_platform_type(wa::device_props::PlatformType::DESKTOP)
}

async fn run(updates: UnboundedSender<Update>, mut orders: UnboundedReceiver<Order>) -> Result<(), Problem> {
    let store = Store::open(&data_dir())?;
    store.fail_unsent()?;
    // Nobody can see a status after a day.
    empty(&store, store::STATUS, false, false, now() - 86_400)?;
    let (stop, mut stopped) = unbounded();
    let (pictures, wanted) = unbounded();
    let shared = Arc::new(Shared { store: Mutex::new(store), updates, stop, pictures, changed: AtomicBool::new(false) });
    if !shared.read(|s| s.has("stickers kept")) {
        shared.change(|s| {
            s.together(|s| {
                s.sticker_messages()?.iter().try_for_each(|(media, time)| keep_sticker(s, media, *time))?;
                s.mark("stickers kept")
            })
        });
    }

    if !shared.read(|s| s.has("gifs named")) {
        shared.change(|s| {
            s.together(|s| {
                for (chat, id, media) in s.videos()? {
                    if wa::Message::decode_from_slice(&media).is_ok_and(|m| gif(&m)) {
                        s.call_gif(&chat, &id)?;
                    }
                }
                s.mark("gifs named")
            })
        });
    }

    let session = SqliteStore::open(&session_files()[0].to_string_lossy()).await?;
    let for_events = shared.clone();
    let handle = Bot::builder()
        .with_backend(session)
        // What the phone lists under Linked devices. It is fixed at the QR scan.
        .with_device_props(linked_as())
        // In order, so an edit cannot arrive before its message. A full queue silently
        // drops messages, so it is far larger than any history sync.
        .with_event_delivery(EventDelivery::Ordered { capacity: 100_000 })
        .on_event(move |event, client| {
            let shared = for_events.clone();
            async move { on_event(&shared, &event, &client).await }
        })
        .build()
        .await?
        .spawn();
    let client = handle.client();
    let fetcher = tokio::spawn({
        let (shared, client) = (shared.clone(), client.clone());
        async move { wanted.for_each_concurrent(3, |pic| fetch(&shared, &client, pic)).await }
    });

    let end = loop {
        tokio::select! {
            order = orders.next() => match order {
                Some(Order::LogOut) => {
                    let report = client.logout().await;
                    let confirmed = matches!(report.deregistration, DeregistrationOutcome::Confirmed);
                    break Some(Update::LoggedOut { confirmed });
                }
                Some(Order::Stop) => break Some(Update::Stopped(String::new())),
                Some(order) => obey(&shared, &client, order),
                None => break None,
            },
            end = stopped.next() => break end,
        }
    };
    fetcher.abort();
    // Bounded, so a dead network cannot keep the app from closing.
    let _ = tokio::time::timeout(Duration::from_secs(4), handle.shutdown()).await;
    if let Some(Update::LoggedOut { .. }) = end {
        // Another account may be linked next, and a status must never reach this one's contacts.
        shared.change(|s| s.set_linked(false).and_then(|()| s.not_contact(None)));
        drop(client);
        // The keys are useless once unlinked, and a new link needs a clean start.
        for file in session_files() {
            // The library may need a moment to let go of them.
            for _ in 0..20 {
                if std::fs::remove_file(&file).is_ok() || !file.exists() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    }
    if let Some(end) = end {
        shared.tell(end);
    }
    Ok(())
}

fn obey(shared: &Arc<Shared>, client: &Arc<Client>, order: Order) {
    let (shared, client) = (shared.clone(), client.clone());
    match order {
        Order::Send { chat, text, about: None } => {
            queue(shared, client, chat, new_id(), None, wa::Message::text(text));
        }
        Order::Send { chat, text, about: Some(about) } => {
            tokio::spawn(async move {
                let Some((who, original, words)) = quoted(&shared, &client, &chat, &about).await else {
                    shared.tell(Update::Unsent { chat, text, files: Vec::new(), about: None });
                    return shared.tell(Update::Notice(GONE.into()));
                };
                let message = answer(&who, &about, original, &text, None);
                queue(shared, client, chat, new_id(), Some(words), message);
            });
        }
        Order::Forward { chat, id, to } => {
            let (text, original) = shared.read(|s| kept(s, &chat, &id));
            if !text.is_empty() {
                queue(shared, client, to, new_id(), None, original.prepare_for_forward());
            }
        }
        Order::Retry { chat, id } => {
            let again = shared.change(|s| {
                Ok(if s.swap_status(&chat, &id, store::FAILED, store::SENDING)? { Some((s.text(&chat, &id)?, s.media(&chat, &id))) } else { None })
            });
            if let Some(Some((text, media))) = again {
                let message = media.and_then(|m| wa::Message::decode_from_slice(&m).ok()).unwrap_or_else(|| wa::Message::text(text));
                // The same id again, so a message that did arrive is not shown twice.
                tokio::spawn(deliver(shared, client, chat, id, message));
            }
        }
        Order::Read(chat) => {
            if shared.change(|s| s.together(|s| s.read(&chat))).is_some() {
                tokio::spawn(async move { tell_read(&shared, &client, Some(&chat)).await });
            }
        }
        Order::Sticker { chat, hash } => {
            let Some(original) = shared.read(|s| s.sticker(&hash)).and_then(|m| wa::Message::decode_from_slice(&m).ok()) else { return };
            let mut message = wa::Message::default();
            message.sticker_message = original.get_base_message().sticker_message.clone();
            // Who sent it to me, and in reply to what, is nobody else's business.
            if let Some(sticker) = message.sticker_message.as_option_mut() {
                sticker.context_info = Default::default();
            }
            queue(shared, client, chat, new_id(), None, message);
        }
        Order::Files { chat, files, text, about } => {
            tokio::spawn(async move {
                shared.tell(Update::Notice("Sending...".into()));
                let sent = send_files(&shared, &client, chat, files, text, about).await;
                shared.tell(Update::Notice(sent.err().unwrap_or_default().into()));
            });
        }
        Order::Contact { chat, name, jid } => {
            queue(shared, client, chat, new_id(), None, contact_card(&name, &jid));
        }
        Order::Poll { chat, question, answers, many } => {
            queue(shared, client, chat, new_id(), None, poll(question, answers, many));
        }
        Order::Gif { chat, gif } => {
            tokio::spawn(async move {
                if let Err(why) = send_gif(&shared, &client, chat, gif).await {
                    shared.tell(Update::Notice(why.into()));
                }
            });
        }
        Order::NewSticker { chat, file } => {
            tokio::spawn(async move {
                if let Err(why) = new_sticker(&shared, &client, chat, file).await {
                    shared.tell(Update::Notice(why.into()));
                }
            });
        }
        Order::Recover(chat) => {
            tokio::spawn(async move {
                if recover(&shared, &client, &chat).await.is_err() {
                    shared.tell(Update::Notice("Could not ask your phone for the pictures. Try again when Waless is online.".into()));
                }
            });
        }
        Order::Community(name) => {
            tokio::spawn(async move {
                let made = async {
                    client.community().create(CreateCommunityOptions::new(name)?).await?;
                    Ok::<_, Problem>(())
                };
                match made.await {
                    Ok(()) => groups(&shared, &client).await,
                    Err(problem) => shared.tell(Update::Notice(format!("Could not create the community: {problem}"))),
                }
            });
        }
        Order::Settle(chat, on) => {
            shared.change(|s| s.settle(&chat, on));
        }
        order @ (Order::Archive(..) | Order::Pin(..) | Order::Mute(..) | Order::Unread(_) | Order::Favorite(..) | Order::List { .. } | Order::Block(..) | Order::Clear { .. } | Order::Message { .. }) => {
            tokio::spawn(async move {
                if let Err(problem) = manage(&shared, &client, order).await {
                    shared.tell(Update::Notice(format!("That did not work: {problem}")));
                }
            });
        }
        Order::Fetch(pic) => {
            let _ = shared.pictures.unbounded_send(pic);
        }
        Order::Reply { to, id: about, text } => {
            let (words, media) = shared.read(|s| (s.text(store::STATUS, &about).unwrap_or_default(), s.media(store::STATUS, &about)));
            let original = media.and_then(|m| wa::Message::decode_from_slice(&m).ok()).unwrap_or_else(|| wa::Message::text(words.clone()));
            let message = answer(&to, &about, original, &text, Some(store::STATUS));
            queue(shared, client, to, new_id(), Some(words), message);
        }
        Order::Number(number) => {
            tokio::spawn(async move {
                shared.tell(match client.contacts().is_on_whatsapp(&[Jid::pn(&number)]).await.as_deref() {
                    // WhatsApp may know them under a slightly different number than the one typed.
                    Ok([one]) if one.is_registered => Update::Number(person(&client, one.pn_jid.as_ref().unwrap_or(&one.jid)).await),
                    Ok([one]) if one.contact_error.is_none() => Update::Notice(format!("+{number} is not on WhatsApp.")),
                    _ => Update::Notice(format!("Could not look for +{number}. Try again.")),
                });
            });
        }
        Order::Seen(jid) => {
            shared.change(|s| s.see_status(&jid));
        }
        Order::Audience => {
            tokio::spawn(async move {
                let who = audience(&shared, &client).await.map(|(people, setting)| {
                    let rule = match setting {
                        StatusPrivacySetting::AllowList => "only the people you chose",
                        StatusPrivacySetting::DenyList => "your contacts, except the ones you left out",
                        _ => "your contacts",
                    };
                    format!("Goes to {rule} ({}). Change this on your phone, under Status privacy.", people.len())
                });
                shared.tell(Update::Audience(who));
            });
        }
        Order::Post { text, color, photo } => {
            tokio::spawn(async move {
                let done = post(&shared, &client, text, color, photo).await;
                shared.tell(Update::Posted(done));
            });
        }
        Order::Code(number) => {
            tokio::spawn(async move {
                // An older code would no longer work, but still keep the new one away.
                client.cancel_pair_code().await;
                // The answer, good or bad, also arrives as an event.
                let _ = client.pair_with_code(PairCodeOptions { phone_number: number, display_os: Some("Windows".into()), ..Default::default() }).await;
            });
        }
        Order::Stop | Order::LogOut => {}
    }
}

/// The chat menu. Each change is kept here only after WhatsApp accepted it.
async fn manage(shared: &Arc<Shared>, client: &Client, order: Order) -> Result<(), Problem> {
    let actions = client.chat_actions();
    match order {
        Order::Mute(chat, how) => {
            let jid = chat.parse::<Jid>()?;
            let until = match how {
                None => 0,
                Some(0) => i64::MAX,
                Some(seconds) => now() + seconds,
            };
            match how {
                None => actions.unmute_chat(&jid).await?,
                Some(0) => actions.mute_chat(&jid).await?,
                Some(_) => actions.mute_chat_until(&jid, until * 1000).await?,
            }
            shared.change(|s| s.mute(&chat, until));
        }
        Order::Archive(chat, on) => {
            let jid = chat.parse::<Jid>()?;
            if on { actions.archive_chat(&jid, None).await? } else { actions.unarchive_chat(&jid, None).await? }
            // WhatsApp unpins what it archives.
            shared.change(|s| s.arrange(&chat, Some(on), on.then_some(false)));
        }
        Order::Pin(chat, on) => {
            let jid = chat.parse::<Jid>()?;
            if on { actions.pin_chat(&jid).await? } else { actions.unpin_chat(&jid).await? }
            shared.change(|s| s.arrange(&chat, None, Some(on)));
        }
        Order::Unread(chat) => {
            actions.mark_chat_as_read(&chat.parse()?, false, None).await?;
            shared.change(|s| s.mark_unread(&chat, true));
        }
        Order::Favorite(chat, on) => {
            // WhatsApp stores the whole list at once, so writing without knowing it would erase it.
            if !shared.read(|s| s.has(FAVORITES)) {
                return Err("your favorites have not arrived from WhatsApp yet. Restart Waless and try again.".into());
            }
            let mut all = shared.read(|s| s.favorites())?;
            all.retain(|(_, jid)| *jid != chat);
            if on {
                all.push((chat.clone(), chat));
            }
            let mut value = wa::SyncActionValue::default();
            value.timestamp = Some(now() * 1000);
            value.favorites_action.get_or_insert_default().favorites = all
                .iter()
                .map(|(id, _)| {
                    let mut favorite = wa::sync_action_value::favorites_action::Favorite::default();
                    favorite.id = Some(id.clone());
                    favorite
                })
                .collect();
            client.send_app_state_action(&schemas::FAVORITES, &[], &value).await?;
            shared.change(|s| s.together(|s| s.set_favorites(&all)));
        }
        Order::List { chat, list, on } => {
            let jid = chat.parse::<Jid>()?;
            if on { client.labels().add_chat_label(&list, &jid).await? } else { client.labels().remove_chat_label(&list, &jid).await? }
            shared.change(|s| s.put_in_list(&list, &chat, on));
        }
        Order::Block(chat, on) => {
            let jid = chat.parse::<Jid>()?;
            if on { client.blocking().block(&jid).await? } else { client.blocking().unblock(&jid).await? }
            blocked(shared, client).await;
        }
        Order::Clear { chat, delete } => {
            let jid = chat.parse::<Jid>()?;
            // Says up to where, so a message that arrives meanwhile is kept.
            let newest = shared.read(|s| s.outline(&chat))?.into_iter().next();
            let range = match &newest {
                Some(m) => {
                    let sender = m.sender.parse::<Jid>().ok();
                    let target = MessageRef::new(&jid, MessageId::new(m.id.clone())?, sender.as_ref().filter(|_| !m.mine), m.mine)?;
                    Some(message_range(m.time, None, [(target, m.time)]))
                }
                None => None,
            };
            if delete {
                actions.delete_chat(&jid, false, range).await?;
            } else {
                let options = ClearChatOptions::default().with_starred_messages(StarredMessages::Keep).with_media(MediaDeletion::Keep);
                actions.clear_chat_with_options(&jid, options, range).await?;
            }
            shared.change(|s| empty(s, &chat, delete, delete, newest.map_or(0, |m| m.time)));
        }
        Order::Message { chat, id, act } => {
            let jid = chat.parse::<Jid>()?;
            let (sender, mine) = shared.read(|s| s.writer(&chat, &id)).ok_or("the message is gone")?;
            let sender = if mine { None } else { author(client, &jid, &sender, false).await };
            let target = MessageRef::new(&jid, MessageId::new(id.clone())?, sender.as_ref(), mine)?;
            match act {
                Act::React(emoji) => {
                    client.send_reaction(&target, &emoji).await?;
                    shared.change(|s| s.react(&chat, &id, &Reaction { emoji, time: now(), ..Default::default() }));
                }
                Act::Star(on) => {
                    if on { actions.star_message(&target).await? } else { actions.unstar_message(&target).await? }
                    shared.change(|s| s.star(&chat, &id, on));
                }
                Act::Pin(days) => {
                    match days {
                        None => client.unpin_message(&target).await?,
                        Some(1) => client.pin_message(&target, PinDuration::Hours24).await?,
                        Some(7) => client.pin_message(&target, PinDuration::Days7).await?,
                        Some(_) => client.pin_message(&target, PinDuration::Days30).await?,
                    };
                    shared.change(|s| s.pin(&chat, &id, days.map_or(0, |days| now() + days * 86_400)));
                }
                Act::Delete { everyone: true, .. } => {
                    client.revoke_message(&target).await?;
                    forget_files(&chat, &id);
                    shared.change(|s| s.together(|s| s.revoke(&chat, &id, true, "", false)));
                }
                Act::Delete { everyone: false, time } => {
                    actions.delete_message_for_me(&target, false, Some(time)).await?;
                    forget_files(&chat, &id);
                    shared.change(|s| s.together(|s| s.delete(&chat, &id)));
                }
            }
        }
        _ => {}
    }
    Ok(())
}

async fn blocked(shared: &Shared, client: &Client) {
    let Ok(list) = client.blocking().get_blocklist().await else { return };
    let mut people = Vec::new();
    for entry in &list {
        people.push(person(client, &entry.jid).await);
    }
    shared.tell(Update::Blocked(people));
}

/// Removes a chat's messages up to a time, with their files.
fn empty(store: &Store, chat: &str, delete: bool, starred: bool, upto: i64) -> rusqlite::Result<()> {
    for id in store.pictured(chat, starred, upto)? {
        forget_files(chat, &id);
    }
    store.together(|s| s.clear(chat, delete, starred, upto))
}

/// Read receipts to send together: one chat, one sender in a group, and their messages.
fn receipts(owed: Vec<(String, String, String)>) -> Vec<(String, String, Vec<String>)> {
    let mut all: Vec<(String, String, Vec<String>)> = Vec::new();
    for (chat, sender, id) in owed {
        // In a direct chat there is only one sender, under one or another id.
        let sender = if chat.ends_with("@g.us") { sender } else { String::new() };
        match all.iter_mut().find(|(c, s, ids)| *c == chat && *s == sender && ids[0].is_empty() == id.is_empty()) {
            Some((_, _, ids)) => ids.push(id),
            None => all.push((chat, sender, vec![id])),
        }
    }
    all
}

/// Tells WhatsApp what I have read. What does not go through stays noted for the next connection.
async fn tell_read(shared: &Shared, client: &Client, chat: Option<&str>) {
    for (chat, sender, ids) in receipts(shared.read(|s| s.owed(chat)).unwrap_or_default()) {
        let Ok(jid) = chat.parse::<Jid>() else { continue };
        let sent = if ids[0].is_empty() {
            client.chat_actions().mark_chat_as_read(&jid, true, None).await.is_ok()
        } else {
            let list: Vec<&str> = ids.iter().map(String::as_str).collect();
            client.mark_as_read(&jid, sender.parse::<Jid>().ok().as_ref(), &list).await.is_ok()
        };
        if !sent {
            return;
        }
        let _ = shared.read(|s| s.told(&chat, &ids));
    }
}

/// Downloads one picture to disk. Failures are not remembered, so it is tried again later.
async fn fetch(shared: &Arc<Shared>, client: &Client, pic: Pic) {
    // Only a few are fetched at once, so one that hangs must not keep its place.
    let limit = if matches!(pic, Pic::Video { .. } | Pic::Loop { .. } | Pic::File { .. }) { 1800 } else { 90 };
    let bytes: Result<Option<Vec<u8>>, Problem> = tokio::time::timeout(Duration::from_secs(limit), async {
        match &pic {
            Pic::Avatar(jid) => {
                use whatsapp_rust::{ProfilePictureRequest, ProfilePictureTarget, ProfilePictureType};
                let jid = jid.parse::<Jid>()?;
                let target = if jid.is_group() { ProfilePictureTarget::Group(&jid) } else { ProfilePictureTarget::Contact(&jid) };
                let found = client.pictures().lookup(ProfilePictureRequest::new(target, ProfilePictureType::Preview)).await?.into_found();
                let Some(found) = found else { return Ok(Some(Vec::new())) };
                tokio::task::spawn_blocking(move || Ok(Some(giphy::get(&found.url).call()?.body_mut().read_to_vec()?))).await?
            }
            Pic::Sticker(hash) => {
                let stored = shared.read(|s| s.sticker(hash)).ok_or("no such sticker")?;
                let message = wa::Message::decode_from_slice(&stored)?;
                let sticker = message.sticker_message.as_option().ok_or("no such sticker")?;
                let bytes = client.download(sticker, Default::default()).await?;
                if let Some(tags) = crate::media::sticker_tags(&bytes) {
                    shared.change(|s| s.tag_sticker(hash, &tags));
                }
                Ok(Some(bytes))
            }
            Pic::Media { chat, id } => {
                let stored = shared.read(|s| s.media(chat, id));
                let message = wa::Message::decode_from_slice(&stored.ok_or("no picture in this message")?)?;
                let base = message.get_base_message();
                if let Some(sticker) = base.sticker_message.as_option() {
                    Ok(Some(client.download(sticker, Default::default()).await?))
                } else if let Some(photo) = base.image_message.as_option() {
                    if let Ok(bytes) = client.download(photo, Default::default()).await {
                        return Ok(Some(bytes));
                    }
                    let again = renewed(shared, client, chat, id, &photo.media_key, &photo.file_sha256, photo.file_length, MediaType::Image).await?;
                    Ok(Some(client.download(&again, Default::default()).await?))
                } else {
                    Err("no picture in this message".into())
                }
            }
            Pic::Gif { .. } => Err("comes from GIPHY".into()),
            Pic::Video { chat, id } | Pic::Loop { chat, id } | Pic::File { chat, id } => {
                let stored = shared.read(|s| s.media(chat, id));
                let message = wa::Message::decode_from_slice(&stored.ok_or("no file in this message")?)?;
                let base = message.get_base_message();
                let (file, key, hash, length, kind): (&dyn whatsapp_rust::download::Downloadable, _, _, _, _) = if let Some(v) = base.video_message.as_option() {
                    (v, &v.media_key, &v.file_sha256, v.file_length, MediaType::Video)
                } else if let Some(d) = base.document_message.as_option() {
                    (d, &d.media_key, &d.file_sha256, d.file_length, MediaType::Document)
                } else if let Some(a) = base.audio_message.as_option() {
                    (a, &a.media_key, &a.file_sha256, a.file_length, MediaType::Audio)
                } else {
                    return Err("no file in this message".into());
                };
                // Straight to disk: a video can be larger than all of Waless.
                let path = if matches!(pic, Pic::File { .. }) { crate::media::file_path(chat, id, ending(base).ok_or("not a kind to open")?) } else { pic.path() };
                std::fs::create_dir_all(path.parent().expect("always inside a folder"))?;
                let temp = path.with_extension("tmp");
                let done: Result<(), Problem> = async {
                    if client.download_to_writer(file, std::fs::File::create(&temp)?, Default::default()).await.is_err() {
                        let again = renewed(shared, client, chat, id, key, hash, length, kind).await?;
                        client.download_to_writer(&again, std::fs::File::create(&temp)?, Default::default()).await?;
                    }
                    Ok(())
                }
                .await;
                if let Err(e) = done {
                    let _ = std::fs::remove_file(&temp);
                    return Err(e);
                }
                crate::media::from_internet(&temp)?;
                std::fs::rename(temp, path)?;
                return Ok(None);
            }
        }
    })
    .await
    .unwrap_or_else(|late| Err(late.into()));
    if let Ok(Some(bytes)) = bytes {
        let _ = pic.store(&bytes);
    }
    shared.tell(Update::Fetched(pic));
}

/// WhatsApp deletes old files from its servers; my phone can put one back for a while.
#[allow(clippy::too_many_arguments)]
async fn renewed(
    shared: &Shared,
    client: &Client,
    chat: &str,
    id: &str,
    key: &Option<Vec<u8>>,
    hash: &Option<Vec<u8>>,
    length: Option<u64>,
    kind: MediaType,
) -> Result<DownloadParams, Problem> {
    let (key, hash) = (key.as_deref().ok_or("no key")?, hash.as_deref().ok_or("no hash")?);
    let (sender, mine) = shared.read(|s| s.writer(chat, id)).ok_or("no such message")?;
    let (chat, sender) = (chat.parse::<Jid>()?, sender.parse::<Jid>().ok());
    let target = MessageRef::new(&chat, MessageId::new(id)?, sender.as_ref().filter(|_| !mine), mine)?;
    let request = MediaReuploadRequest { target, media_key: key.try_into()? };
    match client.media_reupload().request(&request).await? {
        MediaRetryResult::Success { direct_path, .. } => Ok(DownloadParams::reupload(direct_path, key, hash, length.unwrap_or(0), kind)?),
        _ => Err("the phone no longer has this file".into()),
    }
}

/// Where to ask the phone for the 50 messages before, so that every lost picture is covered.
/// The newest message has nothing after it to ask from.
fn anchors(lost: &[bool]) -> Vec<usize> {
    let mut found = Vec::new();
    for i in (1..lost.len()).filter(|i| lost[*i]) {
        if found.last().is_none_or(|from| i > from + 50) {
            found.push(i - 1);
        }
    }
    found.truncate(4);
    found
}

/// Asks my phone again for messages whose pictures an early version did not keep.
/// The answer arrives like any other history.
async fn recover(shared: &Shared, client: &Arc<Client>, chat: &str) -> Result<(), Problem> {
    let rows = shared.read(|s| s.outline(chat))?;
    let mut jid = chat.parse::<Jid>()?;
    // Phones now file direct chats under the hidden id.
    if jid.is_pn()
        && let Ok(Some(known)) = client.get_lid_pn_entry(&jid).await
    {
        jid = format!("{}@lid", known.lid).parse()?;
    }
    if let Some(newest) = rows.first().filter(|m| m.lost) {
        let info = MessageInfo {
            source: MessageSource {
                chat: jid.clone(),
                sender: newest.sender.parse().unwrap_or_else(|_| jid.clone()),
                is_from_me: newest.mine,
                is_group: jid.is_group(),
                ..Default::default()
            },
            id: newest.id.clone().into(),
            ..Default::default()
        };
        client.retry_pdo_placeholder_resend_request(&Arc::new(info)).await?;
    }
    for i in anchors(&rows.iter().map(|m| m.lost).collect::<Vec<_>>()) {
        client.fetch_message_history(&jid, &rows[i].id, rows[i].mine, rows[i].time * 1000, 50).await?;
    }
    Ok(())
}

/// Adds the sticker in a stored message to my collection, if Waless can show it.
fn keep_sticker(store: &Store, media: &[u8], time: i64) -> rusqlite::Result<()> {
    let Ok(message) = wa::Message::decode_from_slice(media) else { return Ok(()) };
    let Some(sticker) = message.sticker_message.as_option().filter(|s| s.is_lottie != Some(true)) else { return Ok(()) };
    let Some(hash) = &sticker.file_sha256 else { return Ok(()) };
    let tags = [&sticker.emojis, &sticker.accessibility_label].into_iter().flatten().cloned().collect::<Vec<_>>().join(" ");
    store.keep_sticker(&BASE64_STANDARD.encode(hash), media, time, &tags)
}

/// A sticker message from the bare file details the phone shares about favorites and recent ones.
#[allow(clippy::too_many_arguments)]
fn sticker_file(
    hash: Option<Vec<u8>>,
    enc_hash: &Option<Vec<u8>>,
    key: &Option<Vec<u8>>,
    path: &Option<String>,
    url: &Option<String>,
    mimetype: &Option<String>,
    length: Option<u64>,
    size: (Option<u32>, Option<u32>),
) -> Vec<u8> {
    let mut message = wa::Message::default();
    let sticker = message.sticker_message.get_or_insert_default();
    sticker.file_sha256 = hash;
    sticker.file_enc_sha256 = enc_hash.clone();
    sticker.media_key = key.clone();
    sticker.direct_path = path.clone();
    sticker.url = url.clone();
    sticker.mimetype = mimetype.clone();
    sticker.file_length = length;
    (sticker.width, sticker.height) = size;
    message.encode_to_vec()
}

/// Keeps a message of mine and starts sending it. The handle ends when it was sent, or failed.
fn queue(shared: Arc<Shared>, client: Arc<Client>, chat: String, id: String, quote: Option<String>, message: wa::Message) -> Option<tokio::task::JoinHandle<()>> {
    let kind = picture(&message).0;
    let media = message.encode_to_vec();
    let row = Message {
        id: id.clone(),
        sender: if chat == store::STATUS { chat.clone() } else { String::new() },
        mine: true,
        text: describe(&message).unwrap_or_default(),
        quote,
        time: now(),
        status: store::SENDING,
        kind,
        media: Some(media.clone()),
        ..Default::default()
    };
    shared.change(|s| {
        if kind == Kind::Sticker {
            keep_sticker(s, &media, row.time)?;
        }
        s.add(&chat, &row, false)
    })?;
    Some(tokio::spawn(deliver(shared, client, chat, id, message)))
}

const GONE: &str = "The message you answered is gone. Send again to send it without the answer.";

/// What a reply needs from the message it answers: who wrote it, the message, and the words to show.
async fn quoted(shared: &Shared, client: &Client, chat: &str, about: &str) -> Option<(String, wa::Message, String)> {
    let (sender, mine) = shared.read(|s| s.writer(chat, about))?;
    let (words, original) = shared.read(|s| kept(s, chat, about));
    let who = author(client, &chat.parse().ok()?, &sender, mine).await.map_or(sender, |who| who.to_string());
    Some((who, *original.prepare_for_quote(), words.trim_end_matches(store::AWAY).chars().take(160).collect()))
}

async fn new_sticker(shared: &Arc<Shared>, client: &Arc<Client>, chat: String, file: PathBuf) -> Result<(), &'static str> {
    let unreadable = "Could not make a sticker from that file. Try a JPG, PNG or WebP picture.";
    let webp = tokio::task::spawn_blocking(move || crate::media::sticker(&std::fs::read(file).ok()?)).await.ok().flatten().ok_or(unreadable)?;
    let id = new_id();
    let _ = Pic::Media { chat: chat.clone(), id: id.clone() }.store(&webp);
    let upload = client.upload(webp.clone(), MediaType::Sticker, Default::default()).await.map_err(|_| "Could not upload the sticker. Try again.")?;
    let _ = Pic::Sticker(BASE64_STANDARD.encode(upload.file_sha256)).store(&webp);
    let mut message = wa::Message::default();
    let sticker = message.sticker_message.get_or_insert_default();
    sticker.url = Some(upload.url);
    sticker.direct_path = Some(upload.direct_path);
    sticker.media_key = Some(upload.media_key.to_vec());
    sticker.file_sha256 = Some(upload.file_sha256.to_vec());
    sticker.file_enc_sha256 = Some(upload.file_enc_sha256.to_vec());
    sticker.file_length = Some(upload.file_length);
    sticker.media_key_timestamp = Some(upload.media_key_timestamp);
    sticker.mimetype = Some("image/webp".into());
    (sticker.width, sticker.height) = (Some(512), Some(512));
    queue(shared.clone(), client.clone(), chat, id, None, message);
    Ok(())
}

/// WhatsApp sends a GIF as a silent video that repeats.
async fn send_gif(shared: &Arc<Shared>, client: &Arc<Client>, chat: String, gif: Gif) -> Result<(), &'static str> {
    let small = Pic::Gif { id: gif.id, url: gif.small };
    let video = gif.video;
    let got = tokio::task::spawn_blocking(move || {
        let thumbnail = std::fs::read(small.path()).ok().and_then(|bytes| crate::media::prepare(&bytes)).map(|p| p.thumbnail);
        Some((giphy::download(&video)?, thumbnail))
    });
    let (mp4, thumbnail) = got.await.ok().flatten().ok_or("Could not download that GIF. Try again.")?;
    let id = new_id();
    let _ = Pic::Loop { chat: chat.clone(), id: id.clone() }.store(&mp4);
    let upload = client.upload(mp4, MediaType::Video, Default::default()).await.map_err(|_| "Could not upload the GIF. Try again.")?;
    let mut options = whatsapp_rust::media::VideoOptions::default().with_gif_playback(true);
    options.jpeg_thumbnail = thumbnail;
    let mut message = whatsapp_rust::media::video_message(upload, options);
    if let Some(video) = message.video_message.as_option_mut() {
        (video.width, video.height) = (Some(gif.width), Some(gif.height));
        video.gif_attribution = Some(wa::message::video_message::Attribution::GIPHY);
    }
    queue(shared.clone(), client.clone(), chat, id, None, message);
    Ok(())
}

/// Reads which groups and communities I am in.
async fn groups(shared: &Arc<Shared>, client: &Client) {
    if let Ok(groups) = client.groups().list_participating().await {
        shared.change(|s| {
            s.together(|s| {
                groups.iter().try_for_each(|g| {
                    let (parent, announce) = match &g.hierarchy {
                        GroupHierarchy::Subgroup { parent, kind } => (Some(parent.to_string()), matches!(kind, SubgroupKind::Announcement)),
                        _ => (None, false),
                    };
                    let community = matches!(g.hierarchy, GroupHierarchy::Community);
                    s.set_group(&g.id.to_string(), g.subject.as_deref(), parent.as_deref(), community, announce)?;
                    s.set_size(&g.id.to_string(), g.participant_count.map_or(0, |n| n as usize))
                })
            })
        });
    }
    if let Ok(communities) = client.community().list_participating().await {
        shared.change(|s| s.together(|s| communities.iter().try_for_each(|g| s.set_group(&g.id.to_string(), g.subject.as_deref(), None, true, false))));
    }
}

/// A stored message as its text and as something to send. Text comes from the row, because an edit changes only that.
fn kept(store: &Store, chat: &str, id: &str) -> (String, wa::Message) {
    let text = store.text(chat, id).unwrap_or_default();
    let media = store.media(chat, id).and_then(|m| wa::Message::decode_from_slice(&m).ok()).filter(|m| picture(m).0 != Kind::Text);
    let message = media.unwrap_or_else(|| wa::Message::text(text.clone()));
    (text, message)
}

/// Who wrote a message, under the id its chat knows them by: many groups use hidden ids.
async fn author(client: &Client, chat: &Jid, sender: &str, mine: bool) -> Option<Jid> {
    let who = if mine { client.pn()?.to_non_ad() } else { sender.parse::<Jid>().ok()? };
    if chat.is_group()
        && who.is_pn()
        && client.groups().routing_info(chat).await.is_ok_and(|group| group.addressing_mode == whatsapp_rust::wacore::types::message::AddressingMode::Lid)
        && let Ok(Some(known)) = client.get_lid_pn_entry(&who).await
    {
        return format!("{}@lid", known.lid).parse().ok();
    }
    Some(who)
}

async fn is_admin(client: &Client, group: &Jid, who: &str) -> bool {
    let Ok(group) = client.groups().fetch_metadata(group).await else { return false };
    for one in group.participants.iter().filter(|p| p.is_admin()) {
        if person(client, &one.jid).await == who || one.phone_number.as_ref().is_some_and(|number| number.to_non_ad().to_string() == who) {
            return true;
        }
    }
    false
}

fn forget_files(chat: &str, id: &str) {
    let _ = std::fs::remove_file(Pic::Media { chat: chat.into(), id: id.into() }.path());
    let _ = std::fs::remove_file(Pic::Video { chat: chat.into(), id: id.into() }.path());
    let _ = std::fs::remove_file(Pic::File { chat: chat.into(), id: id.into() }.path());
}

/// A pin or unpin: the message, and until when it is pinned.
fn pinning(message: &wa::Message, time: i64) -> Option<(&str, i64)> {
    use wa::message::pin_in_chat_message::Type;
    let pin = message.get_base_message().pin_in_chat_message.as_option()?;
    let id = pin.key.as_option()?.id.as_deref()?;
    let info = message.message_context_info.as_option().or(message.get_base_message().message_context_info.as_option());
    let seconds = info.and_then(|i| i.message_add_on_duration_in_secs).unwrap_or(7 * 86_400);
    match pin.r#type? {
        Type::PinForAll => Some((id, time + seconds as i64)),
        Type::UnpinForAll => Some((id, 0)),
        _ => None,
    }
}

/// A reply that shows which message or status update it is about.
fn answer(to: &str, about: &str, original: wa::Message, text: &str, place: Option<&str>) -> wa::Message {
    let mut message = wa::Message::default();
    let body = message.extended_text_message.get_or_insert_default();
    body.text = Some(text.into());
    let context = body.context_info.get_or_insert_default();
    context.stanza_id = Some(about.into());
    context.participant = Some(to.into());
    context.remote_jid = place.map(Into::into);
    *context.quoted_message.get_or_insert_default() = original;
    message
}

/// A photo message with only a preview, for `--demo`.
pub fn demo_photo(thumbnail: Vec<u8>) -> Vec<u8> {
    let mut message = wa::Message::default();
    message.image_message.get_or_insert_default().jpeg_thumbnail = Some(thumbnail);
    message.encode_to_vec()
}

/// The small preview that comes with a photo or video.
pub fn thumbnail(media: &[u8]) -> Option<Vec<u8>> {
    let message = wa::Message::decode_from_slice(media).ok()?;
    let photo = message.image_message.as_option().and_then(|i| i.jpeg_thumbnail.clone());
    photo.or_else(|| message.video_message.as_option()?.jpeg_thumbnail.clone()).map(Into::into)
}

/// Who may see my status, by the setting on my phone. Anything unclear is an error, never a guess.
async fn audience(shared: &Shared, client: &Client) -> Result<(Vec<Jid>, StatusPrivacySetting), String> {
    let setting = client.status().audience().ok_or(
        "Waless has not received your status privacy setting yet. On your phone, open WhatsApp's Status privacy, choose who can see it, then try again.",
    )?;
    let mut listed = Vec::new();
    for jid in &setting.user_jid {
        listed.push(person_text(client, jid).await.ok_or("Your phone's status privacy list has an entry Waless cannot read.")?);
    }
    let mut contacts = shared.store.lock().unwrap_or_else(|e| e.into_inner()).all_contacts().map_err(|e| e.to_string())?;
    if let Some(me) = client.pn() {
        contacts.retain(|c| *c != me.to_non_ad().to_string());
    }
    let mut blocked = Vec::new();
    for entry in client.blocking().get_blocklist().await.map_err(|_| "Could not check your blocked contacts. Try again.")? {
        blocked.push(person(client, &entry.jid).await);
    }
    let (people, privacy) = choose(&setting, listed, contacts, &blocked)?;
    let people: Vec<Jid> = people.iter().filter_map(|p| p.parse().ok()).collect();
    Ok((people, privacy))
}

/// The rule itself, apart from the network. `listed` are the people named in the setting.
fn choose(
    setting: &wa::sync_action_value::StatusPrivacyAction,
    listed: Vec<String>,
    contacts: Vec<String>,
    blocked: &[String],
) -> Result<(Vec<String>, StatusPrivacySetting), String> {
    use wa::sync_action_value::status_privacy_action::StatusDistributionMode as Mode;
    let unclear = "Your phone uses a status privacy choice Waless does not support yet, so it will not post. Post this one from your phone.";
    let mode = setting.mode.and_then(|m| m.as_known()).ok_or(unclear)?;
    // Newer phones can combine several choices.
    if setting.modes.iter().any(|m| m.as_known() != Some(mode)) {
        return Err(unclear.into());
    }
    let (mut people, privacy) = match mode {
        Mode::CONTACTS => (contacts, StatusPrivacySetting::Contacts),
        Mode::ALLOW_LIST => (listed, StatusPrivacySetting::AllowList),
        Mode::DENY_LIST => {
            // Contacts are known by number; someone known only by a hidden id could slip through.
            if listed.iter().any(|p| !p.ends_with("@s.whatsapp.net")) {
                return Err("Waless could not match everyone you hide your status from, so it will not post. Post this one from your phone.".into());
            }
            (contacts.into_iter().filter(|c| !listed.contains(c)).collect(), StatusPrivacySetting::DenyList)
        }
        _ => return Err(unclear.into()),
    };
    people.retain(|p| !blocked.contains(p));
    if people.is_empty() {
        return Err("Nobody would receive this status. Your contacts may still be loading; try again in a few minutes.".into());
    }
    Ok((people, privacy))
}

/// Uploads a photo and keeps a copy for the chat.
async fn photo_message(client: &Client, chat: &str, id: &str, file: PathBuf, text: String, about: Option<Box<wa::ContextInfo>>) -> Result<wa::Message, &'static str> {
    let unreadable = "Could not read that photo. Try a JPG, PNG or WebP file.";
    let photo = tokio::task::spawn_blocking(move || crate::media::prepare(&std::fs::read(file).ok()?)).await.ok().flatten().ok_or(unreadable)?;
    let _ = Pic::Media { chat: chat.into(), id: id.into() }.store(&photo.jpeg);
    let upload = client.upload(photo.jpeg, MediaType::Image, Default::default()).await.map_err(|_| "Could not upload the photo. Try again.")?;
    let mut options = whatsapp_rust::media::ImageOptions::default();
    options.caption = Some(text).filter(|t| !t.is_empty());
    options.jpeg_thumbnail = Some(photo.thumbnail);
    options.context_info = about;
    let mut message = whatsapp_rust::media::image_message(upload, options);
    if let Some(image) = message.image_message.as_option_mut() {
        (image.width, image.height) = (Some(photo.width), Some(photo.height));
    }
    Ok(message)
}

/// Reads a file that is sent as it is.
fn whole(file: &std::path::Path) -> Result<Vec<u8>, &'static str> {
    // shortcut: the whole file is in memory while it uploads, use upload_stream when bigger ones matter.
    if std::fs::metadata(file).map_err(|_| "Could not read that file.")?.len() > 100 << 20 {
        return Err("That file is larger than 100 MB.");
    }
    std::fs::read(file).map_err(|_| "Could not read that file.")
}

/// A document, or sound when it is not `plain`. Sound has no place for words, so they go before it.
async fn file_message(client: &Client, file: PathBuf, plain: bool, text: String, about: Option<Box<wa::ContextInfo>>) -> Result<wa::Message, &'static str> {
    let path = file.clone();
    let got = tokio::task::spawn_blocking(move || Ok::<_, &'static str>((whole(&path)?, if plain { None } else { crate::video::seconds(&path) })));
    let (bytes, seconds) = got.await.map_err(|_| "Could not read that file.")??;
    let kind = if plain { MediaType::Document } else { MediaType::Audio };
    let upload = client.upload(bytes, kind, Default::default()).await.map_err(|_| "Could not upload the file. Try again.")?;
    let mimetype = Some(crate::media::file_type(&file).to_string());
    if !plain {
        let mut options = whatsapp_rust::media::AudioOptions::default();
        (options.mimetype, options.duration_seconds, options.context_info) = (mimetype, seconds, about);
        return Ok(whatsapp_rust::media::audio_message(upload, options));
    }
    let name = file.file_name().map(|name| name.to_string_lossy().into_owned());
    let mut options = whatsapp_rust::media::DocumentOptions::default();
    (options.mimetype, options.title, options.file_name, options.context_info) = (mimetype, name.clone(), name, about);
    options.caption = Some(text).filter(|t| !t.is_empty());
    Ok(whatsapp_rust::media::document_message(upload, options))
}

/// Someone's number, in the form address books read.
fn contact_card(name: &str, jid: &str) -> wa::Message {
    let number = jid.split('@').next().unwrap_or_default();
    // Names are free text, and these signs mean something in a card.
    let safe = name.replace('\\', "\\\\").replace(['\r', '\n'], " ").replace(';', "\\;").replace(',', "\\,");
    let mut message = wa::Message::default();
    let card = message.contact_message.get_or_insert_default();
    card.display_name = Some(name.into());
    card.vcard = Some(format!("BEGIN:VCARD\nVERSION:3.0\nN:;{safe};;;\nFN:{safe}\nTEL;type=CELL;waid={number}:+{number}\nEND:VCARD"));
    message
}

fn poll(question: String, answers: Vec<String>, many: bool) -> wa::Message {
    use wa::message::poll_creation_message::Option as Answer;
    let mut poll = wa::message::PollCreationMessage::default();
    poll.name = Some(question);
    poll.selectable_options_count = Some(if many { answers.len() as u32 } else { 1 });
    poll.options = answers
        .into_iter()
        .map(|name| {
            let mut answer = Answer::default();
            answer.option_name = Some(name);
            answer
        })
        .collect();
    poll.poll_content_type = Some(wa::message::PollContentType::TEXT);
    let mut message = wa::Message::default();
    // WhatsApp keeps the two kinds in different places.
    if many {
        *message.poll_creation_message.get_or_insert_default() = poll;
    } else {
        *message.poll_creation_message_v3.get_or_insert_default() = poll;
    }
    // Votes are locked with this.
    message.message_context_info.get_or_insert_default().message_secret = Some(whatsapp_rust::wacore::reporting_token::generate_message_secret().to_vec());
    message
}

/// The same for a video, which is sent as it is.
async fn video_message(client: &Client, chat: &str, id: &str, file: PathBuf, text: String, about: Option<Box<wa::ContextInfo>>) -> Result<wa::Message, &'static str> {
    let got = tokio::task::spawn_blocking(move || {
        let first = crate::video::frames(&file, 640, 1).pop().map(|(p, _)| p);
        Ok::<_, &'static str>((whole(&file)?, first, crate::video::seconds(&file)))
    });
    let (mp4, first, seconds) = got.await.map_err(|_| "Could not read that video.")??;
    let _ = Pic::Video { chat: chat.into(), id: id.into() }.store(&mp4);
    let upload = client.upload(mp4, MediaType::Video, Default::default()).await.map_err(|_| "Could not upload the video. Try again.")?;
    let mut options = whatsapp_rust::media::VideoOptions::default();
    options.caption = Some(text).filter(|t| !t.is_empty());
    options.duration_seconds = seconds;
    options.context_info = about;
    // Only the shape matters to the phone, so the small frame's size will do.
    let shape = first.as_ref().map(|p| (p.width, p.height));
    options.jpeg_thumbnail = first.and_then(crate::media::thumbnail);
    let mut message = whatsapp_rust::media::video_message(upload, options);
    if let (Some(video), Some((width, height))) = (message.video_message.as_option_mut(), shape) {
        (video.width, video.height) = (Some(width), Some(height));
    }
    Ok(message)
}

/// Sends photos and videos one after another; the first carries the words and answers `about`.
/// What was not sent goes back to the message box.
async fn send_files(shared: &Arc<Shared>, client: &Arc<Client>, chat: String, mut files: Vec<File>, text: String, about: Option<String>) -> Result<(), &'static str> {
    let (mut quote, mut context) = (None, None);
    if let Some(about) = &about {
        let Some((who, original, words)) = quoted(shared, client, &chat, about).await else {
            shared.tell(Update::Unsent { chat, text, files, about: None });
            return Err(GONE);
        };
        context = answer(&who, about, original, "", None).context_info().cloned().map(Box::new);
        quote = Some(words);
    }
    for sent in 0..files.len() {
        let id = new_id();
        let File { path: file, plain } = files[sent].clone();
        let words = if sent == 0 { text.clone() } else { String::new() };
        let made = if plain || crate::media::is_audio(&file) {
            file_message(client, file, plain, words, context.take()).await
        } else if crate::media::is_video(&file) {
            video_message(client, &chat, &id, file, words, context.take()).await
        } else {
            photo_message(client, &chat, &id, file, words, context.take()).await
        };
        match made {
            Ok(message) => {
                if let Some(done) = queue(shared.clone(), client.clone(), chat.clone(), id, quote.take(), message) {
                    let _ = done.await;
                }
            }
            Err(why) => {
                forget_files(&chat, &id);
                let (text, about) = if sent == 0 { (text, about) } else { Default::default() };
                shared.tell(Update::Unsent { chat, text, files: files.split_off(sent), about });
                return Err(why);
            }
        }
    }
    Ok(())
}

async fn post(shared: &Arc<Shared>, client: &Arc<Client>, text: String, color: u32, photo: Option<PathBuf>) -> Result<(), String> {
    audience(shared, client).await?; // before uploading anything
    let id = new_id();
    let message = if let Some(path) = photo {
        photo_message(client, store::STATUS, &id, path, text, None).await?
    } else {
        let mut message = wa::Message::default();
        let words = message.extended_text_message.get_or_insert_default();
        words.text = Some(text);
        words.background_argb = Some(0xff00_0000 | color);
        words.text_argb = Some(0xffff_ffff);
        message
    };
    queue(shared.clone(), client.clone(), store::STATUS.into(), id, None, message);
    Ok(())
}

async fn deliver(shared: Arc<Shared>, client: Arc<Client>, chat: String, id: String, message: wa::Message) {
    let sent = async {
        if chat == store::STATUS {
            // Asked again here, so a retry follows the setting as it is now.
            let (people, privacy) = audience(&shared, &client).await?;
            let options = StatusSendOptions::default().with_privacy(privacy).with_message_id(MessageId::new(id.clone())?);
            client.status().send_raw(message, &people, options).await?;
            return Ok(());
        }
        let options = SendOptions::default().with_message_id(MessageId::new(id.clone())?);
        let request = SendRequest::new(&chat.parse::<Jid>()?, message).with_options(options);
        client.send(request).await?;
        Ok::<_, Problem>(())
    }
    .await;
    shared.change(|s| match sent {
        Ok(()) => s.raise_status(&chat, &id, store::SENT),
        Err(_) => s.swap_status(&chat, &id, store::SENDING, store::FAILED).map(drop),
    });
}

async fn on_event(shared: &Arc<Shared>, event: &Event, client: &Arc<Client>) {
    let stop = |why: &str| {
        let _ = shared.stop.unbounded_send(Update::Stopped(why.into()));
    };
    match event {
        Event::PairingQrCode(qr) => shared.tell(Update::Qr(qr.code.clone())),
        Event::PairingCode(pair) => shared.tell(Update::Code(Ok(pair.code.clone()))),
        Event::PairingCodeError(problem) => shared.tell(Update::Code(Err(match problem.rejection {
            // The same answer for a wrong number and for asking too often.
            Some(_) => "WhatsApp did not give a code. Check the number, or wait a few minutes and try again.".into(),
            None => format!("Could not get a code: {}", problem.error),
        }))),
        Event::PairingCodeRefresh(_) => shared.tell(Update::Code(Err("That code no longer works. Get a new one.".into()))),
        // Without `disconnected`, a code for the phone still works on this connection.
        Event::PairingQrCodesExhausted(end) if !end.disconnected => {}
        Event::PairingQrCodesExhausted(_) => stop("The QR code expired. Ask for a new one."),
        Event::Connected(_) => {
            if let Some(me) = client.pn() {
                // Before anything of this account is stored.
                shared.change(|s| s.belongs_to(&me.user, &data_dir()));
            }
            shared.change(|s| s.set_linked(true));
            shared.tell(Update::Online);
            // On its own task: messages must not wait for this answer.
            let (shared, client) = (shared.clone(), client.clone());
            tokio::spawn(async move {
                // Early versions threw away which chats are archived, pinned or muted, and which
                // stickers are favorites. WhatsApp does not repeat it by itself. Asked once per link.
                let arranged = shared.read(|s| s.has(ARRANGED));
                if arranged {
                    // Read on an earlier connection. Had there been favorites, they would be here.
                    shared.change(|s| s.mark(FAVORITES));
                }
                if !arranged
                    && let Ok(report) = client.resync_app_state([WAPatchName::Regular, WAPatchName::RegularLow, WAPatchName::RegularHigh], AppStateResyncMode::Snapshot).await
                    && report.all_synced()
                {
                    shared.change(|s| s.mark(ARRANGED));
                }
                tell_read(&shared, &client, None).await;
                blocked(&shared, &client).await;
                groups(&shared, &client).await;
                if let Some(me) = client.pn() {
                    let name = format!("{} (You)", client.push_name());
                    shared.change(|s| s.set_name(&me.to_non_ad().to_string(), &name, NameSource::Contact));
                }
            });
        }
        Event::Disconnected(_) => shared.tell(Update::Offline),
        Event::LoggedOut(_) => {
            let _ = shared.stop.unbounded_send(Update::LoggedOut { confirmed: true });
        }
        Event::TemporaryBan(_) => stop("WhatsApp has temporarily blocked this number. Waless stopped connecting."),
        Event::ClientOutdated(_) => stop("WhatsApp no longer accepts this version. Waless needs an update."),
        Event::StreamReplaced(_) => stop("This login was opened somewhere else."),
        Event::Messages(batch) => {
            for m in batch.messages.iter() {
                on_message(shared, client, &m.message, &m.info).await;
            }
        }
        Event::Receipt(receipt) => {
            let status = match receipt.r#type {
                ReceiptType::Delivered => store::DELIVERED,
                ReceiptType::Read | ReceiptType::Played => store::READ,
                ReceiptType::ReadSelf => {
                    let chat = person(client, &receipt.source.chat).await;
                    shared.change(|s| s.set_chat(&chat, None, Some(0)));
                    return;
                }
                _ => return,
            };
            let chat = person(client, &receipt.source.chat).await;
            let who = if receipt.source.chat.is_group() { person(client, &receipt.source.sender).await } else { chat.clone() };
            shared.change(|s| {
                s.together(|s| {
                    receipt.message_ids.iter().try_for_each(|id| {
                        s.receipt(&chat, id.as_ref(), &who, status == store::READ, receipt.timestamp.as_secs())?;
                        s.arrive(&chat, id.as_ref(), status)
                    })
                })
            });
        }
        Event::ContactUpdate(contact) => {
            let jid = person(client, &contact.jid).await;
            if let Some(name) = contact.action.full_name.as_deref().or(contact.action.first_name.as_deref()) {
                shared.change(|s| s.set_name(&jid, name, NameSource::Contact));
            }
        }
        Event::ContactRemoved(contact) => {
            let jid = person(client, &contact.jid).await;
            shared.change(|s| s.not_contact(Some(&jid)));
        }
        Event::MuteUpdate(change) => {
            let chat = person(client, &change.jid).await;
            let until = if change.action.muted == Some(true) { muted_until(change.action.mute_end_timestamp.unwrap_or(-1)) } else { 0 };
            shared.change(|s| s.mute(&chat, until));
        }
        Event::MarkChatAsReadUpdate(change) => {
            let chat = person(client, &change.jid).await;
            if let Some(read) = change.action.read {
                shared.change(|s| s.mark_unread(&chat, !read));
            }
        }
        Event::FavoritesUpdate(change) => {
            let mut all = Vec::new();
            for id in change.action.favorites.iter().filter_map(|f| f.id.clone()) {
                let chat = person_text(client, &id).await.unwrap_or_else(|| id.clone());
                all.push((id, chat));
            }
            shared.change(|s| s.together(|s| s.set_favorites(&all).and_then(|()| s.mark(FAVORITES))));
        }
        Event::LabelEditUpdate(change) => {
            use wa::sync_action_value::label_edit_action::ListType;
            let a = &change.action;
            // The others are WhatsApp's own filters, such as Unread.
            let mine = a.r#type.is_none_or(|t| matches!(t, ListType::NONE | ListType::CUSTOM));
            let name = a.name.as_deref().filter(|_| mine && a.deleted != Some(true));
            shared.change(|s| s.set_list(&change.label_id, name));
        }
        Event::LabelAssociationUpdate(change) => {
            let chat = person(client, &change.chat_jid).await;
            shared.change(|s| s.put_in_list(&change.label_id, &chat, change.action.labeled == Some(true)));
        }
        Event::StarUpdate(change) => {
            let chat = person(client, &change.chat_jid).await;
            shared.change(|s| s.star(&chat, &change.message_id, change.action.starred == Some(true)));
        }
        Event::DeleteMessageForMeUpdate(change) => {
            let chat = person(client, &change.chat_jid).await;
            forget_files(&chat, &change.message_id);
            shared.change(|s| s.together(|s| s.delete(&chat, &change.message_id)));
        }
        Event::DeleteChatUpdate(change) => {
            let chat = person(client, &change.jid).await;
            let upto = covers(change.action.message_range.as_option(), change.timestamp.as_secs());
            shared.change(|s| empty(s, &chat, true, true, upto));
        }
        Event::ClearChatUpdate(change) => {
            let chat = person(client, &change.jid).await;
            let upto = covers(change.action.message_range.as_option(), change.timestamp.as_secs());
            shared.change(|s| empty(s, &chat, false, change.delete_starred, upto));
        }
        Event::ArchiveUpdate(change) => {
            let chat = person(client, &change.jid).await;
            shared.change(|s| s.arrange(&chat, change.action.archived, None));
        }
        Event::PinUpdate(change) => {
            let chat = person(client, &change.jid).await;
            shared.change(|s| s.arrange(&chat, None, change.action.pinned));
        }
        Event::FavoriteStickerUpdate(change) => {
            let a = &change.action;
            if a.is_lottie != Some(true)
                && let Ok(hash) = BASE64_STANDARD.decode(&change.filehash)
            {
                let media = sticker_file(Some(hash), &a.file_enc_sha256, &a.media_key, &a.direct_path, &a.url, &a.mimetype, a.file_length, (a.width, a.height));
                shared.change(|s| s.favor(&change.filehash, a.is_favorite == Some(true), &media));
            }
        }
        Event::PictureUpdate(change) => {
            let jid = person(client, &change.jid).await;
            let _ = std::fs::remove_file(Pic::Avatar(jid.clone()).path());
            shared.tell(Update::NewPhoto(jid));
        }
        Event::HistorySync(history) => {
            if let Some(history) = history.get() {
                on_history(shared, client, history).await;
            }
        }
        _ => {}
    }
}

/// One key per person: WhatsApp uses both a phone number and a hidden id for the same chat.
async fn person(client: &Client, jid: &Jid) -> String {
    let jid = jid.to_non_ad();
    if jid.is_lid()
        && let Ok(Some(known)) = client.get_lid_pn_entry(&jid).await
    {
        return format!("{}@s.whatsapp.net", known.phone_number);
    }
    jid.to_string()
}

async fn person_text(client: &Client, jid: &str) -> Option<String> {
    let jid = jid.parse::<Jid>().ok()?;
    if jid.is_group() || jid.is_pn() || jid.is_lid() { Some(person(client, &jid).await) } else { None }
}

/// A group whose name WhatsApp has to tell. The library also calls the status feed a group,
/// but asking about that is never answered.
fn unnamed(store: &Store, jid: &Jid, chat: &str) -> bool {
    jid.is_group() && !store.has_chat_name(chat)
}

async fn on_message(shared: &Arc<Shared>, client: &Arc<Client>, message: &wa::Message, info: &MessageInfo) {
    let source = &info.source;
    let status = source.chat.to_string() == store::STATUS;
    if !status && !(source.chat.is_group() || source.chat.is_pn() || source.chat.is_lid()) {
        return; // channels and broadcast lists are not chats
    }
    let chat = if status { store::STATUS.into() } else { person(client, &source.chat).await };
    let sender = person(client, &source.sender).await;
    let mine = source.is_from_me;
    if let Some(reaction) = message.get_base_message().reaction_message.as_option() {
        if let Some(id) = reaction.key.as_option().and_then(|key| key.id.as_deref()) {
            let sender = if mine { String::new() } else { sender };
            let given = Reaction { sender, emoji: reaction.text.clone().unwrap_or_default(), time: info.timestamp.as_secs() };
            shared.change(|s| s.react(&chat, id, &given));
        }
        return;
    }
    if let Some((id, until)) = pinning(message, info.timestamp.as_secs()) {
        shared.change(|s| s.pin(&chat, id, until));
        return;
    }
    if let Some((id, None)) = correction(message) {
        // WhatsApp lets me delete what others wrote only where I am an admin.
        let admin = mine && source.chat.is_group();
        if shared.change(|s| s.together(|s| s.revoke(&chat, id, mine, &sender, admin))) == Some(true) {
            forget_files(&chat, id);
        } else if source.chat.is_group() && shared.read(|s| s.writer(&chat, id)).is_some() {
            // On its own task: other messages must not wait for this answer.
            let (shared, client, group, id) = (shared.clone(), client.clone(), source.chat.clone(), id.to_string());
            tokio::spawn(async move {
                if is_admin(&client, &group, &sender).await && shared.change(|s| s.together(|s| s.revoke(&chat, &id, false, &sender, true))) == Some(true) {
                    forget_files(&chat, &id);
                }
            });
        }
        return;
    }
    if let Some((id, Some(text))) = correction(message) {
        let edited = message.get_base_message().protocol_message.as_option().and_then(|change| change.edited_message.as_option());
        let text = mentions(shared, client, edited.unwrap_or(message), text).await;
        let caption = edited.and_then(|m| m.get_caption());
        shared.change(|s| {
            s.together(|s| {
                // Forwarding sends the stored message, so its caption has to follow.
                if s.rewrite(&chat, id, mine, &sender, &text)?
                    && let Some(media) = s.media(&chat, id).and_then(|m| recaption(&m, caption))
                {
                    s.set_media(&chat, id, &media)?;
                }
                Ok(())
            })
        });
        return;
    }
    let Some(text) = describe(message) else { return };
    let text = mentions(shared, client, message, text).await;
    let (kind, media) = picture(message);
    let row = Message {
        id: info.id.to_string(),
        sender: sender.clone(),
        mine,
        text,
        quote: quote(message),
        time: info.timestamp.as_secs(),
        status: store::SENT,
        kind,
        media,
        to_me: to_me(&[client.pn(), client.lid()], message),
        ..Default::default()
    };
    let saved = shared.change(|s| {
        s.together(|s| {
            if !mine {
                s.set_name(&sender, &info.push_name, NameSource::Profile)?;
            }
            let new = s.add(&chat, &row, !mine && !status)?;
            if let Some(media) = row.media.as_ref().filter(|_| kind == Kind::Sticker && !status) {
                keep_sticker(s, media, row.time)?;
            }
            Ok((new, unnamed(s, &source.chat, &chat)))
        })
    });
    let Some((new, unnamed)) = saved else { return };
    if unnamed
        // Bounded, because every later message waits for this answer.
        && let Ok(Ok(group)) = tokio::time::timeout(Duration::from_secs(5), client.groups().fetch_metadata(&source.chat)).await
    {
        shared.change(|s| s.set_chat(&chat, group.subject.as_deref(), None));
    }
    // Messages that waited while Waless was closed would arrive as a flood.
    if new && !mine && !status && now() - row.time < 60 {
        let store = shared.store.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(title) = store.announces(&chat, now()) {
            let body = if source.is_group {
                format!("{}: {}", store.name(&sender).unwrap_or_else(|| store::number(&sender)), row.text)
            } else {
                row.text
            };
            shared.tell(Update::Notify { chat, title, body });
        }
    }
}

async fn on_history(shared: &Arc<Shared>, client: &Client, history: &wa::HistorySync) {
    for p in &history.pushnames {
        if let (Some(id), Some(name)) = (&p.id, &p.pushname)
            && let Some(jid) = person_text(client, id).await
        {
            shared.change(|s| s.set_name(&jid, name, NameSource::Profile));
        }
    }
    for c in &history.conversations {
        let Some(chat) = person_text(client, &c.id).await else { continue };
        let (mut rows, mut pins) = (Vec::new(), Vec::new());
        for m in c.messages.iter().filter_map(|m| m.message.as_option()) {
            let time = m.message_timestamp.unwrap_or(0) as i64;
            pins.extend(m.message.as_option().and_then(|message| pinning(message, time)).map(|(id, until)| (time, id, until)));
            rows.extend(old_message(shared, client, m, &chat).await);
        }
        // The phone lists the newest first; stored in the order they were written.
        rows.reverse();
        pins.sort();
        shared.change(|s| {
            s.together(|s| {
                for m in &rows {
                    s.add(&chat, m, false)?;
                    if let Some(media) = m.media.as_ref().filter(|_| m.kind == Kind::Sticker) {
                        keep_sticker(s, media, m.time)?;
                    }
                }
                for (_, id, until) in &pins {
                    s.pin(&chat, id, *until)?;
                }
                // An answer about old messages says nothing reliable about the chat itself.
                if history.sync_type == wa::history_sync::HistorySyncType::ON_DEMAND {
                    return Ok(());
                }
                s.arrange(&chat, c.archived, c.pinned.map(|time| time > 0))?;
                if let Some(end) = c.mute_end_time {
                    s.mute(&chat, muted_until(end as i64))?;
                }
                s.set_chat(&chat, c.name.as_deref(), c.unread_count)
            })
        });
    }
    shared.change(|s| {
        s.together(|s| {
            history.recent_stickers.iter().filter(|r| r.is_lottie != Some(true)).try_for_each(|r| {
                let media = sticker_file(r.file_sha256.clone(), &r.file_enc_sha256, &r.media_key, &r.direct_path, &r.url, &r.mimetype, r.file_length, (r.width, r.height));
                keep_sticker(s, &media, muted_until(r.last_sticker_sent_ts.unwrap_or(1).max(1)))
            })
        })
    });
    let mut rows = Vec::new();
    for m in &history.status_v3_messages {
        rows.extend(old_message(shared, client, m, store::STATUS).await);
    }
    shared.change(|s| s.together(|s| rows.iter().try_for_each(|m| s.add(store::STATUS, m, false).map(drop))));
}

/// A message from before this device was linked.
async fn old_message(shared: &Shared, client: &Client, m: &wa::WebMessageInfo, chat: &str) -> Option<Message> {
    let (key, message) = (m.key.as_option()?, m.message.as_option()?);
    let text = mentions(shared, client, message, describe(message)?).await;
    let sender = match m.participant.as_ref().or(key.participant.as_ref()) {
        Some(jid) => person_text(client, jid).await.unwrap_or_default(),
        None => chat.to_string(),
    };
    let (kind, media) = picture(message);
    let mut reactions = Vec::new();
    for r in &m.reactions {
        let Some(by) = r.key.as_option() else { continue };
        let sender = match by.participant.as_ref().or(by.remote_jid.as_ref()) {
            _ if by.from_me == Some(true) => String::new(),
            Some(jid) => person_text(client, jid).await.unwrap_or_default(),
            None => chat.to_string(),
        };
        reactions.push(Reaction { sender, emoji: r.text.clone().unwrap_or_default(), time: muted_until(r.sender_timestamp_ms.unwrap_or(0).max(0)) });
    }
    Some(Message {
        id: key.id.clone()?,
        sender,
        mine: key.from_me == Some(true),
        text,
        quote: quote(message),
        time: m.message_timestamp.unwrap_or(0) as i64,
        status: m.status.map_or(store::SENT, |s| match s as i32 {
            0 => store::FAILED,
            3 => store::DELIVERED,
            4 | 5 => store::READ,
            _ => store::SENT,
        }),
        kind,
        media,
        starred: m.starred == Some(true),
        reactions,
        to_me: to_me(&[client.pn(), client.lid()], message),
        ..Default::default()
    })
}

/// WhatsApp writes mentions as numbers; this puts the names back.
async fn mentions(shared: &Shared, client: &Client, message: &wa::Message, mut text: String) -> String {
    let Some(context) = message.context_info() else { return text };
    for raw in &context.mentioned_jid {
        let Ok(jid) = raw.parse::<Jid>() else { continue };
        let known = person(client, &jid).await;
        let name = shared.store.lock().unwrap_or_else(|e| e.into_inner()).name(&known);
        text = text.replace(&format!("@{}", jid.user), &format!("@{}", name.unwrap_or_else(|| store::number(&known))));
    }
    text
}

/// What is needed to download the picture later. View-once pictures stay on the phone.
fn picture(message: &wa::Message) -> (Kind, Option<Vec<u8>>) {
    let base = message.get_base_message();
    let kind = if message.is_view_once() {
        return (Kind::Text, None);
    } else if base.sticker_message.is_set() {
        Kind::Sticker
    } else if base.image_message.is_set() {
        Kind::Photo
    } else if base.video_message.is_set() {
        Kind::Video
    } else if ending(base).is_some() {
        Kind::File
    } else {
        return (Kind::Text, None);
    };
    (kind, Some(base.encode_to_vec()))
}

/// An edit or a "delete for everyone": the message it changes, and the new text, or nothing when it was deleted.
fn correction(message: &wa::Message) -> Option<(&str, Option<String>)> {
    use wa::message::protocol_message::Type;
    let change = message.get_base_message().protocol_message.as_option()?;
    let id = change.key.as_option()?.id.as_deref()?;
    match change.r#type {
        Some(Type::REVOKE) => Some((id, None)),
        Some(Type::MESSAGE_EDIT) => Some((id, Some(describe(change.edited_message.as_option()?)?))),
        _ => None,
    }
}

/// A stored photo, video or document with another caption.
fn recaption(media: &[u8], caption: Option<&str>) -> Option<Vec<u8>> {
    let mut message = wa::Message::decode_from_slice(media).ok()?;
    let caption = caption.map(String::from);
    if let Some(photo) = message.image_message.as_option_mut() {
        photo.caption = caption;
    } else if let Some(video) = message.video_message.as_option_mut() {
        video.caption = caption;
    } else if let Some(document) = message.document_message.as_option_mut() {
        document.caption = caption;
    } else {
        return None;
    }
    Some(message.encode_to_vec())
}

/// The name its sender gave a stored document.
pub fn file_name(media: &[u8]) -> Option<String> {
    wa::Message::decode_from_slice(media).ok()?.document_message.as_option()?.file_name.clone()
}

/// The ending of a document or sound that Waless may open.
fn ending(base: &wa::Message) -> Option<&'static str> {
    if let Some(document) = base.document_message.as_option() {
        return crate::media::known_ending(document.file_name.as_deref(), document.mimetype.as_deref());
    }
    base.audio_message.as_option().and_then(|sound| crate::media::known_ending(None, sound.mimetype.as_deref()))
}

/// Up to when a chat was cleared on my phone: its last message then, or the moment it happened.
fn covers(range: Option<&wa::sync_action_value::SyncActionMessageRange>, at: i64) -> i64 {
    range.and_then(|r| r.last_message_timestamp).map_or(at, muted_until)
}

/// Whether a message mentions me or answers one of mine. WhatsApp knows me by a number and a hidden id.
fn to_me(me: &[Option<Jid>], message: &wa::Message) -> bool {
    let Some(context) = message.context_info() else { return false };
    let mine = |jid: &str| jid.parse::<Jid>().is_ok_and(|jid| me.iter().flatten().any(|me| me.user == jid.user && me.server == jid.server));
    context.mentioned_jid.iter().any(|jid| mine(jid)) || (context.quoted_message.is_set() && context.participant.as_deref().is_some_and(mine))
}

fn gif(message: &wa::Message) -> bool {
    message.get_base_message().video_message.as_option().is_some_and(|v| v.gif_playback == Some(true))
}

/// What to show for a message, or nothing for WhatsApp's own housekeeping.
fn describe(message: &wa::Message) -> Option<String> {
    if let Some(text) = message.text_content() {
        return Some(text.into());
    }
    let m = message.get_base_message();
    let named = |face: &str, name: &Option<String>, other: &str| format!("{face} {}", name.as_deref().filter(|n| !n.trim().is_empty()).unwrap_or(other));
    let polls = [&m.poll_creation_message, &m.poll_creation_message_v2, &m.poll_creation_message_v3];
    let name;
    let kind = if message.is_view_once() && m.image_message.is_set() {
        "📷 View-once photo"
    } else if message.is_view_once() && m.video_message.is_set() {
        "🎬 View-once video"
    } else if m.image_message.is_set() {
        "📷 Photo"
    } else if gif(m) {
        "GIF"
    } else if m.video_message.is_set() {
        "🎬 Video"
    } else if m.audio_message.as_option().is_some_and(|a| a.ptt != Some(true)) {
        "🎵 Audio"
    } else if m.audio_message.is_set() {
        "🎤 Voice message"
    } else if m.sticker_message.is_set() {
        "Sticker"
    } else if let Some(document) = m.document_message.as_option() {
        name = named("📄", &document.file_name, "Document");
        &name
    } else if let Some(poll) = polls.iter().find_map(|poll| poll.as_option()) {
        name = named("📊 Poll:", &poll.name, "");
        &name
    } else if m.location_message.is_set() || m.live_location_message.is_set() {
        "📍 Location"
    } else if let Some(contact) = m.contact_message.as_option() {
        name = named("👤", &contact.display_name, "Contact");
        &name
    } else if m.contacts_array_message.is_set() {
        "👤 Contact"
    } else {
        return None;
    };
    Some(match message.get_caption() {
        Some(caption) if !caption.is_empty() => format!("{kind}: {caption}"),
        _ if picture(message).0 != Kind::Text => kind.into(),
        _ => format!("{kind} (open on your phone)"),
    })
}

fn quote(message: &wa::Message) -> Option<String> {
    let quoted = message.context_info()?.quoted_message.as_option()?;
    describe(quoted).map(|text| text.chars().take(160).collect())
}

/// WhatsApp gives seconds or milliseconds, and a negative number for "always".
fn muted_until(end: i64) -> i64 {
    match end {
        ..0 => i64::MAX,
        100_000_000_000.. => end / 1000,
        _ => end,
    }
}

fn now() -> i64 {
    jiff::Timestamp::now().as_second()
}

/// A message id in WhatsApp Web's shape. It has to be unique, not secret.
fn new_id() -> String {
    use std::hash::{BuildHasher, RandomState};
    let random = |salt: i64| RandomState::new().hash_one((salt, jiff::Timestamp::now().as_nanosecond()));
    format!("3EB0{:016X}{:02X}", random(1), random(2) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_become_readable_text() {
        assert_eq!(describe(&wa::Message::text("hi 👋")).as_deref(), Some("hi 👋"));
        assert_eq!(describe(&wa::Message::default()), None);
        let mut photo = wa::Message::default();
        photo.image_message.get_or_insert_default();
        assert_eq!(describe(&photo).as_deref(), Some("📷 Photo"));
        let mut video = wa::Message::default();
        video.video_message.get_or_insert_default();
        assert_eq!((describe(&video).as_deref(), picture(&video).0), (Some("🎬 Video"), Kind::Video));
        video.video_message.get_or_insert_default().view_once = Some(true);
        assert_eq!((describe(&video).as_deref(), picture(&video)), (Some("🎬 View-once video (open on your phone)"), (Kind::Text, None)));
        photo.image_message.get_or_insert_default().caption = Some("Bali".into());
        assert_eq!(describe(&photo).as_deref(), Some("📷 Photo: Bali"));
        assert_eq!(picture(&photo).0, Kind::Photo);
        photo.image_message.get_or_insert_default().view_once = Some(true);
        assert_eq!(picture(&photo), (Kind::Text, None));
    }

    #[test]
    fn a_status_reaches_only_who_the_phone_allows() {
        use wa::sync_action_value::status_privacy_action::StatusDistributionMode as Mode;
        let who = |mode: Option<Mode>, listed: &[&str]| {
            let mut setting = wa::sync_action_value::StatusPrivacyAction::default();
            setting.mode = mode.map(Into::into);
            let people = |list: &[&str]| list.iter().map(|p| format!("{p}@s.whatsapp.net")).collect::<Vec<_>>();
            let listed = listed.iter().map(|p| if p.contains('@') { p.to_string() } else { format!("{p}@s.whatsapp.net") }).collect();
            choose(&setting, listed, people(&["1", "2", "3"]), &people(&["3"])).map(|(who, _)| who.iter().map(|p| p[..1].to_string()).collect::<String>())
        };
        assert_eq!(who(Some(Mode::CONTACTS), &[]).unwrap(), "12");
        assert_eq!(who(Some(Mode::DENY_LIST), &["1"]).unwrap(), "2");
        assert_eq!(who(Some(Mode::ALLOW_LIST), &["2", "3"]).unwrap(), "2");
        assert!(who(Some(Mode::ALLOW_LIST), &[]).is_err());
        assert!(who(Some(Mode::DENY_LIST), &["55@lid"]).is_err());
        assert!(who(Some(Mode::CLOSE_FRIENDS), &["1"]).is_err());
        assert!(who(None, &["1"]).is_err());
    }

    #[test]
    fn only_real_groups_are_asked_for_their_name() {
        let dir = std::env::temp_dir().join(format!("waless-unnamed-{}", std::process::id()));
        let store = Store::open(&dir).unwrap();
        let asks = |jid: &str| unnamed(&store, &jid.parse().unwrap(), jid);
        assert!(!asks(store::STATUS)); // held up every message for 75 seconds
        assert!(!asks("1@s.whatsapp.net"));
        assert!(asks("1-2@g.us"));
        store.set_chat("1-2@g.us", Some("Family"), None).unwrap();
        assert!(!asks("1-2@g.us"));
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_reply_quotes_the_status() {
        let reply = answer("7@s.whatsapp.net", "S1", wa::Message::text("hello"), "nice", Some(store::STATUS));
        assert_eq!((describe(&reply).as_deref(), quote(&reply).as_deref()), (Some("nice"), Some("hello")));
        assert_eq!(reply.context_info().unwrap().remote_jid.as_deref(), Some(store::STATUS));
    }

    #[test]
    fn asks_the_phone_once_for_pictures_that_lie_close_together() {
        let lost = |at: &[usize]| (0..300).map(|i| at.contains(&i)).collect::<Vec<_>>();
        assert!(anchors(&lost(&[])).is_empty());
        assert!(anchors(&lost(&[0])).is_empty());
        assert_eq!(anchors(&lost(&[0, 1, 5, 50])), [0]);
        assert_eq!(anchors(&lost(&[3, 60, 61])), [2, 59]);
        assert_eq!(anchors(&vec![true; 300]), [0, 50, 100, 150]);
    }

    #[test]
    fn receipts_go_out_together_per_sender() {
        let owed = |chat: &str, sender: &str, id: &str| (chat.to_string(), sender.to_string(), id.to_string());
        let sent = receipts(vec![owed("1@g.us", "a", "1"), owed("1@g.us", "b", "2"), owed("1@g.us", "a", "3"), owed("7@lid", "", ""), owed("7@lid", "x", "4"), owed("7@lid", "y", "5")]);
        let short: Vec<_> = sent.iter().map(|(chat, sender, ids)| format!("{chat} {sender} {}", ids.join("+"))).collect();
        assert_eq!(short, ["1@g.us a 1+3", "1@g.us b 2", "7@lid  ", "7@lid  4+5"]);
    }

    #[test]
    fn contacts_and_polls_are_built_and_shown() {
        let card = contact_card("Budi; Toko, \nA", "62812@s.whatsapp.net");
        let vcard = card.contact_message.as_option().unwrap().vcard.clone().unwrap();
        assert!(vcard.contains("FN:Budi\\; Toko\\,  A\nTEL;type=CELL;waid=62812:+62812\n"), "{vcard}");
        let made = poll("When?".into(), vec!["Mon".into(), "Tue".into()], true);
        assert_eq!(made.poll_creation_message.as_option().unwrap().selectable_options_count, Some(2));
        assert_eq!(describe(&made).as_deref(), Some("📊 Poll: When? (open on your phone)"));
        let one = poll("When?".into(), vec!["Mon".into(), "Tue".into()], false);
        assert_eq!(one.poll_creation_message_v3.as_option().unwrap().selectable_options_count, Some(1));
        let mut file = wa::Message::default();
        file.document_message.get_or_insert_default().file_name = Some("a.pdf".into());
        assert_eq!(describe(&file).as_deref(), Some("📄 a.pdf"));
        assert_eq!(picture(&file).0, Kind::File);
        file.document_message.get_or_insert_default().file_name = Some("a.exe".into());
        assert_eq!((describe(&file).as_deref(), picture(&file).0), (Some("📄 a.exe (open on your phone)"), Kind::Text));
    }

    #[test]
    fn mute_times() {
        assert_eq!((muted_until(-1), muted_until(0), muted_until(1_800_000_000_000)), (i64::MAX, 0, 1_800_000_000));
    }

    #[test]
    fn pins_say_which_message_and_how_long() {
        use wa::message::pin_in_chat_message::Type;
        let mut m = wa::Message::default();
        let pin = m.pin_in_chat_message.get_or_insert_default();
        pin.key.get_or_insert_default().id = Some("X1".into());
        pin.r#type = Some(Type::PinForAll);
        m.message_context_info.get_or_insert_default().message_add_on_duration_in_secs = Some(60);
        assert_eq!(pinning(&m, 100), Some(("X1", 160)));
        m.pin_in_chat_message.get_or_insert_default().r#type = Some(Type::UnpinForAll);
        assert_eq!(pinning(&m, 100), Some(("X1", 0)));
        assert_eq!(pinning(&wa::Message::text("hi"), 100), None);
    }

    #[test]
    fn edits_and_deletes_point_at_their_message() {
        let mut m = wa::Message::default();
        let change = m.protocol_message.get_or_insert_default();
        change.key.get_or_insert_default().id = Some("X1".into());
        change.r#type = Some(wa::message::protocol_message::Type::REVOKE);
        assert_eq!(correction(&m), Some(("X1", None)));
        let mut m = wa::Message::default();
        let change = m.protocol_message.get_or_insert_default();
        change.key.get_or_insert_default().id = Some("X1".into());
        change.r#type = Some(wa::message::protocol_message::Type::MESSAGE_EDIT);
        change.edited_message.get_or_insert_default().image_message.get_or_insert_default().caption = Some("Bali".into());
        assert_eq!(correction(&m), Some(("X1", Some("📷 Photo: Bali".into()))), "a new caption");
        assert_eq!(correction(&wa::Message::text("hi")), None);
        let mut m = wa::Message::default();
        m.video_message.get_or_insert_default().gif_playback = Some(true);
        assert_eq!((describe(&m).as_deref(), picture(&m).0), (Some("GIF"), Kind::Video));
    }

    #[test]
    fn phone_lists_it_as_a_desktop_app_named_waless() {
        let props = linked_as();
        assert_eq!(props.os.as_deref(), Some("Waless"));
        assert_eq!(props.platform_type, Some(wa::device_props::PlatformType::DESKTOP));
    }

    #[test]
    fn phone_numbers_need_a_country_code() {
        assert_eq!(phone_number(" +62 812-3456-7890").as_deref(), Ok("6281234567890"));
        assert_eq!(phone_number("0062 812 3456 7890").as_deref(), Ok("6281234567890"));
        assert!(["", "0812 3456 7890", "62 81", "1234567890123456"].iter().all(|n| phone_number(n).is_err()));
    }

    #[test]
    fn a_connection_never_leaves_its_folder() {
        use crate::settings::folder;
        let runtime = runtime(3).unwrap();
        let (task, blocking) = runtime.block_on(async { (tokio::spawn(async { data_dir() }).await.unwrap(), tokio::task::spawn_blocking(data_dir).await.unwrap()) });
        assert_eq!((task, blocking), (folder(3), folder(3)));
        assert_eq!(data_dir(), folder(0));
    }

    #[test]
    fn knows_when_a_message_is_for_me() {
        let me = ["628123:7@s.whatsapp.net", "9988@lid"].map(|jid| jid.parse::<Jid>().ok());
        let mut m = wa::Message::text("x");
        assert!(!to_me(&me, &m));
        let body = m.extended_text_message.get_or_insert_default();
        body.context_info.get_or_insert_default().mentioned_jid = vec!["1@lid".into(), "628124@s.whatsapp.net".into()];
        assert!(!to_me(&me, &m));
        for jid in ["9988@lid", "628123@s.whatsapp.net"] {
            m.extended_text_message.get_or_insert_default().context_info.get_or_insert_default().mentioned_jid = vec![jid.into()];
            assert!(to_me(&me, &m), "{jid}");
        }
        let context = m.extended_text_message.get_or_insert_default().context_info.get_or_insert_default();
        context.mentioned_jid.clear();
        context.participant = Some("9988@lid".into());
        assert!(!to_me(&me, &m), "nothing is quoted");
        *m.extended_text_message.get_or_insert_default().context_info.get_or_insert_default().quoted_message.get_or_insert_default() = wa::Message::text("mine");
        assert!(to_me(&me, &m));
    }

    #[test]
    fn a_cleared_chat_ends_at_its_last_message() {
        let mut range = wa::sync_action_value::SyncActionMessageRange::default();
        assert_eq!((covers(None, 50), covers(Some(&range), 50)), (50, 50));
        range.last_message_timestamp = Some(40);
        assert_eq!(covers(Some(&range), 50), 40);
        range.last_message_timestamp = Some(1_700_000_000_123);
        assert_eq!(covers(Some(&range), 50), 1_700_000_000);
    }

    #[test]
    fn an_edited_caption_is_what_gets_forwarded() {
        let mut m = wa::Message::default();
        m.image_message.get_or_insert_default().caption = Some("Meet at 7".into());
        let again = wa::Message::decode_from_slice(&recaption(&m.encode_to_vec(), Some("Meet at 8")).unwrap()).unwrap();
        assert_eq!(again.get_caption(), Some("Meet at 8"));
        assert!(recaption(&wa::Message::text("hi").encode_to_vec(), Some("x")).is_none());
    }

    #[test]
    fn ids_are_unique() {
        assert_ne!(new_id(), new_id());
        assert_eq!(new_id().len(), 22);
    }
}
