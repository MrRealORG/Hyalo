# Changelog

## v1.0 (2026-12-13): Danger OS

Hyalo is now **Danger OS**. Built and unit-tested on Windows by GitHub Actions (`.github/workflows/windows.yml`,
artifact `DangerOS-win-x64`); the Optimize tools have not been run on a real PC yet.

**Rename**
- Suite renamed Hyalo -> Danger OS: `DangerOS.exe`, `DangerOS-Dock.exe`, `DangerOS-Widgets.exe`, `danger_glass.dll`,
  `shared/danger_shared.h`, crates `danger-os`, `danger-ui`, `danger-dock`. The product name lives in
  `daemon/ui/src/brand.rs`.
- New suite and Danger Files logos (`shared/res/logo-*`), indigo `#5E5CE6` accent, new tray icon.
- First start moves `%APPDATA%\Hyalo` to `%APPDATA%\DangerOS` and replaces the old "Hyalo" startup entry, so
  settings, widgets and dock carry over.

**Danger Files**
- New file manager under `apps/files`, based on rustyfiles by gelenmedya (MIT): tabs, dual panes, archives that open
  like folders, preview on Space. Ships as `files\dangerfiles.exe`; open it from the tray menu or Home > Apps.
- No calls to the upstream project (no update feed, no result upload, no remote add-on list).

**Optimize** (settings > Optimize, or tray > Optimize...)
- Overview with health score and suggestions, live CPU / memory / drive / network tiles, Boost and Undo Boost,
  restore point, Undo all.
- Apps (live per-app usage, End task, Trim idle apps), Startup (Run keys, Startup folder, other apps' scheduled
  tasks, switched the way Task Manager does), Cleanup, Disk (largest folders, duplicates to the Recycle Bin),
  Tweaks, Privacy and Tools.
- Every change goes to an undo journal. Admin steps run in an elevated copy of `DangerOS.exe` that accepts only a
  fixed list of operations. Defender, the firewall, UAC, Windows Update and services are never touched.

**Build**
- `.github/workflows/windows.yml`: glass DLL (CMake + MSVC), suite and widgets, Danger Files (`ci` profile) on
  parallel runners, packed into one `DangerOS-win-x64` artifact. `build.ps1` / `build.sh` updated for the new names.

## v0.6 (2026-12-04): dock, Explorer redesign, settings in the gallery look

Not run on Windows yet. Cross-compiled on Linux; UI and dock logic covered by unit tests.

**Settings app**
- Every page restyled to the widget gallery panel: dark violet-navy tinted glass, 14 px corners,
  sidebar with group headings and a gliding accent pill, `#4C8DFF` blue pills, iOS-style switches.
- Motion: page cross-fade + rise (ease-out, 260 ms), spring switches, sliders and segmented pills,
  spring scrolling. Everything settles exactly, so the frame timer stops when idle (tested).
- Static artwork (window base, theme miniatures) is cached: a frame costs 4-12 ms at 150 % on
  the slow Linux test core (was 10-35 ms).
- Windows 10: rounded window corners (window region).
- New pages: **Themes** (Gallery Dark / Clear Glass / Frost / Midnight for Explorer, widgets and
  dock at once; accent colour; reduce motion) and **Dock**.
- Explorer page: look presets with live miniatures, "Toolbar and selection" section.

**Explorer glass (DLL)**
- Looks: Gallery Dark (default: tint #1A1826, 66 %), Clear glass (v0.5), Frost.
- One-colour toolbar band (Windows 10): fills in the title strip, ribbon and address row become
  the opaque tint colour, the ribbon's buffered paint is pre-filled (BeginBufferedPaint hook), and
  the caption-button area is left clear so Windows' buttons stay visible.
- Address and search boxes become rounded fields on the band.
- Rounded accent pills for selected / hovered rows (ItemsView / ListView / TreeView item parts).
- Navigation pane shade; adjustable readability shadow.
- Collapse the ribbon (Explorer's own MinimizedStateTabletModeOff, backed up and restored).
- Shared block grew to 80 bytes (v0.5 daemons still work; the new fields read as 0).
- New `Local\HyaloEngine6_<pid>` marker: Home asks for an Explorer restart while v0.5's engine is
  still loaded. Pill drawing has its own watchdog counter and backoff.

**Hyalo Dock (new)**
- hyalo-dock.exe: per-pixel-alpha layered window, CPU-drawn (tiny-skia), UpdateLayeredWindow.
- Gallery-panel glass from the wallpaper (WIC, fit modes, blurred once, cached), tint, rim, shadow.
- Real shell icons (IShellItemImageFactory, 256 px, cached as PNG), running dots from shell-hook
  events, unpinned running apps, Downloads and Recycle Bin stacks.
- Spring magnification anchored at the pointer, labels, launch bounce, custom glass menu,
  auto-hide with an edge trigger, display choice, appbar space reservation, full-screen hiding.
- Taskbar: keep / glass (accent blur, re-applied on events) / hide (auto-hide + hidden windows,
  restore marker file, restored on every exit path incl. panic and unhandled exceptions).
- Idle: no timers but a 10 s watchdog; animation frames only while something moves.

**hyalo.exe**
- Starts / stops hyalo-dock.exe to match dock.toml (crash-loop guard as for widgets), waits on
  its process handle and restores the taskbar if it dies. `--disable` and uninstall restore the
  taskbar and the ribbon setting. Tray menu: Hyalo Dock and Desktop widgets switches.
- Performance page lists the dock.

**Build**
- build.sh / build.ps1 build and package hyalo-dock.exe; `./build.sh screens` also renders the
  dock (`dock-preview`) and the Explorer concepts (`explorer_concept`).

## v0.5 (2026-12-03): widgets redesign

Not run on Windows yet. It was cross-compiled on Linux.

**Widgets: new look**
- New default renderer, Glass (cached):
  - Each monitor's wallpaper is read with its fit mode, then downscaled, blurred and saturated once.
  - Every widget samples its own area from that cache.
  - Widgets are drawn with per-pixel alpha through UpdateLayeredWindow.
  - The material has 22 px anti-aliased corners, a tint gradient, a specular rim, an inner glow,
    edge refraction, grain and a built-in shadow. The old separate shadow window is gone.
  - The blur is rebuilt only on a wallpaper, display or DPI change.
- Live blur (DWM acrylic or blur) is kept as an option.
- Themes:
  - Liquid, Frost, Midnight and Accent, plus Custom (tint, opacity, radius).
  - Auto follows Windows light or dark mode.
  - A widget can override the global theme.
- Segoe UI Variable with Segoe UI fallback, a 16 px grid, vector icons and a hover lift of at
  most 200 ms.
- Sizes are small, medium and large (2×2, 4×2, 4×4) on a snap grid.

**Widgets: content**
- Redesigned:
  - clock (digital or analog), date and calendar
  - weather, with hourly and daily forecasts, automatic location by IP, city search and a London
    fallback
  - system stats as rings or a sparkline
  - media, with blurred album art and a progress bar
- New: battery, network speed, to-do (inline editing, saved in the toml), countdown,
  timer/pomodoro, world clocks, photo frame, quote of the day, app launcher, disk drives and quick
  toggles (dark mode, Night light, volume).
- Edit mode:
  - drag with snapping and alignment guides
  - right-click menu with size, theme, settings, remove and lock
  - Add-widget gallery with live previews
  - positions saved per monitor
- Config format 5. v4 files are migrated once.

**Widgets: performance**
- Content is rendered only when it changes.
- The clock redraws once a minute, aligned to the minute.
- Stats are sampled every 2 s, only while visible.
- Updates pause while the desktop is covered, the session is locked or the display is off.
- Weather is cached for 30 min, and WinRT media is loaded lazily.
- Render times, CPU and RAM are reported to the settings app's Performance page through
  `widgets-perf.txt`.
- The v0.4.1 guards and the 10 s watchdog are kept.

**Settings app**
- The Widgets page has:
  - a gallery with previews rendered by the engine (`--gallery`) in the current theme
  - style presets that can also apply to Explorer glass
  - a renderer switch
  - per-widget options: city search, photo folder picker, world-clock zones and to-do items
- "Arrange on desktop" and "Add on desktop" open the engine's edit mode and gallery.
- The Performance page shows the widgets engine's render readout.

**Build**
- `./build.sh screens` also renders the widget previews and gallery thumbnails with the same
  drawing code (tiny-skia + Inter on Linux).

## v0.4.1 (2026-12-02): CPU fix
- Fixed the feedback loops behind about 37 % CPU in v0.4.
- Added rate limits and re-entrancy guards.
- Logs are rate-limited and capped.
- Added a 10 s CPU watchdog with automatic backoff in all three processes.

## v0.4: settings app, widgets, glass title bar
- Native settings window (Home, Explorer glass, Widgets, Performance, About).
- First desktop widgets engine.
- Optional glass title bar and address-bar glass.

## v0.1–v0.3: Explorer glass
- DWM blur and acrylic for File Explorer through an injected MinHook DLL.
- v0.3 was confirmed working on Windows 10 22H2 in dark mode.
