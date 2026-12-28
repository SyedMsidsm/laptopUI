<p align="center"><img src="brand/github/header.png" alt="Quanta" width="100%"></p>

# Quanta

A calm, light space desktop for Windows 11: moving stars, a clock with the weather, the games you play most, and one thin strip on the left in place of the taskbar. One program, written in Rust, with no web technology and no ready-made UI kit.

> **Early and personal.** Quanta was built for one laptop (Windows 11, build 26200, one 1080p screen). It hides the Windows taskbar while it runs and brings it back when it ends. Try it on a computer where a surprise is no problem.

## What it has

- **Strip:** open and pinned apps with live previews, menus, download bars and number signs. A sign shows which app uses the microphone or the camera. Other screens get a strip too.
- **Start and search:** apps, files, text inside documents, settings and sums. Groups of pinned apps, recent files, and a picture of the file you point at.
- **Windows and desktops:** its own Alt+Tab, Win+Tab and side-by-side layouts.
- **Time:** the month, notifications, do not disturb and focus time.
- **Folders and files:** groups for what lies on the desktop, and any folder or drive. Rename, copy, move and delete, with Undo.
- **Quick settings:** sound for each app, microphone, Wi-Fi, Bluetooth, hotspot, battery saver, night light, second screen.
- **Tools:** clipboard history, teleprompter that follows your voice, task manager with 30 days of history, file converter (pictures, PDF, Office, video, sound), mouse pointers, screenshots, screen recording, emoji, Run box, downloads from YouTube and Instagram.

## Build it

You need [Rust](https://rustup.rs) with the MSVC tools.

```powershell
cargo build --release
```

Start it:

```powershell
.\target\release\quanta.exe
```

Turn it off, and the Windows taskbar comes back:

```powershell
.\target\release\quanta.exe off
```

## What stays the same

- **Your files stay yours.** Delete means Recycle Bin, and the converter always makes a new file.
- **Private.** There is no account and nothing is measured. The weather comes from [Open-Meteo](https://open-meteo.com), and only the place of the city you chose is sent. The hours of your games are read from Steam's own file on your laptop, and stay there. A download goes to YouTube or Instagram, only when you click it, without your login. "Search the web" opens your own browser.
- **Safe to stop.** A second small process waits. If the desktop crashes, it puts the taskbar, the keys and the pointers back.

## Good to know

- English and Urdu work everywhere, also right to left.
- Converting Office files to PDF needs Microsoft Office.
- Downloads need [yt-dlp](https://github.com/yt-dlp/yt-dlp) and FFmpeg: `winget install yt-dlp.yt-dlp`. Only download what you may save.
- The program is not signed, so Windows may warn you.
- The password box, the question for admin rights and Windows' own Settings app stay as Windows made them.

How it is built, with all measured numbers: [docs/quanta-design.md](docs/quanta-design.md). Icon rules: [ICONS.md](ICONS.md). Logo files: [brand/](brand/README.md).

## Licence

[MIT](LICENSE). You may use, change and pass on the code, as long as the licence text stays with it.
