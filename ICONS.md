# Quanta icons

## Origin

The line icons follow the strip that was already on the desktop (thin, round lines on near-black) and the logo: a white ring with one green dot. Each of Quanta's own tools carries that dot once.

App and file icons are not drawn by us. They are the real Windows icons: grey at rest, in full colour for the chosen item.

## Rules (in units of the 20 x 20 grid)

- Canvas 20 x 20, live area 2.8 to 17.2, seen straight on.
- Lines only, weight 1.4, round ends and corners, `currentColor`. Small action icons (power, arrows, close, bin) use 1.5, and 1.6 where they are shown at 17 to 20 px. The search ring is the logo's own ring at 1.7; its dot stretches into a handle while you type.
- Corner radius: 2.8 for bodies, 4.2 for the big soft squares (Folders, Task manager), 1.4 for small parts.
- Gaps between lines: at least 1.
- One dot per tool, radius 1.3, no outline. It has the colour of the lines at rest and turns green (`--g`) only while the icon is chosen or pointed at.
- At most one body, two inner marks and the dot.

## Sizes

- 25 px inside a 40 px tile (#1B1F20) in Pinned, 24 px in lists, 27 px on the strip. One drawing serves all three.

## Decisions

- Converter and Pointer were first drawn smaller and looked weak beside the others, so they fill the live area.
- The teleprompter's dot is the webcam, so it sits above the body.
- `design/pictures/icons.webp` holds the 83 app and file icons in one picture (10 x 9 cells of 96 px), resized to look equally big. Their order is the `cells` list in Start, Folders and Main. One picture instead of 83 keeps the page light.
- Cisco Packet Tracer, its .pkt file and TLauncher come from smaller sources: Windows gives a tiny picture in an empty 256 px frame for them.
- The app icons belong to other companies and are here for the private design only. Replace them before anything goes public.

## Neighbours

Look at new icons beside Clipboard, Teleprompter and Task manager (`tools` in `design/Start.dc.html`).
