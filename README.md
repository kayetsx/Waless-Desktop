<p align="center">
  <img src="assets/readme/logo.svg" alt="Waless logo" width="88" height="88">
</p>

<h1 align="center">Waless</h1>

<p align="center"><strong>Your WhatsApp chats, light and in your own colors.</strong><br>A native Windows app, with no browser inside.</p>

<p align="center">
  <a href="https://github.com/kayetsx/Waless-Desktop/releases/latest"><strong>Download</strong></a> ·
  <a href="#link-your-phone">Link your phone</a> ·
  <a href="#shortcuts">Shortcuts</a> ·
  <a href="https://github.com/kayetsx/Waless-Desktop/issues">Report a problem</a>
</p>

<p align="center">
  <a href="Cargo.toml"><img src="https://img.shields.io/badge/Built_with-Rust-5b3fd6" alt="Built with Rust"></a>
  <a href="https://github.com/kayetsx/Waless-Desktop/releases/latest"><img src="https://img.shields.io/badge/Windows-10_%C2%B7_11-24292f" alt="Windows 10 and 11"></a>
  <a href="https://github.com/kayetsx/Waless-Desktop/releases/latest"><img src="https://img.shields.io/github/v/release/kayetsx/Waless-Desktop?label=Release&color=5b3fd6" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-5b3fd6" alt="MIT license"></a>
</p>

Waless is a WhatsApp client written in Rust with [iced](https://github.com/iced-rs/iced). It links to your phone as a companion device through [whatsapp-rust](https://crates.io/crates/whatsapp-rust).

<p align="center">
  <a href="https://github.com/kayetsx/Waless-Desktop/releases/latest/download/waless-demo.mp4"><img src="assets/readme/demo.gif" alt="A short film of Waless: quick replies, ticks, the Waiting list, blur, themes and the small window. All chats are made up."></a>
  <br><a href="https://github.com/kayetsx/Waless-Desktop/releases/latest/download/waless-demo.mp4">Watch it in full quality, with music</a>
</p>

[Features](#what-you-can-do) · [Install](#install) · [Link your phone](#link-your-phone) · [Your data](#your-data) · [Build](#build)

> [!WARNING]
> Waless is unofficial and is not affiliated with WhatsApp or Meta. WhatsApp may restrict accounts that use unofficial clients. Use it at your own risk.

## Light on memory

<p align="center"><img src="assets/readme/memory.png" alt="Windows Task Manager showing Waless with 27.5 MB of memory and 0% CPU"></p>

Waless used **27.5 MB** in Task Manager on our PC, idle, with one linked account. It uses more while you scroll through chats and photos.

## What you can do

<picture>
  <source media="(prefers-color-scheme: light)" srcset="assets/readme/light.png">
  <img src="assets/readme/dark.png" alt="Waless with a list of chats and an open group chat: a photo with reactions, a quoted reply, ticks and a private note. All chats are made up.">
</picture>

| Feature | What it does |
|---|---|
| **Messages** | Select and copy text, open links, start a chat from a `wa.me` link, and send text, replies, edits, reactions, forwards, photos, videos, files, contacts, polls, stickers and GIFs. Star and pin messages. |
| **Ticks** | A clock while a message waits, one tick when sent, two when delivered, two blue ones when read. In a group: when everyone has read it. |
| **Your chats** | Direct chats, groups, communities, status, archive, pins, favorites and lists. |
| **Several accounts** | Link more than one WhatsApp account, and see the new messages of all of them in one list. |
| **Themes** | Light, Dark, Midnight, Forest or your own colors, also for one account or one chat. |
| **On your desktop** | Stay in the tray with notifications, use keyboard shortcuts, or keep one chat in a small window on top. |

### Extra tools

| Feature | What it does |
|---|---|
| **Waiting** | Shows who still needs an answer from you, and who has not answered you. |
| **Catch-up** | In a busy group, shows only mentions, answers to you, links, files, polls and popular messages. |
| **Reminders** | Brings a message back in an hour, tonight or tomorrow, while Waless is running. |
| **Private notes** | Keeps a note at the top of a chat. It is never sent. |
| **Finder** | Finds files, photos, videos and links in all chats, by name, person or date. |
| **Focus mode** | Lets only your favorites notify you for an hour or two, then shows what you missed. |
| **Blur** | Hides names and messages until you point at them. |
| **Quick replies** | Type `/address` to fill in a saved text. You still press Send. |
| **Statistics** | Who you talk to most, your busiest hours and emoji, counted only on your PC. |

Not there yet: calls and voice notes. Poll results open only on your phone.

## Install

1. Download the newest `Waless-setup` file from [Releases](https://github.com/kayetsx/Waless-Desktop/releases/latest) and open it. It needs 64-bit Windows 10 or 11, and no administrator. To open Waless later, type `waless` or `whatsapp` in Windows search.
2. The installer is not signed, so Windows may show a blue warning. Choose **More info > Run anyway** if you trust it.

## Link your phone

1. Open Waless. It shows a QR code.
2. On your phone, open **WhatsApp > Linked devices > Link a device** and scan the code. Or choose **Use a phone number instead** in Waless and type the code it shows on your phone.
3. Your recent chats arrive from the phone.

To add another account, open **Settings > Account > Add another account**.

## Shortcuts

| Keys | Action |
|---|---|
| `Esc` | Close the chat, menu or photo |
| `Ctrl+V` | Paste a photo or video |
| `Alt+A` | Attach a photo or video |
| `Alt+K` | Search |
| `Alt+R` | Reply to the last message |
| `Ctrl+Alt+F` | Find files, photos and links |
| `Ctrl+Alt+B` | Blur names and messages |

The full list is in Settings.

## Your data

Chats, settings and the login are stored on your PC in `%LOCALAPPDATA%\Waless`; further accounts have a folder of their own in it (`account-1`, `account-2`, ...). They are not encrypted by Waless, so do not share that folder. GIF search is off until you enter your own free GIPHY key; then your searches go to GIPHY.

## Build

You need [Rust](https://rustup.rs) and [MinGW-w64](https://www.mingw-w64.org) with `gcc` and `windres` on your `PATH`. `rust-toolchain.toml` picks the right Rust toolchain.

```sh
git clone https://github.com/kayetsx/Waless-Desktop.git
cd Waless-Desktop
cargo build --release
```

Then run `target\release\waless.exe`. To look around without a WhatsApp account, add `--demo`.

Run the tests with `cargo test`. To make the installer, install [Inno Setup 6](https://jrsoftware.org/isinfo.php) and run `ISCC installer\waless.iss` after the release build. The result is in `target\installer`.

## Credits

Waless uses [whatsapp-rust](https://crates.io/crates/whatsapp-rust), [iced](https://github.com/iced-rs/iced) (`vendor/iced_tiny_skia` is a changed copy, under its [MIT license](vendor/iced_tiny_skia/LICENSE)) and the Noto Emoji font, under [its own license](assets/emoji-license.txt). WhatsApp is a trademark of WhatsApp LLC.

Waless itself is under the [MIT License](LICENSE).
