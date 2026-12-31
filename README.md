<p align="center"><img src="brand/github/header.png" alt="Quanta" width="100%"></p>

# Quanta

A calm, light space desktop for Windows 11: moving stars or a space scene, a clock with the weather, the games you play most, live cards for space, code and news, and one thin strip on the left in place of the taskbar. One program, written in Rust, with no web technology and no ready-made UI kit.

> **Early and personal.** Quanta was built for one laptop (Windows 11, build 26200, one 1080p screen). It hides the Windows taskbar while it runs and brings it back when it ends. Try it on a computer where a surprise is no problem.

## What it has

- **Notch:** a small pill at the top of the screen. It shows your focus time, the running film or how fast a download is, and grows into the clipboard, a shelf for files, today's downloads with a field for a link, the volume of each app, timer and reminders, and the screen recorder.
- **Voice assistant:** hold Win+Q, talk, let go. Or tap Win+Q and type. It opens apps and folders, moves windows, changes volume and brightness, starts focus time, sets reminders, finds files and more. It asks before it deletes, ends or shuts down anything. English only. Its own window, "Quanta voice", shows what you used and holds your choices.
- **Backgrounds:** the stars, or one of four moving space scenes: a sunrise over a planet, a black hole, a night of meteors, a nebula. They stop when a window covers them, and on battery.
- **Live cards:** a retro machine at the bottom of the screen with NASA's pictures of the day and the next close asteroid. Below your games, the repos that boom on GitHub this week with their skills, and news from India, the world and technology. Turn the wheel over them for more. No key and no account. Each card can be switched off.
- **Strip:** open and pinned apps with live previews, menus, download bars and number signs. A sign shows which app uses the microphone or the camera. Other screens get a strip too.
- **Start and search:** apps, files, text inside documents, settings and sums. Groups of pinned apps, recent files, and a picture of the file you point at.
- **Windows and desktops:** its own Alt+Tab, Win+Tab and side-by-side layouts.
- **Time:** the month, notifications, do not disturb and focus time.
- **Folders and files:** groups for what lies on the desktop, and any folder or drive. Rename, copy, move and delete, with Undo.
- **Quick settings:** sound for each app, microphone, Wi-Fi, Bluetooth, hotspot, battery saver, night light, second screen.
- **Tools:** clipboard history, teleprompter that follows your voice, task manager with 30 days of history, file converter (pictures, PDF, Office, video, sound), mouse pointers, screenshots, screen recording, emoji, Run box, downloads.

## Downloads

- **Any file from a link.** Copy it and press Win+V, paste it into Start, or paste or drop it into the Downloads tab of the notch. A card shows the name, the size, where it comes from and the folder, before anything is saved.
- **In up to eight parts** when the server allows it. Pause and go on. After a lost connection it goes on by itself, and after a restart too. It first checks that the file on the server is still the same.
- **The notch shows the speed**, also for your browser's downloads.
- **YouTube and Instagram** go through yt-dlp, as before.
- **Torrents** are handed to [Prism Download Manager](https://github.com/FortoGraphy/prism-download-manager), when you have it and press the button.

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
- **Private.** There is no account and nothing is measured. The weather comes from [Open-Meteo](https://open-meteo.com), and only the place of the city you chose is sent. The hours of your games are read from Steam's own file on your laptop, and stay there. The live cards read public pages of [NASA](https://www.nasa.gov/image-of-the-day/), [JPL](https://ssd-api.jpl.nasa.gov/doc/cad.html), [GitHub Trending](https://github.com/trending?since=weekly) and [The Hindu](https://www.thehindu.com/rssfeeds/), without a login. A card that is switched off asks for nothing. A download asks only the server of your link, and only when you press Enter or Download. It never uses your cookies or logins, marks the file as coming from the internet and never opens it by itself. The list of what you downloaded holds no links. "Search the web" opens your own browser. The voice assistant turns your voice into text on your laptop, and never saves or sends the sound. Simple commands stay on the laptop too. Only a sentence it does not understand goes as text to GLM at [Adaption Labs](https://adaptionlabs.ai), and only when you put in your own key. Windows keeps that key locked for your account.
- **Safe to stop.** A second small process waits. If the desktop crashes, it puts the taskbar, the keys and the pointers back.

## Good to know

- English and Urdu work everywhere, also right to left.
- Converting Office files to PDF needs Microsoft Office.
- YouTube and Instagram need [yt-dlp](https://github.com/yt-dlp/yt-dlp) and FFmpeg: `winget install yt-dlp.yt-dlp`. Other files need nothing. Only download what you may save.
- Torrents need Prism, with Settings, MCP & CLI, "Let AI agents and scripts use Prism" switched on. This part has only been tried with a stand-in, not with Prism itself.
- To hear you, the voice assistant uses the speech engine and the model of the free program [Handy](https://handy.computer). Without them you can still type.
- The program is not signed, so Windows may warn you.
- The password box, the question for admin rights and Windows' own Settings app stay as Windows made them.

How it is built, with all measured numbers: [docs/quanta-design.md](docs/quanta-design.md). Icon rules: [ICONS.md](ICONS.md). Logo files: [brand/](brand/README.md).

## Licence

[MIT](LICENSE). You may use, change and pass on the code, as long as the licence text stays with it.
