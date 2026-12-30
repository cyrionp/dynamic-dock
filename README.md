# Dynamic Dock

A fast, animated and fully customisable dock that replaces the Windows 11
taskbar. Written in Rust with [Tauri 2](https://tauri.app); the UI is plain
JavaScript and CSS, so the whole app stays small and light on RAM and CPU.

## Features

- **Replaces the taskbar.** The Windows taskbar is hidden and the dock
  reserves its space at the screen edge (bottom or top), like the taskbar did,
  so maximised windows stop above it. The tray icon's **Show the Windows
  taskbar for now** brings the taskbar back until the dock restarts.
- **Three bars.** The dock holds up to three bars and switches between them
  with an animation: scroll on the dock, click the dots, use the bar switcher
  widget or the hotkeys (default `Ctrl+Alt+←/→` and `Ctrl+Alt+1/2/3`). You
  choose what goes on every bar, and each bar has left, middle and right zones.
  One bar always keeps the open programs.
- **Open programs and pins.** Running windows with their real icons, grouping
  per app, a window list on click, pinning (the Windows taskbar's pins are
  copied in on the first start; right-click to pin any app from Start or
  unpin), drag to reorder, close/minimise
  from the context menu, an animated bounce on launch and notification
  counts (WhatsApp, Teams and other Store apps that badge their taskbar
  icon). Clicking an app with several windows shows a preview of each.
- **Notifications button.** Opens Windows' notification centre and shows how
  many notifications are waiting there. Only the number is read, not what
  they say.
- **Dynamic Launcher.** Press `Alt+Space` (or the dock's ✦ button, which
  the box grows out of) and type: apps from Start, open windows, Windows
  settings pages and tools, commands for the dock and the computer (lock,
  sleep, shut down, empty the Recycle Bin, switch bars, hide the cat…), a
  calculator (`12*(3+4)`, `2^10`, `200*15%`) and a
  web search. It learns what you pick for what you type and puts it first
  next time. `↵` opens or switches to a running app, `⇧↵` opens a new
  window, `Ctrl+↵` runs as administrator and `Ctrl+K` shows more actions
  (open file location, pin to the dock…). Start with `=` for
  sums only, `>` for commands, `w ` for windows, `?` for the web. Searching
  happens in Rust in a few milliseconds and nothing runs while the box is
  closed. The dock never reads, watches or writes the clipboard: sums and
  conversions show their answer in the box. If another app (PowerToys Run, for one) already holds
  `Alt+Space`, the dock offers another shortcut; **Settings → Launcher** has
  the rest.
  - **Files:** your Desktop, Downloads, recently opened files and any folders
    you add; `f ` searches files only. Folders are watched, so new files
    show up at once.
  - **Unit converter:** `10 km to mi`, `72f c`, `5 gb mb`, `1,5 saat dakika`.
  - **Your commands:** give a PowerShell, cmd or program command a name and
    run it from the box; what you type after the name goes in place of `{q}`.
  - **Search keywords:** `yt lo-fi`, `gh tauri`, `wiki …`, `maps …` or your
    own.
  - **Widget commands:** `timer 10m`, `note buy milk`, `todo pay rent`,
    `vol 30`, `mute`, `play`, `next`.
- **Folders.** Drag an app onto another and hold to make a folder, as on a
  phone; drop more apps on it, rename it, take apps out or ungroup it.
- **30+ widgets:** apps, launcher, Start, search, Task View, Widgets,
  notifications, quick settings, Windows clipboard (Win+V), snipping tool, Explorer, Windows
  settings, Run, show desktop, tray apps, clock with calendar, weather, media
  player, YouTube audio, volume with output device switcher, CPU/RAM/disk stats, network,
  battery, recycle bin, power menu, stopwatch, countdown timers, notes, to-do,
  dock settings, bar switcher, separator and spacer.
- **Live Island.** A black capsule on the dock that changes shape with what's
  going on: the song or YouTube audio that plays, a running timer or
  stopwatch, or two of them at once. Click it and it grows to show the
  buttons, middle-click pauses the music and the wheel changes the volume.
  Off until you turn it on in **Settings → Live Island**; it is a widget, so
  it can go on any bar, and turning it off leaves the dock as it was.
- **YouTube audio.** Podcasts, talks and stand-up as sound only, with no
  browser tab: copy a YouTube link and click the YouTube audio widget, paste
  it in its panel, or paste it in the launcher. Play/pause, skip back and
  forward (5–30 s), seek, speed (0.75–2×), chapters, and a list of what you
  listened to lately; every video continues where it stopped. Type words in
  the panel to search YouTube (through yt-dlp, no API key), and put videos,
  search results or a whole playlist link in a queue that plays back to
  back (the "next" media key skips to the next one). The media keys
  and Windows' media flyout work too. Off until you turn it on in
  **Settings → YouTube audio**, which has two engines:
  - **Light** (default): [yt-dlp](https://github.com/yt-dlp/yt-dlp) finds
    the video's audio stream and Windows' own media player
    (`Windows.Media.Playback`) plays it: about 20 MB while playing and
    nothing while idle. yt-dlp and [Deno](https://deno.com) (which yt-dlp
    needs for YouTube) are downloaded from their GitHub releases on first
    use, checked against their published SHA-256 sums, kept in
    `%LOCALAPPDATA%\DynamicDock\tools` and never shipped in the installer;
    yt-dlp updates itself once a day. YouTube's ads are part of its player,
    so none play here.
  - **Official**: YouTube's own web player in a hidden window that you sign
    in to once (Premium, history and Watch Later as usual). Heavier
    (200–400 MB while playing); the window only exists while something is
    loaded.

  YouTube's terms ask that videos are watched in YouTube's player; the light
  engine is meant for your own listening.
- **Background apps.** The tray widget lists the apps in the notification
  area; clicking one opens the app. With **Settings → General → Background
  apps open their own menu** (experimental, off by default) a right click
  shows the app's own menu (Open, Settings, Quit…): the dock then keeps a
  hidden window in front of Explorer's taskbar that sees the apps' tray calls
  and hands each one on to Explorer unchanged. It is off by default because
  Explorer talks to that window too, and it can get in the way of copying
  and pasting files.
- **FPS counter.** Start and stop it from its widget (or `Ctrl+Alt+F`); it
  updates once a second and goes back to zero when stopped. **Show on the
  screen** (or `Ctrl+Alt+O`) puts a small counter over a running game: drag
  it anywhere with **Move**, clicks pass through it, and it can be hidden at
  any time. Nothing is injected into the game: frames are counted from
  Windows' own present events (ETW, as PresentMon and the Xbox Game Bar do),
  so anti-cheat has nothing to see. Counting each game's frames needs an
  administrator or the *Performance Log Users* group (the widget asks
  once; sign out and in afterwards); without it the counter shows the
  screen's frame rate. The counter shows over games in a window or
  borderless full screen; exclusive full screen hides every other window,
  so switch such games to borderless.
- **A dock cat.** A small cat lives on top of the dock: it walks from island
  to island, naps, follows the pointer with its eyes, purrs when you rest the
  pointer on it, chases a darting pointer, does tricks when clicked and can be
  picked up. Now and then it talks in a bubble or meows (made on the spot, no
  sound files), gets tired when the processor is busy, worries about a low
  battery and dances to music. Every part has its own switch in
  **Settings → Cat**; right-click it or press `Ctrl+Alt+K` to hide it.
- **Live effects.** Flowing gradient, aurora, floating particles (dust,
  stars, snow, leaves), shimmer, a glow that breathes with your wallpaper's
  colour, a spinning neon or RGB edge, a breathing glow, an edge in the
  active app's colour, floating icons, pulsing running dots, a jump or shake
  on new notifications, a wave from the pointer, an equalizer while music
  plays, a tint by the time of day, live weather (rain, snow, clouds,
  lightning, sun) and an edge that turns red as the processor gets busy.
  Each has its own switch in **Settings → Live effects**, or pick an animated
  theme: Neon Night, Aurora, Winter, Calm or Cyberpunk. They only animate
  `transform` and `opacity` (run by the GPU compositor) and stop while the
  dock is hidden or a full-screen app is in front.
- **Background pictures.** One picture for the whole dock (running across
  the three islands, or whole in each) or a different one for each part.
  13 built-in pictures and patterns (mountains, ocean, starry night,
  synthwave, carbon, hexagons…), your own pictures (pick, drag in, or take
  your wallpaper) and controls for fit (fill, fit, stretch, tile, actual
  size), position, zoom, opacity, blur, darken/lighten, saturation and tint.
  Your pictures are shrunk to at most 1920 × 1080 WebP once, when added, and
  kept in the app's data folder; the dock decodes each once and draws it
  under the live effects, with no animation or timers.
  In **Settings → Background picture**.
- **Looks.** 13 themes (including one that follows the Windows accent and
  light/dark mode), three bar styles (split pills, floating, full width),
  blur, radius, size, magnification on hover, animation speed and custom CSS.
- **Behaviour.** Auto-hide (off, smart: hide when a window touches the dock,
  always), hide on fullscreen apps and games, return to the main bar after a
  delay, and a global hotkey to show or hide the dock.
- **Updates.** The app checks the GitHub releases a few seconds after it starts
  and offers **Install** / **Later** right on the dock. **Settings → Updates**
  checks by hand and can turn the automatic check off. After an update a
  small **What's new** window says once what changed; the same page opens it
  again.
- **Search in Settings.** `Ctrl+F` finds any setting, theme or widget by its
  name, description or choices and opens its place. English names also work
  in the Turkish interface.
- **English and Turkish** interface; export, import and reset of all settings.
- **Experimental** (each off until turned on in **Settings → Experimental**;
  while off, nothing of it runs). None of them reads or changes the
  clipboard, and none puts a window in front of Explorer's taskbar.
  - *Microphone and camera:* a widget that appears while an app uses them
    (orange dot: microphone, green: camera) and lists those apps. Read from
    the record Windows keeps for its privacy settings, which isn't an
    official API.
  - *Volume, Caps Lock and language pill:* a 1.5-second pill over the dock
    when the volume changes, Caps Lock goes on or off or the keyboard
    language changes. No keyboard hook; the dock's own volume widget doesn't
    bring a second pill. Windows' own volume display still shows too.
  - *Bluetooth devices:* mice, keyboards, game pads and headphones with the
    battery Windows knows; a pill when one connects or disconnects and one
    warning under 15%.
  - *File shelf:* drop files and folders on the Shelf widget, drag them out
    later (always as a copy), zip them, or make a smaller JPG/PNG copy of a
    picture. Originals are never changed.

## Getting the taskbar back

The dock restores the Windows taskbar when it exits, when it crashes, when
Windows shuts down and when its process is killed (a small watchdog process
does this). It also only hides the taskbar while the dock page is drawn and
answering, so a dock that fails to load or hangs gives the taskbar back.

If the taskbar still stays hidden, press **Win+R** and run:

```
"%LOCALAPPDATA%\Dynamic Dock\dynamic-dock.exe" --restore-taskbar
```

This ends every running Dynamic Dock process and shows the taskbar again.
Right-clicking the dock's tray icon and ticking **Show the Windows taskbar for
now** does the same without quitting.

While the dock runs, the taskbar is set to auto-hide so it gives its space
back; the dock puts your own setting back when it quits. If the taskbar keeps
hiding itself after the dock has quit (older versions could save the
wrong setting), turn off **Settings → Personalization → Taskbar → Taskbar
behaviors → Automatically hide the taskbar** once while the dock is closed.

## Logs

`%LOCALAPPDATA%\DynamicDock\dock.log` records what the dock did: taking or
giving back the taskbar, where it placed its window, full-screen changes,
Explorer restarts, crashes and page errors. Attach it when reporting a bug.

## Development

You need [Node.js](https://nodejs.org) 20+ and
[Rust](https://www.rust-lang.org/tools/install) with the MSVC toolchain on
Windows.

```
npm install
npm run tauri dev      # run with hot reload
npm run tauri build    # build the installer into src-tauri/target/release/bundle/nsis
```

`npx vite` alone serves the UI in a browser with sample data, which is handy
for working on the look without Windows.

Layout:

- `src-tauri/src` – Rust: `shell.rs` (taskbar takeover, AppBar, fullscreen
  detection), `tasks.rs` (window tracking), `icons.rs`, `apps.rs`,
  `system.rs`, `volume.rs`, `media.rs`, `audio.rs`, `config.rs`, `palette/`
  (Dynamic Launcher), `lib.rs`.
- `src/dock` – the dock window and its widgets (`src/dock/widgets`).
- `src/settings` – the settings window.
- `src/launcher` – Dynamic Launcher's page; its search lives in
  `src-tauri/src/palette` (fuzzy matching, learning, calculator, the
  built-in settings pages and commands, file index, unit
  converter and widget commands).
- `src/whatsnew` – the window shown once after an update.
- `src/lib` – shared config schema, themes, icons and translations.

## Releasing

Every change a user can notice adds a short note at the top of
`src/lib/release-notes.js` (its Turkish goes in `src/lib/i18n-tr.js`). After an
update the dock shows the notes added since the version it came from. The
Release workflow warns when a release brings no new note; the window then only
says "Small fixes and improvements".

Pushing a tag such as `v0.2.0` (or running it by hand) runs the Release
workflow: it builds the Windows setup `.exe` with that version, signs it for
the updater and publishes a GitHub Release with the installer and
`latest.json`. Installed docks read that file from the latest release.

One-time setup, since updates are signed:

1. Generate a key pair: `npx tauri signer generate -w ~/.tauri/dynamic-dock.key`
   (keep the private key safe; losing it means existing installs can't update).
   Without a local checkout, run it in a GitHub Codespace on this repository.
2. In the repository's **Settings → Secrets and variables → Actions**, add
   - secret `TAURI_SIGNING_PRIVATE_KEY`: the contents of the private key file,
   - secret `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`: its password (skip if none),
   - variable `TAURI_UPDATER_PUBKEY`: the contents of the `.pub` file.

Then release with `git tag v0.1.0 && git push origin v0.1.0`, or from the
browser: **Actions → Release → Run workflow**, and enter the version.

## Credits

Inspired by [OpenTaskbar](https://github.com/alztrk/opentaskbar). The media
and audio device code comes from
[Dynamic Peninsula](https://github.com/cyrionp/dynamic-peninsula).

## License

Licensed under either of

- Apache License, Version 2.0 ([`LICENSE-APACHE`](LICENSE-APACHE))
- MIT license ([`LICENSE-MIT`](LICENSE-MIT))

at your option.
