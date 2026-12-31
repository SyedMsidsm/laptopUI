# Quanta: design for the build

25 December 2026. Status: **you said yes on 25 December 2026**. Tests 1 and 2 of 5 in section 4 work. Test 3 works only in part. Test 4 works. Test 5 works in File Explorer.

How it looks is already agreed: the "Quanta design" page, with copies in `design/`, icon rules in `ICONS.md` and the logo in `brand/`. This doc says how it gets built.

## 1. What it is

A calm space desktop for your Windows laptop: moving stars, a clock with the weather and your games, one strip on the left, and your own Start, folders, clipboard, teleprompter, task manager, converter, pointer and downloads.

**These must always be true:**

1. **Light.** Under 80 MB in Task Manager while no panel is open (50 MB until step 7; you raised it on 26 December 2026). The stars stop when a window covers them, and everything rests during full-screen games.
2. **Safe.** If Quanta stops or crashes, the Windows taskbar, keys and pointers come back by themselves. There is one off switch.
3. **Your files stay yours.** Folders are only groups, so no file moves. The converter always makes a new file.
4. **Private.** Everything works offline. Only the weather uses the internet, and it sends only the place of your city.
5. **Two languages.** English and Urdu work everywhere, also right to left. You took Arabic out on 25 December 2026.

**Not in it:** a music player (only back, play and next for what already plays), Smart Island, Edge Light, Retro Look, animated taskbars and web technology. The voice assistant came later, see the end.

## 2. How it is built

| Way | Good | Bad |
| --- | --- | --- |
| A. One program that does everything all the time | Simple | Heavy jobs fill the memory, and one crash stops all |
| **B. One small program, with helpers that start for a job and then end (my pick)** | Light at rest. A bad file can only crash its helper | A little more work between the parts |
| C. A separate program for each tool | Tools cannot disturb each other | Slower to open, more memory, seven programs to look after |

It is one file, `quanta.exe`, written in Rust. It runs in four roles:

| Role | When it runs | What it does |
| --- | --- | --- |
| Desktop | Always | Stars, clock, games, strip, keys, all panels. Saves the clipboard and the task history |
| Guard | Always, tiny | Waits. If the desktop role dies, it brings back the taskbar and pointers |
| Worker | Only during a job | Converts files, follows your voice, downloads |
| Admin | Only when needed | Two fixed jobs: end parts of Windows, measure network per app |

- **Admin rights:** Windows asks you once, at setup. The program sits in Program Files, so other programs cannot swap it.
- **Drawing:** Windows' own graphics and text (Direct2D and DirectWrite), with no ready-made UI kit. An empty test used 8 MB, and Windows already shapes Urdu text. The price: we make our own buttons, lists and text boxes, and must also make them readable for screen readers.
- **Your data:** in one Quanta folder in your Windows account. Removing Quanta puts Windows back as it was and asks if your data should go too.

## 3. How each piece works

| Piece | How |
| --- | --- |
| Stars, clock and games | Our own window at the very back, over the desktop icons. Your icons and wallpaper are not touched. Every other screen gets stars, and since step 8 a strip with its own windows and the time |
| Strip | The Windows taskbar is hidden and hidden again when Windows shows it. The old state is saved first |
| Start search | A list of all file names on disk, read only while Start is open. Text inside documents comes from Windows' own search |
| Folders | A small list of groups. New files on the desktop show up by themselves |
| Clipboard | Saved on disk and locked with a key that Windows keeps for your account. Keeps everything until you delete it. The Delete button deletes all except pinned, or only the copies you choose. Pause button |
| Notch | One small window at the top middle that is always there. The pill, the voice assistant and the tools all grow out of the same place. Around the pill the windows below keep the mouse |
| Voice assistant | A helper program listens only while you hold Win+Q, writes down what you said on this laptop, and ends. Simple sentences are understood here. The others go to GLM as text, with your own key |
| Teleprompter | Moves at your own learned speed while you talk, stops when you stop, and the mouse wheel puts it right. Hidden from people when you share your screen |
| Task manager | Asks Windows for the numbers directly. One line of history every 5 minutes, about 2 to 3 MB for 30 days. End task asks the app to close first |
| Converter | Rust libraries for PDF, pictures, text and EPUB. Office files to PDF use your installed Office. Without Office, those choices do not show. Video and sound use the parts that Windows already has, and the graphics chip |
| Downloads | Any file: Quanta's own helper program with Windows' WinHTTP, up to 8 parts. YouTube and Instagram: yt-dlp and FFmpeg, which have to be on the laptop already, with their own settings switched off. Photos of Instagram are fetched by Quanta itself. Torrents: Prism's helper program, if Prism is installed |
| Pointer | Given to Windows for this session only, so it costs almost nothing while running and Windows' own settings never change |
| Weather | Open-Meteo: free for non-commercial use, no account, and it must be named in the app. One question gives the weather now, five days, sunrise and sunset |
| Live cards | Public feeds, no key: NASA's Image of the Day, close asteroids from JPL, GitHub Trending of this week, three feeds of The Hindu. Each service has its own thread |
| Games | Steam's own files on this laptop, no login: hours from `localconfig.vdf`, names and pictures from its cache. Other games are the ones Windows' Game Bar knows. Quanta counts their minutes itself, while their window is in front |

## 4. Risky parts: tested first

Five small throwaway tests, before the real build. If one fails, the plan has another way.

| # | Test | If it fails |
| --- | --- | --- |
| 1 | Hide the taskbar, show the small tray icons, and get everything back after a crash | Keep the Windows taskbar on auto-hide at the bottom, for the tray icons only |
| 2 | Windows key, Win+V and Ctrl+Shift+Esc open our panels | Use other keys. The mouse always works |
| 3 | Follow your voice in English and Urdu | Steady speed, and the mouse wheel |
| 4 | Search every file name on the laptop, fast and with little memory | Your own files first, the rest slower |
| 5 | Notice a file you drag in another program, and the shake | The ring opens over the stars and from the right-click menus only |

What I know so far: your laptop has offline Windows speech for English only, not for Urdu. So test 3 first tries the rhythm of the voice, which needs no language.

**Test 1, done on 25 December 2026: it works.** No other plan needed.

| What | Result |
| --- | --- |
| Hide the taskbar | 44 ms at start. When it was shown again, it was hidden in 5 ms |
| Quanta ends, or crashes | The taskbar is back in 7 ms, same place and same setting |
| The guard is killed | A new guard starts by itself and still brings the taskbar back |
| Both killed in the same moment | The taskbar stays away until Quanta starts again, or you sign in again |
| Small tray icons | 11 of 12 came by themselves, with picture and name. Java's updater did not |

For the build: find icons that stay silent through Windows' own list of tray icons (NotifyIconSettings), and drop icons whose window is gone.

Not tested yet: clicking a tray icon, the Start of Windows showing the hidden taskbar, Explorer starting again, a second screen, and a taskbar that is always visible (yours hides itself).

**Test 2, done on 25 December 2026: it works.** No other keys needed.

| What | Result |
| --- | --- |
| Windows key, Win+V, Ctrl+Shift+Esc | Each opens our own panel at once, ready to type. Nothing of Windows opens |
| Win with another key | Still reaches its own program |
| 20 fast taps of the Windows key | None lost, and the key never sticks |
| Our window is busy for 1.5 seconds | The key waits for us, and Start of Windows stays closed |
| Quanta crashes while the Windows key is held | The key does not stick, and it opens the Start of Windows again |
| Close with Esc | Failed at first: another program on the laptop takes Esc away. Works since Quanta catches Esc itself while a panel is open |

For the build: the key catcher gets its own thread, so slow drawing never holds up the keyboard.

Not tested yet: real fingers (a program pressed the keys), and a window with admin rights in front. There Windows keeps our keys from us, so the Windows key would open the Start of Windows.

**Test 3, done on 25 December 2026: it works only in part.** The rhythm of the voice shows when you talk and when you stop. It does not show for sure where you are in the text.

| What | Result |
| --- | --- |
| You stop for 5 seconds | The text would move for only 0.3 seconds |
| Urdu, speed learned from one short sentence | 26 to 29 words off after three more parts |
| Urdu, speed learned from 14 seconds of reading | Up to 13 words off after three more parts |
| Urdu, speed learned from another 15 seconds | At most 1.4 words off after one more part |
| English, speed learned from 9 seconds | 1.4 to 3.1 words off after one more part |
| Jump to the sentence end when you pause | Not safe: it often picks the wrong sentence |

This is one reader and one reading. In English only the last two parts could be used.

**You chose this on 25 December 2026:** the text moves at your own learned speed while you talk, stops when you stop, and the mouse wheel puts it right. Each time you do that, it learns your speed better. Not chosen: a speech program that knows Urdu. It would follow the words, but needs a big download and more memory while you read.

**Test 4, done on 25 December 2026: it works, and it needs no admin rights.**

| What | Result |
| --- | --- |
| List every name on the laptop | 3.36 million files in 813,000 folders. 100 seconds the first time, 28 seconds the second time with 8 threads |
| Search while you type | About 0.16 seconds for each letter, with the full paths |
| Memory | 9 to 15 MB while searching, 44 MB for the short listing job, 107 MB on disk |
| A new, renamed or deleted file | Noticed in under 1 ms, with almost no load |
| Changes while Quanta was off | Windows keeps a diary of changed folders. It went back 3.4 hours |
| Not visible without admin rights | 101 folders, protected by Windows |

For the build:

1. A helper lists everything once, calmly in the background. After that Quanta only follows the changes.
2. At start, Quanta lists again only the folders in the diary. If the diary does not go back far enough, it lists everything again.
3. About half of all files are inside node_modules, .git and build folders. Search shows them last.

Not tested yet: the listing in calm mode, a search right after the laptop starts, and the whole catch-up at start.

**Test 5, done on 25 December 2026: it works in File Explorer.** A program moved the mouse and dragged one test file.

| What | Result |
| --- | --- |
| A file is dragged in File Explorer | Noticed 6 of 6 times |
| A quick or gentle shake | Noticed 4 of 4 times. The ring shows 4 to 10 ms later |
| Calm carrying, slow to and fro, a shake without a file | No ring, as it should be |
| Letting go on the ring | The ring gets the file. It was not opened or moved |
| A shake by hand, in a 5 minute live try | Noticed 2 of 2 times, and the ring got the file both times |
| Load | 47 ms of processor time in 5 minutes, 2 MB of memory |

For the build:

1. Windows tells Quanta when the small drag picture shows. Only then does Quanta read the mouse position, until you let go. No mouse hook is needed.
2. At a shake, a nearly invisible window opens under the mouse. Windows tells it whether the drag holds a file. Only then does the ring show.
3. The ring must wait half a second after the button is up, because Windows hands over the file a little later.

Not tested yet: normal dragging by hand without a shake, other programs such as a browser, and programs with admin rights.

## 5. Build order

You can use each step before the next one starts, and each step needs your ok.

| Step | What you get |
| --- | --- |
| 1 | Desktop: stars, watch, strip, quick settings, guard, off switch |
| 2 | Start with search, and folders |
| 3 | Clipboard and teleprompter |
| 4 | Task manager |
| 5 | Converter and pointer |
| 6 | X on the previews, right-click menu, Settings, first start, weather |
| 7 | Several files at once, teleprompter settings, video and sound, smaller PDFs |
| 8 | Everything that Windows' own desktop has, in Quanta's look ([plan](step-8-plan.md), [comparison](windows-check.md)) |

**A step is done when:**

1. It looks and moves like the design page.
2. Memory and load are measured on your laptop, and the numbers are written down.
3. The taskbar comes back after I stop Quanta by force.
4. The parts that could lose data have automatic tests.

**Step 1, built on 25 December 2026.** Start: `target/release/quanta.exe`. Stop: the gear in quick settings, or `quanta.exe off`.

| What | Result |
| --- | --- |
| Memory of its own | 20 to 22 MB, and 1.5 MB for the guard. The goal was under 50 MB |
| Memory as Windows counts it with shared parts | 70 to 74 MB |
| A window covers the screen | 0% processor, 0% graphics |
| Stars moving on the free desktop | About 9.5% of one of 16 cores, so 0.6% of the whole processor, and 5.6% graphics |
| Program file | 0.65 MB |
| Quanta stopped by force | The taskbar is back after 0.14 seconds |
| Guard stopped by force | A new one takes over, and the taskbar still comes back |
| Quanta hangs | The guard ends it, and the taskbar is back after about 25 seconds |
| Both stopped by force in the same moment | The taskbar stays away until Quanta starts again, or `quanta.exe off` |

Left out until step 6: weather and city, start with Windows, the first start card, using the strip by keyboard, and the note about Wallpaper Engine.

Not tested yet: Explorer starting again while Quanta runs, a second screen, Bluetooth headphones, joining a Wi-Fi network with a password, airplane mode, the language button, the mute buttons, and tray icon clicks.

**Step 2, built on 25 December 2026.** The logo or the Windows key opens Start. The button below the logo opens Folders.

| What | Result |
| --- | --- |
| Memory of its own | 26 MB after a start, 38 to 41 MB after using Start and Folders. The goal was under 50 MB |
| Memory as Windows counts it with shared parts | 90 to 121 MB |
| A window covers the screen | About 0% processor, 0% graphics |
| Start open, nobody typing | 5.7% of one of 16 cores, 1.4% graphics |
| List every name on the laptop, calmly | 147 seconds when nothing else runs, 264 seconds during my tests |
| The list on disk | 126 MB |
| Search in all file names | 0.10 to 0.13 seconds for each letter |
| A new, renamed or deleted file | Search knows it the next time Start opens |
| Program file | 1 MB |
| Quanta stopped by force | The taskbar is back after 0.21 seconds |

How it works:

1. The groups in Folders are only a list. Grouping never moves a real file.
2. "Move to Recycle Bin" uses the real Recycle Bin of Windows, and Undo restores the file from there. An automatic test does this with a file and a full folder.
3. "Empty Recycle Bin" always asks first.
4. With "Search the whole laptop" off, the list holds only your own files.
5. When an app fits what you type, it is always the first result, above any file. So Enter never opens a file by accident while an app fits.

Left out until later: putting a folder on the strip, and marking text with the mouse in the search box. "Uninstall" opens the Installed apps page of Windows.

Not tested yet: Sleep, Restart, Shut down, Sign out, Lock and Uninstall for real, "Delete" in the Empty question, a window with admin rights in front (then the Start of Windows opens), a second screen, and a file from a USB stick, which has no Recycle Bin.

**Step 3, built on 25 December 2026.** The clipboard opens with Win+V, at the middle of the top edge, or from Start. The teleprompter opens from the strip or from Start.

| What | Result |
| --- | --- |
| Memory of its own | 26 MB after a start, 28 to 29 MB with 18 copies or the teleprompter open. The voice helper adds 2 MB while it listens. The goal was under 50 MB |
| Memory as Windows counts it with shared parts | 91 to 98 MB |
| A window covers the screen | 0% processor, 0% graphics, about 10 seconds after a start |
| Clipboard open | 0% processor, 0% graphics |
| Teleprompter follows a voice | 5.6% of one of 16 cores, 2.6% graphics |
| Program file | 1.2 MB |
| Quanta stopped by force | The taskbar is back after 0.14 seconds, and the voice helper stops too |
| 18 copies in 5 seconds, 6 of them big pictures | All 18 kept |

How it works:

1. Copies and your script are locked on disk with your Windows account. They stay until you delete them.
2. A copied file is only a link to the file. If you delete the file, the entry stops working.
3. A copy marked as private is skipped. A password you copy from a normal page is saved.
4. The teleprompter starts at 17 letters per second in English and 9 in Urdu, from your own voice test. When you turn it back or forward with the wheel while you talk, it learns.
5. The voice helper sends Quanta only one number, how loud you talk, 20 times per second. No sound is saved.

Left out: the clipboard keeps text without its colours and fonts. Texts over 100,000 bytes cannot be edited, search looks at the first 4,000 letters of a copy, and the right-click menu shows up to 8 groups.

You tried step 3 yourself on 25 December 2026 and said everything works fine.

Not tested by me: muting the microphone while the teleprompter listens, a real video call, Win+V while a window with admin rights is in front (then Windows gets the keys), and a second screen. My own voice tests used the loudness numbers of your recordings.

**Step 4 is built** (25 December 2026). The task manager opens with the rings on the strip, from Start and with Ctrl+Shift+Esc.

| What | Result |
| --- | --- |
| Memory of its own | 31 MB at rest, 38 to 45 MB with the task manager open. The goal was under 50 MB |
| Memory as Windows counts it with shared parts | 97 to 111 MB |
| Nothing open | 0 to 0.4% of one of 16 cores, 0% graphics |
| Task manager open | 12 to 15% of one of 16 cores (less than 1% of the laptop), 10% graphics |
| Program file | 1.3 MB |
| A test program that keeps one core busy | Shows 6%, one of 16 cores |
| A test program that writes 20.9 MB/s | Shows 19 MB/s, the average of 5 seconds |
| Quanta stopped by force, with the file chooser open | The taskbar is back after 0.11 seconds, and the chooser closes too |

How it works:

1. It looks every 20 seconds, and every second while the panel is open. Every 5 minutes it saves one line: the highest 20 seconds of each number, and who used it then.
2. The history is one file, `tasks.bin`, with app names, program paths, times and numbers. Lines older than 30 days are deleted. A half-written line after a power cut is left out.
3. "End task" asks the app to close. If it is still there after 5 seconds, or has no window to ask, a question comes with Cancel already chosen.
4. Services and the core of Windows cannot be ended. File Explorer and Quanta ask first.
5. A dropped file is only read by name, and never moved.

Limits: network per app comes from a counter that Windows keeps for its battery page, so it is a close estimate. What Windows does not show without admin rights stands under "Windows and others". For disk use, Windows also counts reading from its own memory, so Quanta scales the apps down to fit the real disk. Apps with the same name share one line, and "End task" ends all of them. The history does not store the number of processes.

Left out until later: single processes, services, start-up apps, and finding what uses a whole folder. The Task Manager of Windows is still in Start.

Not tested by me: ending File Explorer or Quanta from the panel, a file dragged from the real File Explorer (tested with a program of my own), network numbers inside the panel under a big download, a full 30 days of real history (tested with made-up history), and Ctrl+Shift+Esc while a window with admin rights is in front (then Windows opens its own).

**Step 5, part A is built** (25 December 2026): the pointer. It opens from Start.

| What | Result |
| --- | --- |
| Memory of its own | 33 MB at rest, 44 to 45 MB with the panel open. The goal was under 50 MB |
| Nothing open | 0 to 0.8% of one of 16 cores |
| Panel open | 2 to 5% of one of 16 cores, 7% while you point at Busy |
| Program file | 1.4 MB |
| Quanta turned off, stopped by force, or hanging | All 17 Windows pointers are back, the same as before |
| Another program resets the pointers | Quanta's are back within 5 seconds |

How it works:

1. Windows gets the 17 pointers in its memory only. Nothing in its settings changes, so one call, a sign-out or a restart brings yours back. This replaces the first idea of saving them as a Windows pointer scheme.
2. Your drawings are one small text file, `pointer.txt`. Lines that make no sense are left out.
3. Every change shows on the real mouse after 0.15 seconds, and can be undone.
4. Shapes you did not draw follow your normal pointer: its colours, and its arrow.
5. "Any colour" opens three sliders in the panel, not a window of Windows.
6. Windows tells nobody when pointers are reset, so Quanta looks every 5 seconds.

Limits: if the desktop and its guard are both stopped by force at the same moment, Quanta's pointers stay until you start Quanta again, turn it off or sign out. Some programs, such as games and drawing apps, show pointers of their own.

Left out: pointer size (Windows has it), several saved sets, animated drawings, and opening .cur files.

Not tested by me: a second screen with another scale, a bigger pointer size set in Windows, and the pointers after sleep. In one early test a click on Back did nothing. I could not make it happen again in 18 more clicks.

**Step 5, part B is built** (25 December 2026): the converter. It opens as a ring when you shake a file you are dragging, hold it over the stars, carry it out of Folders, or right-click it in Folders or Start and choose Convert. The Converter icon in Start opens an empty ring.

| What | Result |
| --- | --- |
| Memory of its own | 34 MB at rest, 36 MB with the ring open and after use. The helper uses up to 55 MB, only while it works. The goal was under 50 MB at rest |
| Memory as Windows counts it with shared parts | 101 to 109 MB |
| Program file | 11.8 MB. It was 1.4 MB: the parts that read PDF, pictures and Excel are big, but at rest they stay out of memory |
| All 58 conversions with my test files | 57 worked. One picture was refused because it is already small. Every original stayed exactly the same |
| Time | Under 1.5 seconds for most, up to 3.5 seconds when Office has to open |
| Cancel, or the helper stopped by force | The unfinished file is gone. When a whole folder was being made and the helper is stopped by force, its finished files stay |
| Quanta stopped by force during a job | The helper stops too, and the taskbar comes back |

What it can do:

| File | Becomes |
| --- | --- |
| PDF | Word, text, Markdown, EPUB, one picture per page, or split into several PDFs |
| Word | PDF, text, Markdown, EPUB |
| PowerPoint | PDF, one picture per slide, text |
| Excel | PDF, CSV |
| Text and Markdown | PDF, Word, EPUB |
| Pictures (PNG, JPG, WEBP, BMP, GIF, TIFF) | PDF, PNG, JPG, WEBP, SVG, or a smaller file |
| SVG | PDF, PNG, JPG, WEBP |
| Several files | Each of them, or all together as one PDF in the order you choose |

How it works:

1. A second small program does the work and closes afterwards. If it breaks, the ring says so and the unfinished file is removed.
2. The result is written under a temporary name and gets its real name at the end. Windows itself refuses a name that is taken, so nothing is ever replaced: the new file is called "name (2)".
3. Nothing goes online. Word, Excel and PowerPoint open a file read-only, hidden and with macros off. When macros can't be turned off, the file is not opened. Without Office, those choices do not show.
4. Text in a PDF is read with our own code, because the Rust libraries mixed up Urdu. Columns are read one after the other.
5. Shaking: Windows shows a small picture of what you drag. Only then does Quanta watch the mouse, so it costs nothing the rest of the time.

Limits: PDF to Word keeps the words, headings, lists and simple tables, not the exact look, and leaves pictures out. A scanned PDF has no text. Markdown has no pictures. A photo as SVG becomes flat areas of colour, so SVG is best for logos. A moving GIF gives only its first picture. If a document links to pictures on the internet, Office loads them, as when you open it yourself. The ring opens only on the main screen.

Left out then: video and sound, and smaller PDFs. Both came with step 7, part B.

Not tested by me: a real file with macros, EPUB in a real e-book reader, a folder where you may not write, shaking a file in programs other than File Explorer, and a second screen.

**Step 6, built on 25 December 2026.** The last parts of the design, and two things you asked for.

| What | Result |
| --- | --- |
| Memory of its own | 36 MB at rest with weather on, 39 MB after using the menu, Folders and Settings. The goal was under 50 MB |
| Memory as Windows counts it with shared parts | 108 to 116 MB |
| Stars moving on the free desktop | About 10% of one of 16 cores, 3 to 4% graphics |
| Program file | 11.9 MB |
| Automatic tests | 68 pass. All safety tests pass again: the taskbar always comes back |

What is new:

1. **X on the previews.** Hover over an app on the strip: every open window has its own X. It asks the window to close, as its own X does, so a program can still ask whether to save. When Windows does not let Quanta close a window, the window comes to the front instead.
2. **Right mouse button on the stars:** View, Sort by, Refresh, New, Display settings, Personalize, Quanta settings. View and Sort by change how your desktop's things look in Folders, because the stars have no icons. New makes a folder, a text file, or a Word, Excel or PowerPoint file, and never replaces one.
3. **Settings and the first start card:** your city, start with Windows, search the whole laptop. Settings also has the off switch. On the card "Start with Windows" is already on, and it only counts when you press "Start Quanta".
4. **Weather** above the time, from Open-Meteo, in °C, every 30 minutes. While you type a city, the letters go to Open-Meteo to find it. After that only the place of the city is sent. No city means nothing is sent.
5. **The strip by keyboard:** Win+T, then the arrow keys, Enter to open, Esc to leave. Enter on an app with several windows shows its previews, and the arrow keys go on there.
6. **Wallpaper Engine:** a note when Quanta starts, on the first card and in Settings. Quanta never closes it.

Left out: notifications and the calendar stay Windows' own, because Windows gives no safe way to replace them.

Not tested by me: the menu on a second screen, a window of a program that runs as administrator, and weather after hours without internet.

**Two fixes after step 6, 25 December 2026.**

1. **The strip over big windows.** Quanta took a window that reaches past the edges of the screen for a full-screen film, and kept the strip away. That happened with the Claude window. Now only a window without a title bar, or one that fills the screen exactly, counts as a film or a game.
2. **Quanta starts first.** Windows makes the programs in its "Run" list wait, so Quanta came 14 seconds after you signed in. Now a Windows task called "Quanta" starts it at once, without admin rights. Quanta no longer waits for Windows' own taskbar: the stars and the strip come first, and the old taskbar goes as soon as it appears (after 0.04 seconds in a rehearsal on a hidden desktop). Windows' own desktop stays underneath as the safety net.

A task is not in Windows' own list of startup apps, so the switch is in Quanta's Settings.

Not tested by me: this new start at a real sign-in.

**Step 7, part A, built on 25 December 2026.** Several files at once, and a teleprompter you can set up.

| What | Result |
| --- | --- |
| Memory of its own | 39 MB at rest, 48 MB after using Folders, Start, the converter and the teleprompter. The goal was under 50 MB |
| Memory as Windows counts it with shared parts | 105 to 127 MB |
| Program file | 12.0 MB |
| Automatic tests | 75 passed, 2 left out on purpose (they need recordings or measure speed) |

What is new:

1. **Several files at once** in Folders and in Start's search results. Ctrl+click adds one file, Shift+click takes the whole row. Then you see how many there are and can press "Convert". In Folders you can also press "Put in a folder" or "Recycle Bin" at the bottom, or drag them all together. Undo brings all of them back. By keyboard: Ctrl+Enter adds one, Shift+arrows take a row, Esc lets them go.
2. **Several scripts with names.** The list button shows them all. Pasting in the teleprompter makes a new script and keeps the old one. A deleted script can be undone for six seconds. Every script is locked on disk with your Windows account, like before.
3. **Text size and speed:** the "Aa" button. Eight sizes, always three lines, and the box grows with the text. The speed is in words a minute. It still learns when you turn it back or forward while you talk.
4. **Its place:** drag the box where you want it, also to another screen. Near the top edge and near the middle it snaps in. By keyboard: Ctrl+arrows. The size, the speed, the script and the place stay after a restart.

Left out: one size or speed for each script, sorting the list by hand, and changing the colours or the number of lines.

Not tested by me: the box on a second screen (only the sums for it have an automatic test), and a real video call.

**Step 7, part B, built on 25 and 26 December 2026.** Video, sound and smaller PDFs in the converter.

| What | Result |
| --- | --- |
| Memory of its own | 34 MB at rest, 48 MB after using Folders, Start, the converter and the teleprompter. The goal was under 50 MB |
| Memory as Windows counts it with shared parts | 103 to 128 MB |
| The helper, only while it works | 30 MB for a song or an MP4 without loss, 93 to 144 MB for HD video, 340 MB for 4K, 97 to 219 MB for PDFs, up to 920 MB without the graphics chip |
| Program file | 12.0 MB |
| Automatic tests | 79 passed, 2 left out on purpose (they need recordings or measure speed) |
| Speed | A video of 400 MB became 134 MB in 10 seconds with the graphics chip. A scanned PDF of 32 MB became 2.9 MB in 4 seconds |

What it can do now:

| File | Becomes |
| --- | --- |
| Video (MP4, MOV, MKV, AVI, WebM, WMV) | MP4 that plays everywhere, a smaller MP4, or only its sound as MP3 |
| Sound (MP3, WAV, M4A, FLAC, WMA) | MP3, M4A, WAV, FLAC. A song keeps its title, singer and album, and an MP3 also its cover |
| PDF | Also a smaller PDF |

How it works:

1. **Nothing to download.** Quanta uses the video and sound parts that Windows already has, and the graphics chip. When the chip can't do a video, Quanta starts again without it. That is slower and needs more memory.
2. **MP4 without loss.** When the pictures inside already are the common kind (H.264), they are only put into the new file. A film of 4.7 GB took 11 seconds.
3. **Smaller PDF.** Only photos and scans inside shrink. Text, links and chapters stay as they are. At the end Quanta draws the old and the new pages and compares them, up to 20 pages. If they don't look the same, or the file did not get smaller, it says so and makes no new file.
4. **Long jobs.** The laptop does not go to sleep while it works, and your other programs go first. You can drag the small card out of the way. If you choose Convert for another file, the running one goes on and its card comes to you. After a long job the finished card waits until you are back.

Two older mistakes found and repaired on the way: when the laptop was busy, a quick Ctrl+click could open a file instead of selecting it. And Windows kept a little memory for every closed panel that a screen reader had looked at.

Limits: a video keeps only its first sound track and loses its subtitles. Surround sound becomes stereo in MP3, M4A and videos. Very bright videos (HDR) become normal ones. For several files the dial works out the size from the first one. What Windows can't play, Quanta can't convert.

Left out: saving WebM and OGG, WhatsApp voice notes (OPUS), video to GIF, and cutting.

Not tested by me: the AMD graphics chip, a video straight from your phone, and a drive that gets full while it works. One rare kind of video (VP9 with 10 bits that does not name its colours) gets a little too bright. PDFs with the newest kind of lock are made smaller without the comparison, because Windows can't draw them.

**Step 8, built on 26 December 2026.** Everything that Windows' own desktop has, in Quanta's look. The full list is in [windows-check.md](windows-check.md).

| What | Result |
| --- | --- |
| Memory of its own | 35 MB at rest, 55 MB after opening the experts' list, emoji, second screen, Run, the task manager, Folders, quick settings and the time panel. The goal is under 80 MB |
| Work for the processor | 0.5 to 0.6% at rest while the stars move |
| Program file | 12.6 MB |
| Automatic tests | 104 passed, 3 left out on purpose (they need recordings, a real screen or measure speed) |

What is new:

1. **Windows:** Alt+Tab, all windows with desktops (Win+Tab), side by side (Win+Z), pictures and a right-click menu for each logo, and an own logo for web apps.
2. **Files:** rename, cut, copy and delete with undo, drives, a picture of the file you point at in Start, sums, Run, screenshots, and films of the screen.
3. **Quick settings and time:** volume of each app, microphones, battery saver, hotspot, second screen, magnifier, captions, reading aloud, do not disturb, focus time and notifications.
4. **Task manager:** start-up apps, single processes and services.
5. **More screens:** each one has a strip with its own windows and the time.

Three switches are off until you want them, because they change Windows itself: notifications as Quanta cards, the lock page, and green in Windows' own windows.

What is different from the plan, and what is not tested, stands at the end of [step-8-plan.md](step-8-plan.md).

The code is on GitHub: https://github.com/SyedMsidsm/laptopUI. The `design/` folder stays on the laptop, because it shows app icons of other companies. It has the MIT licence. Still open: a check of the name, and a signature so that Windows trusts it.

**Downloads, built on 26 December 2026.** Videos from YouTube, and reels, videos and photos from Instagram.

1. **Start it:** copy a link, press Win+V and click Download on it. Or paste the link into Start and press Enter. "Download" in Start shows the card again.
2. **Choose (YouTube):** up to 1080p in H.264, which plays everywhere. Best quality, when there is more. Or only the sound as MP3. Instagram starts at once.
3. **Where it goes:** Videos in `Videos\Downloaded Videos`, sound in `Videos\Downloaded Sounds`, photos in `Pictures\Downloaded Photos`. Quanta makes the three folders when it starts. A post with several things gets a folder of its own.
4. **While it works:** you can close the card at any time, only Cancel ends the download. A small card in the corner says how far it is, then "Downloaded" and the folder. It stays until you click it or close it. "Download" in Start shows the last one again. Cancel, or turning Quanta off, leaves no half file.
5. **Twice:** if you already have it and the file is still there, the card says so before anything starts. You can open it, show it in its folder, or download it again. The list is `downloads.txt` in Quanta's own folder. A file that you moved or renamed counts as gone.
6. **Safe:** only real addresses of the two sites, and the address is built again from the id. No login and no cookies are used. Pictures come only from Instagram's own servers.

Limits: one download at a time. No private posts, stories, playlists or links that start with `instagram.com/share/`. The owner's rights still count: download your own videos, free ones, or ones you may save.

**Any file, built on 31 December 2026.** Any `http` or `https` link to a file.

1. **Start it:** Win+V on a copied link, a link pasted into Start, or the link field of the Downloads tab. A link copied in the last 10 minutes already stands there, and Enter starts it. Nothing is asked from the internet before Enter or Download.
2. **The card** shows name, size, server and folder first. "Change" opens Windows' folder picker.
3. **Parts:** 8 at most, 4 MB each at least, when the server gives parts and says which version the file is (ETag or Last-Modified). Else one. A server that allows only a few connections gets the next part as soon as one is done.
4. **It goes on:** what is on the disk is written down once a second, and only that counts. After a lost connection, a pause or a restart it looks at the server again. Same size and version: it goes on. Else it starts again, so two files are never mixed.
5. **Safe:** the unfinished file is `name.quanta-part` beside the target and is renamed at the end, never over another file. Only http and https, never from https down to http. No cookies of yours, no login, no certificate. The file is marked as from the internet. A web page or a login page is refused with words.
6. **Torrents** (`magnet:` links, `.torrent` links and files) go to `prism-native-host.exe add ... --json`, then `get` every 2 seconds. Tried with a stand-in program only.

A download from kernel.org on 31 December 2026: 103 MB in 8 parts, paused once, 21.7 s, the same checksum as kernel.org's. One plain connection took 23.8 s, so the line was the limit. With it Quanta used 57 MB, and 0.02 s of processor time in 20 s of rest.

## 6. The last two panels

They were missing when this doc was first written. Both are now on the design page:

1. **Quick settings:** volume, brightness, sound output, Wi-Fi, Bluetooth, airplane mode and night light. Picking a sound output plays one soft tone there (`assets/tone.wav`. On this laptop it is one from ElevenLabs, which may not be passed on as a loose file). It opens from the strip. A new Bluetooth device is added in Windows' own settings.
2. **Settings and first start:** your city, start with Windows, and the off switch. The first start shows the same few things on one card.

## 7. My own choices, please check

1. The clipboard skips anything a password manager marks as private.
2. Settings stay few: only what section 6 names.
3. Wallpaper Engine must be off while Quanta runs. Quanta tells you, and does not close it by itself.
4. Only libraries with free licences (MIT, Apache, BSD, MPL). No code is copied from Argus, Zebar or lite-wallpaper.
5. If the 80 MB goal is missed in a step, I stop and show you what costs the most, before going on.

## Clock and games (28 December 2026)

They replace the Roman watch. Both cards stand at the top right of the main screen, small, so that most of it stays free for the stars.

1. **Clock:** time, date, weather now, the way of the sun (a green dot) or the moon (a green crescent), sunrise and sunset, and four days. Focus time stands beside the date. Without a city there is only the time and a line that opens Settings.
2. **Games:** the three with the most hours. Point at one and it says "Play". One that is no longer on the laptop says "Open in Steam", which opens its page there.
3. Tools and other things that Steam lists but that are not games are left out.
4. The cards are drawn into one picture, and again only when something on them changes, so the moving stars cost no more than before.

Limits: hours of games outside Steam count from the day this version runs. Minecraft counts as one game, because it runs inside Java.

## Live cards (30 December 2026)

Three cards on the main screen. Each has its own look, on Quanta's near-black.

1. **NASA:** the biggest card, 460 x 330, in the middle at the bottom. A machine from the seventies in a dark case, with a clear, flat screen. "Photo" shows NASA's Image of the Day in its real colours. The arrows go through the last five pictures. "Rock" shows the next asteroid that passes within 0.05 times the way to the Sun: its name, when, and how many times as far as the Moon. The green numbers always show that time. The screen and "Open page" open the page at NASA. The small light is green while the card is fresh.
2. **GitHub:** a sci-fi panel below the games, 285 x 110. It reads GitHub's own page "Trending this week" and lists up to 25 repos, the most new stars first, each with the skill it is about. Three show at a time. A click opens the repo.
3. **News:** a marigold garland and a mandala, below GitHub, 285 x 299. The tabs India, World and Tech each hold the 20 newest headlines of The Hindu. Only stories from those parts of the paper count, and headlines with words of sport are left out. A click opens the story.

- **Wheel:** over GitHub or the news it turns the list. GitHub stops at whole repos.
- **Drawing:** the clock with the games, and each live card, are pictures of their own. Only the one that changed is drawn again, so a list that turns costs little.
- **How often:** NASA every 3 hours, GitHub every hour, the news every 20 minutes. Only while you can see the desktop, and never during a full-screen game. "Refresh" in the desktop's menu asks at once.
- **When it fails:** each service has its own thread, so one that is slow or gone changes nothing for the others. The card keeps what it had, says how old it is after an hour, and tries again after 20 seconds, later every 5 minutes.
- **Switches:** Settings, "Live cards". A card that is off asks for nothing.
- **Small screens:** the news gets shorter first, then GitHub goes, then the news. NASA gets smaller on a narrow screen, and goes below six tenths of its size.
- **Moves:** a light on the edge of the GitHub card. It is drawn with the stars, so it stands still whenever the stars do.

Limits: GitHub has no list of skills. Quanta finds the skill from the words a repo says about itself, so it can be wrong now and then. GitHub's page has no official interface: if GitHub changes it, the card keeps its last list until Quanta is changed too. NASA's "Astronomy Picture of the Day" interface did not answer on 30 December 2026, so Quanta uses NASA's Image of the Day. The Hindu allows personal, non-commercial use when it is named.

## Notch and voice assistant (29 December 2026)

A small pill hangs at the top middle. It is there when no window covers its place, or while focus time or a film runs. It never shows over a full-screen game or film.

1. **Pill:** the logo, and the time that is left of your focus time or how long you film. While something downloads: a green arrow, the speed of Quanta and your browser together, and a thin line of how far Quanta's own is. "Downloaded" stays 4 seconds. It is drawn once a second while something runs, and not at all otherwise.
2. **Tools:** point at the pill for 120 ms, or press Win+V. The tabs are Clipboard, Files, Downloads, Volume, Timer and Record. The body grows from the pill in 240 ms and goes back in 170 ms. It closes 350 ms after the mouse left it.
3. **Voice assistant:** it is called Quanta, or what you choose. Hold Win+Q and talk, or tap it (under 300 ms) and type. Said in plain words, it opens apps and folders, moves the front window, changes desktops, volume, brightness and switches, plays and pauses, searches, converts, starts focus time, sets reminders, takes a screenshot and opens Quanta's own tools.
4. **It asks first** before it deletes files, ends an app, or locks, sleeps, restarts or shuts down. What you confirm is exactly what it found when it asked. Deleting means the Recycle Bin.
5. **Your key** is typed into a box that shows only dots. It is locked with Windows' own key for your account, and taken out of the clipboard history.

Films and screen sharing do not see the notch while you film or while the voice assistant talks.

Limits: English only. No sound wave while recording, because the recording helper sends no loudness. "Delete" and "make this a PDF" work with files selected in File Explorer. The ears need the engine and the model of the program Handy; without them you can type.

### The new tabs

1. **Files:** drag up to 10 files onto the notch, and drag them out again later. Quanta only remembers where they are. Nothing is moved or copied, and dragging out makes a copy.
2. **Downloads:** a field for a link with a Download button, what came into your Downloads folder in the last 24 hours, and Quanta's own downloads with pause and stop. A browser's unfinished file shows how big it is so far, because browsers do not tell how big it will be. Its speed is how fast that file grows. "Clear list" deletes no file.
3. **Volume:** the laptop and each app with a sound, with a mute button.
4. **Reminders**, in the Timer tab: "Call home at 17:30", "in 10 minutes", "tomorrow at 9". They are kept locked for your account. When the time comes the notch opens, with a tone unless do not disturb is on. It never takes the keyboard, waits until a film or a game is over, and stays until you press Done. What was due while the laptop was off shows at the next start.

### Quanta voice

A window and a program of its own, so it takes no memory while it is closed. Usage and cost (counted on the laptop with the price of GLM-5.3 Flash), a monthly limit of $2 that you can change, the key, the name, the key to talk, the length of answers, and a history that is off until you want it. At the limit nothing more goes to GLM until the next month.

## Moving backgrounds (29 December 2026)

Right click on the stars, then Background. Four scenes: First light, Black hole, Meteor night and Nebula. The stars stay the default.

1. Each scene is one small program for the graphics card in `src/scenes.hlsl`, compiled while Quanta is built.
2. They draw 10 to 30 pictures a second, and nothing while a window covers them, the screen is off, or the laptop runs on its battery (that last one is a switch).
3. "Follow the time of day" moves the sun and lets more meteors fall at night.
4. Measured on the test laptop (RTX 4060, 1920 x 1080): 38 to 41 MB for the whole desktop, 8 to 10 % of the graphics card at rest speed. The stars alone: about 3 %.

Without a graphics card only the stars can be chosen.
