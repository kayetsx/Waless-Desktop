# Waless

![Rust](https://img.shields.io/badge/Rust-2024-orange?logo=rust)
![Windows](https://img.shields.io/badge/Windows-10%20%2F%2011-0078D6)
![UI: iced](https://img.shields.io/badge/UI-iced%200.14-3645FF)
![Status: early](https://img.shields.io/badge/status-early-yellow)

A light, native Windows client for your own WhatsApp chats, written in Rust. No browser inside, low RAM use, and themes you can change.

> [!WARNING]
> Waless is unofficial and is not affiliated with WhatsApp or Meta. It uses an unofficial library, and WhatsApp may restrict accounts that use unofficial clients. Use it at your own risk.

## Features

- **Chats:** direct chats, groups, communities, archive, pins, favorites and lists
- **Messages:** replies, reactions, forwarding, stars, pins, edits and deletes
- **Media:** photos, videos, moving stickers and GIFs (GIF search needs your own free GIPHY key)
- **Status:** view and post
- **Themes:** Light, Dark and Midnight, or your own colors
- **Windows:** tray icon, notifications and keyboard shortcuts

Calls and voice notes are not supported. Use your phone for those.

## Build

You need [Rust](https://rustup.rs) and [MinGW-w64](https://www.mingw-w64.org) with `gcc` and `windres` on your `PATH`. `rust-toolchain.toml` picks the right Rust toolchain.

```sh
git clone https://github.com/kayetsx/waless.git
cd waless
cargo build --release
```

Then run `target\release\waless.exe`. On your phone, open **WhatsApp > Linked devices > Link a device** and scan the QR code.

Run the tests with `cargo test`.

## Your data

Chats, settings and the login are stored on your PC in `%LOCALAPPDATA%\Waless`. They are not encrypted by Waless, so do not share that folder. GIF searches are sent to GIPHY.

## Shortcuts

| Keys | Action |
|------|--------|
| `Esc` | Close the chat, menu or photo |
| `Ctrl+V` | Paste a photo or video |
| `Alt+A` | Attach a photo or video |
| `Alt+K` | Search |
| `Alt+R` | Reply to the last message |

The full list is in Settings.

## Credits

- [whatsapp-rust](https://crates.io/crates/whatsapp-rust): the WhatsApp connection
- [iced](https://github.com/iced-rs/iced): the window. `vendor/iced_tiny_skia` is a changed copy, under its [MIT license](vendor/iced_tiny_skia/LICENSE)
- Noto Emoji: the emoji font, under [its own license](assets/emoji-license.txt)
