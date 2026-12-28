<p align="center"><img src="assets/icon.png" width="128" height="128" alt="Carbon icon" /></p>
<h1 align="center">Carbon</h1>
<p align="center"><strong>A fast clipboard manager for Windows that keeps your history on your PC.</strong></p>
<p align="center">
  <a href="https://github.com/sanirudh17/Carbon/releases/latest"><img src="https://img.shields.io/github/v/release/sanirudh17/Carbon?label=download&color=3a3a3a" alt="Latest release" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-3a3a3a.svg" alt="License: MIT" /></a>
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-3a3a3a.svg" alt="Windows 10 and 11" />
</p>

![The quick overlay](docs/overlay.png)

Press a shortcut, find anything you copied, press Enter. Carbon keeps text, code, links, images, files, colors and formatted text, and it has no account, no cloud and no telemetry.

Version 1.0 is a complete rewrite in Rust with [Rune](https://github.com/anomalyco/rune). It runs without a browser inside.

## Install

Download the installer from [Releases](https://github.com/sanirudh17/Carbon/releases/latest) and run it. It needs 64-bit Windows 10 or 11.

The installer has no paid Windows certificate, so SmartScreen may say "Windows protected your PC". Choose **More info**, then **Run anyway**. Updates are signed with Carbon's own key and checked before they run.

**Coming from 0.1?** Carbon offers the update itself. Your clips, favorites, collections, snippets and settings come along, and the old history is copied first. Text recognition is now a separate download: turn it on in Settings, Behavior.

## What it does

**Find and paste**
- The quick overlay opens over any app; the library shows everything, with collections and snippets.
- Search covers the text of clips, file names, text in images and QR codes, and forgives typos.
- Paste as plain text, Markdown, JSON, a table, Base64 and more, or let Carbon fit the paste to the app.
- The paste stack pastes several clips in order. Clips can also be dragged into other apps.
- Quick copies can be merged into one clip, and split again.

**Keep things in order**
- Favorites, collections (with a passcode if you like), and work sessions that gather everything you copy.
- Reminders on a clip, names for clips, and undo after a delete.
- How long clips are kept can be set for each type.

**Snippets**
- Snippets with dates, clipboard contents, questions to fill in and a place for the cursor.
- If you turn it on, a keyword you type in any app is replaced by its snippet.

**Images**
- Text recognition, QR codes, and screenshots of tables turned into real tables, all on your PC.

**Coding agents**
- Agents can search your clips over MCP. This is off until you allow it. Secrets and locked collections are left out, and Settings lists what was read.

![The library](docs/library.png)

## Shortcuts

| Shortcut | Action |
|---|---|
| `Ctrl+Shift+Z` | Quick overlay |
| `Ctrl+Alt+X` | Library |
| `Enter`, `Ctrl+Enter` | Paste, paste as plain text |
| `Shift+Enter` | Add to the paste stack |
| `Ctrl+K` | Everything you can do with a clip |
| `Ctrl+Shift+T` | Text in an image |
| `Ctrl+T` | Remind me |
| `Ctrl+,` | Settings |

Almost all of them can be changed in Settings, Shortcuts.

## Privacy

Everything is kept in `%APPDATA%\com.carbon.clipboard`. Copies that password managers mark as private are not captured, and you can add apps to leave out.

Carbon goes online only to:
- look for a new version on GitHub, and download it when you ask;
- download text recognition, when you turn it on;
- fetch pictures that are part of formatted text you copied from the web.

An agent you allow to read clips sends what it reads to the company behind it.

## Build it yourself

You need [Rust](https://rustup.rs/), the Microsoft C++ Build Tools, Git with Git Bash, and [NSIS](https://nsis.sourceforge.io/) for the installer.

```sh
git clone https://github.com/sanirudh17/Carbon && cd Carbon
sh scripts/rune.sh       # gets the exact version of Rune that Carbon uses
sh scripts/alltests.sh   # unit tests
sh scripts/release.sh    # the app, and its installer in dist/
```

| Folder | What is in it |
|---|---|
| `src/` | The windows and everything you see |
| `engine/` | Capture, history, search, paste, snippets, text recognition |
| `installer/` | The installer |
| `scripts/` | Build scripts, and tests that use the app on a hidden desktop |

The last version made with Tauri is in the [`tauri`](https://github.com/sanirudh17/Carbon/tree/tauri) branch. Don't open it on a history that 1.0 has used: it can delete older clips.

## License

[MIT](LICENSE). Carbon uses [Rune](https://github.com/anomalyco/rune) (MIT), the Geist and Schibsted Grotesk fonts (OFL), and PP-OCR with ONNX Runtime for text recognition.
