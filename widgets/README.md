# DangerOS-Widgets.exe: Danger OS desktop widgets engine (v0.6)

Native desktop widgets for Windows 10 (1809+, tuned for 22H2 / 19045) and Windows 11, written in
Rust with Direct2D, WIC and UpdateLayeredWindow. There is no WebView. All widgets share one
process, one UI thread and one message loop.

> **v0.6 has not been run on Windows.** It was cross-compiled on Linux (mingw). The previews in
> `dist/screens/v06-widgets-*.png` are drawn by the same layout code (`ui/`) and the same glass
> code (`glass.rs`) with tiny-skia and Inter instead of Direct2D and Segoe UI Variable.

**Build** (Linux, mingw-w64 + Rust `x86_64-pc-windows-gnu`): `./build.sh` produces
`out/DangerOS-Widgets.exe`. `cargo test --lib` runs the config, migration, calendar, weather, glass,
squircle, spring, calculator, sun/moon, palette, pixel-font and gallery-layout tests
(`cargo test --release --lib bench -- --ignored --nocapture` prints the glass timings).

**Previews:** `widgets-preview <out_dir> <fonts_dir> [filter]` renders the reference PNGs
(`v06` = all v0.6 sheets, `gallery` = the settings app's thumbnails).

## What's new in v0.6

- **iOS look, the new default ("auto" = iOS Light or iOS Dark with Windows' app mode).**
  - Apple's widget sizes in points: small 170×170, medium 364×170, large 364×382, scaled by
    the monitor's DPI. Grid: 73-DIP cells with 24-DIP gaps (pitch 97).
  - Continuous-curvature corners: a superellipse (n = 3.6, spanning 1.52 × the radius)
    instead of circular arcs, in the glass base, shadows, rounded images and the content.
  - Vibrant material: the cached wallpaper blur is saturated (1.5×, 1.1× in light) and its
    lightness squeezed into a narrow band before a neutral tint, like Apple's widget material.
  - Apple system colours (systemBlue #0A84FF, green #30D158, orange #FF9F0A, red #FF453A, …,
    with the light-appearance variants) and an SF-style type scale. Big numerals use Segoe UI
    Variable Display where installed; the Lock Screen clock, countdown and uptime numerals are
    vector "rounded heavy" figures that look the same on every machine.
  - Opaque cards where Apple uses them: Weather on a sky gradient that follows the condition
    and time of day (blue day, dark night, grey cloud/rain), Activity on black, Notes with the
    yellow header, Calculator on black.
- **Clock styles** (per clock, right-click → Clock style): **iOS** (Lock Screen numerals, date
  line above; large adds battery / date / day-progress complications), **Pixel** (5×7 dot
  matrix, round or square dots, glow, blinking colon, unlit LEDs; every dot is snapped to whole
  device pixels at any DPI), **Flip** (split-flap tiles), **Analog** (iOS Clock face: ticks,
  numerals, Apple hands, orange seconds hand) and **Minimal**.
- **Redesigned in the iOS style:** Calendar (red weekday, big date, Up Next from
  `events = [{ when, title }]`), Weather, Batteries (rings), Music (art + Apple Music layout,
  Spotify/Music badge), Reminders, Photos (Featured Photo), Activity rings (CPU / Memory /
  Disk), Notes (Apple Notes or coloured stickies), Countdown, World Clock (day/night faces).
- **New widgets:** System Graph (Stocks-style CPU / memory / network sparklines), Screen Time
  (top apps by foreground time, hourly chart), Calculator, Clipboard history (opt-in), Moon
  phase, Sunrise & Sunset, Uptime, Search (opens Windows Search; quick folders), Recycle Bin
  (count, size, Empty with Windows' own confirmation), Volume & Brightness sliders, Wallpaper
  Palette (click a swatch to copy its hex). 29 kinds in total.
- Date, Network, Timer, Quote, Apps, Drives and Quick Toggles keep their v0.5 layouts, drawn
  in the new material and scaled into the Apple sizes.
- **Smoothness:** spring animations (iOS "smooth" / "snappy" curves, stepped by real elapsed
  time at ~60 fps) for hover lift, add (fade + slide in), remove (fade out), size change and
  drag lift. Hover and drag lift blend two pre-rendered frames (resting and lifted) in a memcpy
  pass, so an animation frame is one blend + UpdateLayeredWindow, with no Direct2D or glass
  work. Dragging moves the window only; the glass is recomposed once on drop. The frame timer
  stops as soon as every spring settles. Optional edit-mode jiggle (`jiggle = true`, a small
  positional wobble, not a rotation). `animations = false` makes everything instant.
- **Gallery:** Apple widget-gallery layout in the dark tinted panel: search field, the widget
  list, a full-size live preview, clock style chips, size dots and arrows, and Add Widget.

## Look

| Renderer | How it works |
|---|---|
| **Glass (cached)**, the default | The engine reads the wallpaper of each monitor, honouring its fit mode (fill, fit, stretch, tile, centre, span). It downscales, blurs and saturates it once into a cache, then each widget samples its own rectangle from that cache. The widget is drawn into a per-pixel-alpha bitmap and shown with UpdateLayeredWindow. That gives anti-aliased continuous-curvature (squircle) corners, a vertical tint gradient, a specular rim, an inner glow, edge refraction, 2–3 % grain and a soft shadow, all in the same surface with no extra shadow window. The cache is rebuilt only on `WM_SETTINGCHANGE` (wallpaper), `WM_DISPLAYCHANGE` or `WM_DPICHANGED`. |
| **Live blur** (optional) | Windows' own acrylic or blur through SetWindowCompositionAttribute, as in v0.4. It also blurs windows behind the widget and costs more. |

Themes: **iOS** (default; **Auto** picks iOS Light or iOS Dark from Windows' app mode),
**Liquid**, **Frost**, **Midnight**, **Accent**, plus custom tint, opacity and corner radius. A
widget can override the theme. Text uses Segoe UI Variable (Display for large numerals),
falling back to Segoe UI. All icons are vector paths, with no emoji. The edit-mode panels keep
the dark tinted Liquid glass with the iOS themes.

## Widgets

Most widgets come in small, medium and large. Calculator and Clipboard are medium/large; Moon,
Sunrise & Sunset, Search, Volume & Brightness and Wallpaper Palette are small/medium; Uptime
and Recycle Bin are small. A config that asks for a size a widget does not offer gets the
nearest one.

Kind names (the `kind` key) in gallery order:

- **clock**: styles `ios`, `pixel`, `flip`, `analog`, `minimal`
- **calendar**: month grid and Up Next (`events`)
- **weather**: Open-Meteo, hourly and 5-day forecast, sky gradient by condition and time of
  day. The city is found by IP (ipwho.is, ip-api.com as fallback) or set by city search;
  London if the lookup fails.
- **battery** (Batteries), **media** (Music, through GSMTC), **todo** (Reminders, edited
  inline), **photo** (a folder of photos)
- **sysstats** (Activity rings: CPU, memory, disk), **sysgraph** (Stocks-style charts)
- **notes** (`color` for stickies; double-click to edit), **screentime**, **countdown**,
  **worldclock**
- **calculator**, **clipboard** (`capture = true` to start), **moon**, **sun**, **uptime**,
  **search**, **recyclebin**, **sliders** (volume and brightness), **palette**
- v0.5 designs: **date**, **network**, **timer** (and pomodoro), **quote**, **launcher**,
  **disks**, **toggles**

## Edit mode

Open edit mode from the settings app (**Arrange on desktop**), `DangerOS-Widgets.exe --edit`, or a
widget's right-click menu.

- Drag widgets with snapping and alignment guides (hold Alt to place freely). The widget lifts
  while dragged; its glass is recomposed when you let go.
- The **Add widget** gallery: type in the search field, pick a widget, a clock style and a size
  (dots or arrows), then **Add Widget** (or click the preview). The mouse wheel scrolls the
  list.
- Right-click menu: size, theme, clock style and Pixel options, 24-hour time, seconds, note
  colour, clipboard history, lock, settings, remove.
- Positions are saved per monitor.

## Config: `%APPDATA%\DangerOS\widgets.toml` (format version 6)

**Top level:** `version = 6`, `enabled`, `renderer` (`"glass"` or `"live"`), `preset`
(`auto` (iOS, follows light/dark)/`ios`/`ios-dark`/`ios-light`/`liquid`/`frost`/`midnight`/
`accent`/`custom`), `accent`, `tint`, `opacity`, `corner_radius`, `snap`,
`pause_when_covered`, `live_material`, `animations` (default true), `jiggle` (default false).

**v0.6 widget keys:** `style` for clocks (`ios`/`pixel`/`flip`/`analog`/`minimal`; v0.5's
`digital` reads as `ios`), `dot` (`round`/`square`), `glow`, `blink`, `color` for notes
(`""` = Apple Notes, or `yellow`/`green`/`blue`/`pink`/`purple`/`orange`),
`events = [{ when = "YYYY-MM-DD HH:MM", title = "…" }]` for the calendar's Up Next, and
`capture` for clipboard history (off by default).

A v0.5 file is migrated once (kept as `widgets.v5.toml`): every widget keeps its distance to the
nearest monitor edge, scaled from the 90-DIP to the 97-DIP grid, so a right-hand column stays
right-aligned and nothing overlaps.

**Each `[[widget]]`:** `kind`, `size` (`small`/`medium`/`large`), `x`, `y`, `monitor`, `rx`/`ry`
(position relative to the monitor), `theme`, `locked`, `visible`, plus options for its kind:
`seconds`, `style`, `city`, `units`, `week_start`, `text`, `target`, `mode`, `minutes`,
`break_minutes`, `folder`, `interval`, `items = [{name, path}]`, `todos = [{text, done}]`,
`zones = [{name, tz}]`.

A v4 file (with no `version`) is migrated once to a fresh default layout.

## Control

| Command | What it does |
|---|---|
| `--quit` | Quits the engine |
| `--edit` | Opens edit mode |
| `--gallery [dir]` | Writes the thumbnail PNGs plus `stamp.txt` |
| `--geocode <city> [outfile]` | Writes tab-separated city search results |

Named events: `Local\DangerOSWidgetsQuit`, `…Edit`, `…Perf` and `…Gallery`.

## Performance design

- Content is rendered only when a widget's content signature changes.
- Animation frames reuse cached bitmaps (see above); the 10 s watchdog counts them
  (`animFrame`) and switches animations off if one never settles.
- Screen Time listens to foreground-window changes only (the WinEvent hook that already
  existed) plus the minute tick; idle (> 5 min without input), locked and display-off time is
  not counted. Today's totals are kept in `%APPDATA%\DangerOS\screentime.txt`.
- Clipboard history uses AddClipboardFormatListener only while a Clipboard widget has
  capture on; text only, last 5 items, memory only. Items that password managers mark
  "exclude from monitoring" or "not for history" are skipped.
- Recycle bin: SHQueryRecycleBinW every 30 s while visible. Brightness: DDC/CI or WMI on a
  worker thread, read every 30 s while the slider widget is visible.
- GPU temperature was skipped: Windows has no cheap, vendor-neutral way to read it.
- The clock redraws once a minute, aligned to the minute boundary.
- Stats are sampled every 2 s, and only while a stats widget is visible.
- Weather is cached for 30 minutes.
- The WinRT media API is loaded only when a media widget exists.
- Everything pauses when maximised or full-screen windows cover the desktop, when the session is
  locked, and when the display is off.
- The v0.4.1 guards and the 10 s CPU watchdog are kept.
- Render times and CPU and RAM use are written to `%APPDATA%\DangerOS\widgets-perf.txt` when the
  settings app's Performance page asks for them.

Measured on the Linux build machine with the same composition code (v0.6, squircle corners): the
wallpaper cache takes about 55 ms once at 1080p. Composing one glass base takes about 3.7 ms
for small, 5.5 ms for medium and 20 ms for large at 150 %. Bases are cached and recomposed only
when a widget moves, resizes, changes theme or the wallpaper changes.

The log is `%APPDATA%\DangerOS\widgets.log`.
