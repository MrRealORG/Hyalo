# Danger OS 1.0

Danger OS makes Windows 10 (22H2) and Windows 11 x64 faster and better looking, as one native suite:

- **Glass for File Explorer** (a C++ engine inside Explorer, drawn by Windows' own compositor),
- a **glass dock**, a **top bar** and **desktop widgets**,
- **Danger Files**, a fast file manager (tabs, dual panes, archives that open like folders, preview on Space),
- **Optimize**: health score, one-click Boost, cleanup, startup apps, a live app monitor and Windows tweaks,
  every change recorded so it can be undone.

Everything is native code. There is no web UI, Electron or WebView. Danger OS sleeps when nothing changes:
no timers at idle, the Optimize page samples only while it is open, and its tabs load their data the first time
you open them.

Danger OS was called Hyalo up to v0.6. On first start it moves `%APPDATA%\Hyalo` to `%APPDATA%\DangerOS` and
replaces the old "Hyalo" startup entry, so your settings, widgets and dock carry over.

> **Status: 1.0, preview.** Built and unit-tested by GitHub Actions on Windows (`.github/workflows/windows.yml`,
> artifact **DangerOS-win-x64**). The Optimize tools have not been run on a real PC yet; please send
> `%APPDATA%\DangerOS\dangeros.log` if something looks wrong.

## What's new in 1.1 (one dock)

- **One dock for Danger OS and Danger Files.** Pick a style in Settings > Dock (or right-click the dock): *Islands*
  is Danger Files' dock, the others (Floating, Pill, Bar, Minimal, Compact, Frost) are Danger OS's own. Only one
  ever runs.
- **Animated**: magnify, launch bounce, indigo indicator pulse, grow-in and reorder slides; all off with Reduce
  motion or Windows' "Animation effects" switch. Nothing animates at idle.
- **Connected**: Optimize, Widgets, Settings and Danger Files are pinned; Danger Files' sidebar has a Danger OS
  entry and full drives get a *Free up space* button that opens Optimize.

## What's new in 1.0

- **New name and mark.** Hyalo is now Danger OS (`DangerOS.exe`, `DangerOS-Dock.exe`, `DangerOS-Widgets.exe`,
  `danger_glass.dll`), with a new logo, indigo accent and tray icon. The product name lives in one place
  (`daemon/ui/src/brand.rs`).
- **Danger Files** (`files\dangerfiles.exe`), based on rustyfiles by gelenmedya (MIT). Open it from the tray menu
  or Home > Apps. It makes no calls to the upstream project (no update feed, no result upload, no remote add-on
  list).
- **Optimize** (settings > Optimize, or tray > Optimize…), all native and undoable:
  - **Overview:** health score from free space, memory, uptime, startup load, junk and power plan, with
    suggestions; live CPU / memory / drive / network tiles; **Boost** (fastest power plan, lean visuals, Game Mode,
    heavy startup apps off) and **Undo Boost**; **Create restore point**; **Undo all**.
  - **Apps:** live per-app CPU, memory and I/O, grouped by exe, with **End task** (confirmed; Windows' own
    processes are refused); memory breakdown with the standby list; **Trim idle apps** (EmptyWorkingSet on your
    own apps that are not in front).
  - **Startup:** every Run-key and Startup-folder entry with an estimated impact, switched on and off the way Task
    Manager does it (`StartupApproved`, nothing deleted); **scheduled tasks** of other apps can be switched off,
    Windows' own are shown read-only.
  - **Cleanup:** sizes first, then clean what you leave selected: temp files, thumbnail cache, crash dumps,
    Chrome / Edge / Firefox caches (only while that browser is closed), Recycle Bin, DirectX shader cache, and
    with admin rights Windows Temp, the Windows Update download cache and the Delivery Optimization cache.
  - **Disk:** largest folders and files under a folder you choose, duplicate finder (same size, then same
    content); extra copies go to the Recycle Bin.
  - **Tweaks:** lean visuals, Game Mode, hardware-accelerated GPU scheduling, startup delay, faster menus,
    background apps (Windows 10), classic right-click menu (Windows 11).
  - **Privacy:** advertising ID, tips, Start suggestions / recommendations, Settings suggestions, lock-screen tips,
    tailored experiences; diagnostic data opens Windows' own page.
  - **Tools:** power plans (and adding Ultimate Performance), hibernation file on / off, flush DNS, network reset,
    restart Explorer, System protection, Storage Sense.
  - Windows 10 / 11 is detected and settings that don't apply are hidden. Steps that need admin rights run in a
    second, elevated copy of DangerOS.exe that accepts only a fixed list of operations. Defender, the firewall,
    UAC, Windows Update and services are never touched, and there are no "debloat" scripts.

## What's new in v0.6 (dock, Explorer redesign, settings look)

- **Settings app in the widget-gallery look.** Every page uses the gallery panel's dark tinted
  glass (violet-navy), rounded rows, a clean sidebar with icons and blue `#4C8DFF` accent pills.
  Pages fade and rise in, switches use a spring with a little overshoot, sliders grow under the
  pointer, the selection pill glides along the sidebar. Animations stop by themselves (the frame
  timer runs only while something moves). Windows 10 gets rounded window corners too.
  New pages: **Themes** (one click sets Explorer, widgets and dock together: Gallery Dark,
  Clear Glass, Frost, Midnight; plus the accent colour) and **Dock**.
- **File Explorer, redesigned (Windows 10).** Three looks on the Explorer page:
  - **Gallery Dark (new default):** tint `#1A1826` at 66 % over the blur, so the content reads
    like the gallery panel instead of a muddy wallpaper smear.
  - **Clear glass:** the v0.5 look.
  - **Frost:** brighter, cool frosted glass.
  The new parts behind them, each with its own switch:
  - **One-colour toolbar band:** the title strip, ribbon and address row are painted in the tint
    colour, so there is no black / grey / blur seam. Windows 10 still draws its dark frame behind
    the minimize / maximize / close buttons; that small block stays.
  - **Rounded selection:** selected and hovered files and folders become soft accent pills (file
    list and navigation tree).
  - **Collapse the ribbon:** Windows' own Ctrl+F1 setting for new folder windows; Danger OS saves
    your previous value and puts it back when you turn it off or uninstall.
  - **Navigation pane shade** and **text shadow strength** sliders.
  A config written by v0.5 is switched to Gallery Dark once (your accent is kept unless it was
  the old default).
- **Danger OS Dock (new, `DangerOS-Dock.exe`).** A floating glass dock at the bottom of the screen in
  the gallery-panel material (your wallpaper, blurred once and cached, plus the tint):
  - your pinned apps with their real icons (the shell's 256 px icons), dots under open apps
    (also open apps you did not pin), Downloads and Recycle Bin after a divider;
  - click to open, to bring forward, or to minimise the app you are in; middle-click for a new
    window; right-click for its windows, New window, Keep in Dock, Show in Explorer and Close;
  - smooth magnification under the pointer, a label above the icon, a bounce while an app opens;
  - auto-hide, choice of display, "keep windows clear of the dock", three styles;
  - **Windows taskbar:** Keep, **Glass** (translucent tinted taskbar, also without the dock) or
    **Hide** (only while the dock runs; restored on quit, crash, sign-out, by `disable.cmd`, and
    by DangerOS.exe if the dock dies).
  - It sleeps until you point at it or an app opens or closes: 0 % CPU at idle.
- DangerOS.exe starts and stops the dock to match `dock.toml`, like the widgets; the tray menu has
  **Danger OS Dock** and **Desktop widgets** switches.

Previews: `dist/screens/v06-settings-*.png` (every page), `v06-dock-desktop.png`,
`v06-dock-magnify.png`, `v06-dock-menu.png`, `v06-dock-styles.png`, and the concept mock-ups
`v06-explorer-gallery-dark.png`, `v06-explorer-clear-glass.png`, `v06-explorer-frost.png`,
`v06-explorer-gallery-dark-bright-wallpaper.png`.

## What's new in v0.5 (widgets redesign)

- **New look: Glass (cached) renderer, the default.**
  - Each monitor's wallpaper is read with its fit mode, then blurred and saturated once into a
    cache. Each widget samples its own area of that cache.
  - Widgets are drawn with per-pixel alpha (UpdateLayeredWindow): smooth 22 px corners, a tint
    gradient, a specular rim and inner glow, edge refraction, light grain and a built-in shadow.
  - The blur is redone only when the wallpaper, the displays or the DPI change.
  - Windows' acrylic remains available as **Live blur**.
- **Themes:** Liquid (default), Frost, Midnight and Accent, plus custom tint, opacity and corner
  radius. Auto follows Windows light or dark mode. Theme presets in settings can also apply to
  Explorer glass.
- **Type and icons:** Segoe UI Variable, a 16 px grid and vector icons (no emoji). Hovering
  lifts a widget slightly.
- **Sizes:** small, medium and large (2×2, 4×2, 4×4) on a snap grid.
- **Redesigned widgets:**
  - clock, digital or analog
  - date and calendar
  - weather, with hourly and daily forecasts. The city is found by IP or by searching, with
    London when lookup fails.
  - system stats, as rings or a sparkline
  - media, with the album art as a blurred background and a progress bar
- **New widgets:**
  - battery, network speed and disk drives
  - to-do, edited inline
  - countdown, and timer/pomodoro
  - world clocks, photo frame and quote of the day
  - app launcher with real icons
  - quick toggles for dark mode, Night light and volume
- **Edit mode:**
  - drag with snapping and alignment guides
  - right-click menu with size, theme, settings, remove and lock
  - **Add widget** gallery with live previews
  - positions saved per monitor
- **Settings → Widgets:**
  - gallery with real previews, rendered by the engine with your theme
  - style presets and renderer choice
  - per-widget options, including weather city search, photo folder, world-clock zones and
    to-do items
- **Settings → Performance:** shows the widgets engine's render times, CPU and RAM.
- **Lighter at idle:**
  - nothing redraws unless it changed
  - the clock ticks once a minute, aligned to the minute
  - stats are sampled every 2 s, only while visible
  - everything pauses while windows cover the desktop, the session is locked or the display is off
  - weather is cached for 30 min, and the media API loads only when needed
  - targets: under 1 % CPU at idle and under 25 MB RAM
- Your v0.4 `widgets.toml` is migrated automatically. Widgets are laid out again on the grid.

Previews: `dist/screens/v05-desktop-{liquid,frost,midnight,accent}.png`, `v05-themes.png`,
`v05-edit-mode.png`, `v05-gallery.png`, `v05-large.png` and `v05-catalog-1..5.png`. Settings
window: `dist/screens/0*.png`.

## What's new in v0.4.1 (CPU fix)

v0.4 could keep a CPU core busy (reported: one process at ~37% CPU, "Very high" power use on
Windows 10 19045). v0.4.1 removes the feedback paths that could loop and adds a self-protection
watchdog to every part, so a runaway path is named in the log and switched off on its own.

- **Glass engine (inside Explorer):** the Windows 10 resize hook (new in v0.4) no longer re-sends
  the blur clip rectangle or the title-band margins to DWM unless they actually changed, cannot
  re-enter itself, and is rate-limited per window. Live slider changes only re-send the accent
  when it differs. Reload events are coalesced (max 25 applies/s). The navigation-tree background
  fix gives up on a tree that keeps resetting its colour instead of repainting it forever.
- **Widgets:** a widget whose Direct2D target was half-created no longer receives endless
  WM_PAINTs; a render target that keeps getting lost is retried every 3 s instead of in a tight
  loop (which also wrote a log line per attempt). Tint/opacity changes no longer re-render the
  shadows on the CPU.
- **Settings window:** an animation that does not settle within 3 s stops its frame timer.
- **Logs** are rate-limited (20 lines/s) and size-capped in all three parts.
- **Watchdog** (all three processes, checked every 10 s): if the process uses more than 15% CPU
  while one of Danger OS's paths is running hot, it logs a `watchdog:` line with per-feature rates
  and a `backoff:` line for the feature it switched off. Nothing is logged when all is normal.

## What's new in v0.4

- **Settings window.** Left-click the tray icon (or run `DangerOS.exe` again). It is glass itself,
  dark, with your accent colour. Pages:
  - **Home:** status, master switch, a live preview (real glass with your tint), tint presets,
    tint strength, and quick switches.
  - **Explorer glass:** material (Blur / Acrylic / Mica on Windows 11 / Lite), colour picker with
    presets and hex input, tint strength, see-through content, glass text, per-part switches
    (navigation pane, ribbon and tab strip, status bar, address and search bar), glass title bar
    and readability.
  - **Widgets:** on/off, Edit layout (drag widgets on the desktop), theme, material, opacity,
    corner radius and accent (or "Match Explorer glass"), add widgets (clock, date, calendar,
    system stats, media, weather, notes, launcher), and per widget: show/hide, size, remove and
    its own options (seconds and 24-hour for the clock, city and units for weather, note text,
    launcher apps).
  - **Performance:** Lite mode, Lite mode on battery, Start with Windows, Reduce motion, and live
    CPU and memory of Danger OS's processes.
  - **About:** version, open log, open settings folder, restart Explorer, restore defaults,
    uninstall.
  Every change applies live. Sliders preview while you drag and save when you let go.
- **Glass title bar (Windows 10, experimental, off by default).** Explorer stretches the window
  frame over the title strip *and* the ribbon tab row, and Windows 10 paints that band with its
  dark frame colour over the glass. That's why the top looked default. Danger OS now hands DWM a
  smaller band that only covers the caption buttons, so the tab row (File / Home / Share / View)
  becomes glass. The minimize / maximize / close buttons stay where Windows draws them. If they
  look wrong, turn the switch off.
- **Address and search bar** can be glass too, with a faint fill so the boxes stay visible.
- **Nicer defaults:** "auto" tint is now a deep slate (dark mode) or soft white (light mode), tint
  strength 35%, and a new **readability** option (on by default) adds a soft 1 px shadow under
  text on glass. With readability on, "auto" never gets thinner than 30% and Lite never thinner
  than 50%, so text stays readable on bright wallpapers.
- **Desktop widgets:** DangerOS.exe starts and stops `DangerOS-Widgets.exe` (same folder) to match the
  Widgets switch, and stops it when you quit or uninstall.
- **Lite mode on battery** (optional).
- **Live updates are cheap:** dragging the tint slider only re-sets the accent in Explorer; it no
  longer repaints every folder window.

### Updating from v0.3

Quit the old Danger OS (tray → Quit), replace the files, start the new `DangerOS.exe`, then use
**Restart Explorer** (Home shows a banner for it). Explorer keeps the old engine loaded until it
restarts. Your settings are kept; new options get their defaults.

## What's in the zip

| File | What it is |
|---|---|
| `DangerOS.exe` | Tray app and settings window. Holds your settings, starts and stops the effect and the widgets, loads the DLL into Explorer. |
| `danger_glass.dll` | The glass engine. It runs inside `explorer.exe`. |
| `DangerOS-Widgets.exe` | Desktop widgets engine (included when it was built). Started by DangerOS.exe. |
| `DangerOS-Dock.exe` | v0.6 dock and glass taskbar. Started by DangerOS.exe to match `dock.toml`. `--restore-taskbar` shows a hidden taskbar again. |
| `uninstall.cmd` | Turns the effect off, stops the widgets and the dock, gives back the taskbar and the ribbon setting, removes Danger OS from startup and restarts Explorer. |
| `disable.cmd` | Emergency off switch. Restores Explorer windows and shows the taskbar again right away. |
| `config.example.toml` | Every setting, with comments. |
| `files\dangerfiles.exe` | Danger Files, the file manager (with `directlook.exe` for the Space preview and its helpers). |

## Install and run

1. Unzip to a folder you'll keep, for example `C:\Tools\DangerOS`. Keep the files together.
2. Double-click `DangerOS.exe`. The settings window opens, a glass-disc icon appears in the tray,
   and open Explorer windows turn to glass. No admin rights are needed.
3. **Left-click** the tray icon for the settings window. **Right-click** for the quick menu
   (Settings, Enabled, Effect, Lite, Tint, Tint opacity, See-through, Run at startup, Open
   settings file, Open log, Restart Explorer, Uninstall, Quit).
4. Running `DangerOS.exe` again while it's running just opens the settings window.
   "Start with Windows" starts it with `--tray`, so no window pops up at sign-in.

Settings are stored in `%APPDATA%\DangerOS\config.toml`, widgets in `%APPDATA%\DangerOS\widgets.toml`,
the dock in `%APPDATA%\DangerOS\dock.toml` (it caches app icons in `dock-icons\`).
Hand edits are picked up straight away.

Windows SmartScreen or antivirus may warn you, because the binaries are unsigned and the app
loads a DLL into Explorer. That's expected for this kind of tool.

## Turning it off and uninstalling safely

- **Quick off:** the master switch on Home, or tray menu → uncheck **Enabled**.
- **Quit:** tray menu → **Quit**. This stops the effect and the widgets. The DLL stays loaded but
  idle until Explorer restarts.
- **Emergency:** run `disable.cmd` (or `DangerOS.exe --disable`). It also shows a taskbar the dock hid
  (`DangerOS-Dock.exe --restore-taskbar` does only that).
- **Dock off:** Dock page or tray menu → uncheck **Danger OS Dock**, or right-click the dock → Turn off
  the dock. The taskbar comes back as it was.
- **Uninstall:** About → **Uninstall Danger OS…**, tray menu → **Uninstall…**, or `uninstall.cmd`. This
  restores every Explorer window, stops the tray app and the widgets, removes the startup entry,
  restarts Explorer cleanly (Restart Manager) so the DLL is unloaded, and offers to delete
  `%APPDATA%\DangerOS`. Then delete the Danger OS folder.
- **Safe mode:** hold **Esc** while Danger OS loads into Explorer. The DLL then stays inactive.
- **Crash guard:** if Explorer restarts 3 times within 2 minutes while Danger OS is on, Danger OS turns
  its effect off by itself and shows a notification. The widgets engine is not restarted more than
  3 times in 2 minutes either.
- **Last resort:** sign out and back in. The glass only changes Explorer in memory and never patches
  system files. The registry is changed only by its own startup entry under `HKCU\...\CurrentVersion\Run`
  and by Optimize tools you switch on; those are recorded in `%APPDATA%\DangerOS\optimize-undo.txt` and
  Optimize > Overview > **Undo all** puts them back.

## Troubleshooting: the log

Tray menu → **Open log**, or open `%APPDATA%\DangerOS\dangeros.log`. Both DangerOS.exe (`[daemon]`)
and the engine inside Explorer (`[dll pid …]`) write to it. Only rare events are logged, so the
file stays small; it's rotated to `dangeros.old.log` once it grows past 1 MB.

| Log line | Meaning |
|---|---|
| `explorer.exe processes in this session: [...]` | The Explorer processes found. Two or more means folder windows run in a separate process. |
| `inject pid N: ... loaded=true/false` | Whether the engine loaded into that Explorer process, and through which thread. |
| `danger_glass v0.5 loaded into explorer.exe pid N ... build ...` | Written from inside Explorer. If it's missing, the engine never loaded (antivirus, or the hook failed). |
| `watchdog: explorer cpu X% ... per second: apply=… subclassPos=… folderPaint=… <- Danger OS hot path` | v0.4.1: Explorer was busy and one of Danger OS's counters was abnormal. The counter names the path (subclassPos/accentRect/extend = Windows 10 resize hook and title band; folderPaint/glassText = see-through backgrounds and text; treeSetBk = navigation pane; apply/reload/wca = settings updates). |
| `watchdog: ... (Danger OS counters normal: not Danger OS)` | Explorer was busy for its own reasons (copying, thumbnails...), not because of Danger OS. |
| `backoff: ...` | v0.4.1: the watchdog switched the named feature off in this Explorer (or widgets / tray app) until it restarts. Please send this line with a bug report. |
| `[widgets pid N] watchdog: widgets cpu X% ... paint=… rtRecreate=… posChanged=…` | Same for DangerOS-Widgets.exe (written to `widgets.log`). |
| `hooks: ... =1/0` | Which API hooks were installed (1 = OK). |
| `found folder window ...` / `new folder window ...` | Folder windows the engine manages. |
| `apply ...: acrylic accent ... frame not extended (Win10) hr=0x00000000, SetWindowCompositionAttribute=ok` | The glass effect was set (Windows 11 shows `extend(-1)`). Anything else here is a DWM problem. |
| `Windows 10 path: ... DwmUpdateAccentBlurRect(#159)=1 SetWindowSubclass=1` | The Windows 10 helpers were found. |
| `first hit: content cleared into ...` | Which surface the file list or tree draws its background into (diagnostics). |
| `window ... classes: ...` | The window's child-window classes, once per window. |
| `theme class seen ...` | The theme parts Explorer draws with (the first 48). |
| `first hit: ...` | Each clearing technique logs once when it first takes effect. If a part stays opaque, the missing `first hit` line shows which technique didn't fire. |
| `first hit: glass title band: top margin A -> B (caption buttons)` | v0.4 glass title bar is active: DWM's frame band was cut from A to B pixels. |
| `first hit: address/search box background made glass (theme "...")` | v0.4: the address or search box background was turned into glass. |
| `first hit: readability: text shadow drawn under glass text` | v0.4: text shadow is working. |
| `settings window opened (W x H px, dpi N)` / `settings: blur accent ok` | The settings window and its own glass. |
| `widgets: started ...` / `widgets: stopped` | DangerOS-Widgets.exe was started or stopped to match the Widgets switch. |
| `config v0.6: style_flags=... band=#... pills=... shadow=... navShade=...` | v0.6 look settings as the engine inside Explorer read them. |
| `first hit: toolbar band filled with the tint colour` / `ribbon buffer pre-filled` / `caption-button area left clear` | The one-colour band is working (and which technique reached the ribbon). If the ribbon stays black, none of these appear. |
| `first hit: selection drawn as a rounded accent pill` | Rounded selection is working. |
| `dock: started ...` / `dock: DangerOS-Dock.exe exited ...` / `dock: taskbar restored (...)` | DangerOS.exe side of the dock; the last one names why the taskbar was given back. |
| `ribbon: collapsed ...` / `ribbon: restored ...` | The Collapse-the-ribbon setting was written / put back. |
| `[dock pid N] ...` in `dock.log` | The dock itself: `wallpaper: blur cache WxH built in N ms`, `taskbar: hidden/restored/glass removed`, `watchdog:` / `backoff:` lines as in the other parts. |

If something looks wrong, please send the log along with a screenshot.

## How it works

1. `DangerOS.exe` loads `danger_glass.dll` into Explorer for a moment, using a documented
   `SetWindowsHookEx(WH_GETMESSAGE)` hook. The DLL pins itself in memory and the hook is removed
   straight away.
2. Inside Explorer, the DLL uses MinHook to hook a few APIs:
   - `CreateWindowExW`, to catch new folder windows.
   - `DwmExtendFrameIntoClientArea` and `DwmSetWindowAttribute`, so Explorer doesn't undo the effect.
   - `GetThemeColor`, `DrawThemeBackground(Ex)`, `BeginPaint`, `EndPaint`, `FillRect`, `PatBlt`
     and `ExtTextOutW`, to replace opaque backgrounds with clear glass (see "What changed in v0.2").
   - `DrawTextW`, `DrawTextExW`, `DrawThemeText` and `DrawThemeTextEx`, to redraw text with
     correct alpha, so it doesn't disappear on glass.

   Painting changes only apply while Explorer is painting a folder window that Danger OS manages.
   The rest of Explorer (taskbar, desktop, Start menu) is left alone.
3. The effect itself:
   - **Windows 10:** `SetWindowCompositionAttribute` with an accent policy: blur, acrylic, or
     transparent gradient for Lite. The frame is *not* stretched over the window, because Windows 10
     would paint it in the solid title colour. The blur is clipped to the visible window.
   - **Windows 11 22H2+:** `DWMWA_SYSTEMBACKDROP_TYPE` (Mica = 2, Acrylic = 3, Mica Alt = 4).
     Blur and Lite use the accent policy.
   - **Windows 11 21H2:** the `DWMWA_MICA_EFFECT` attribute.
4. Settings go from `config.toml` to a 64-byte shared-memory block (`shared/danger_shared.h`), so
   Explorer never parses files. A per-process event tells the DLL when to re-read it. While you drag
   a slider, DangerOS.exe publishes at most every 50 ms and does not write the file; the DLL then only
   re-sets the window's accent (no repaint), so dragging the tint slider stays smooth.
5. **Settings window:** a borderless Win32 window. DWM draws the glass behind it (Windows 10 blur
   accent; Windows 11 22H2+ acrylic backdrop). The UI is drawn on the CPU with tiny-skia (shapes)
   and fontdue (Segoe UI from `C:\Windows\Fonts`) into a premultiplied 32-bit bitmap, blitted with
   `BitBlt`, which keeps per-pixel alpha. It repaints only on input and during short animations.

### Performance

There's no polling anywhere.

- The tray app sleeps in `MsgWaitForMultipleObjectsEx`. It wakes only for tray clicks, a change to
  the settings file, Explorer restarting, or a foreground switch to an Explorer window.
- The DLL's single worker thread sleeps on two kernel events: settings changed, and light/dark
  theme changed.

So expected idle CPU is 0%. While you're using Explorer, the extra work only happens when it
repaints: a few extra GDI calls per text run (two with the readability shadow). The blur itself
is done by DWM and costs the same as for any other Acrylic or Mica window; it works on integrated
graphics. Lite mode skips blur completely.

The settings window costs nothing when closed (its memory is freed). While open, a full repaint
takes about 10 ms of one core at 150% scaling (measured on Linux with the same drawing code), and
it only repaints on clicks, hovers that change something, drags and ~150 ms animations. Hovering
without changing anything runs a layout-only pass (~0.15 ms). The Performance page refreshes its
numbers once a second.

## Known limits (v0.6)

- **None of v0.6 has run on Windows yet.** Riskiest first:
  - **Taskbar hiding** uses the taskbar's auto-hide state plus hiding its windows. Every exit path
    restores it, but if the dock and DangerOS.exe are both killed, auto-hide may stay on: run
    `disable.cmd`, or turn "Automatically hide the taskbar" off in Windows' taskbar settings. The
    Start menu may briefly show the taskbar; the dock hides it again (it gives up after 40 times in
    10 s rather than fight Explorer).
  - **Glass taskbar** is set from outside Explorer and re-applied on events (focus changes, Start,
    settings changes). Explorer resets it sometimes, so it can flash opaque for a moment.
  - **Explorer band and pills** depend on how the Windows 10 ribbon and the file list paint (they
    are DirectUI). The log's `first hit` lines show which techniques reached them. Windows 10 always
    keeps its own dark frame behind the caption buttons; that block cannot be tinted safely.
  - **Collapse the ribbon** writes `MinimizedStateTabletModeOff` (Explorer's own value). Open
    windows keep their ribbon until reopened or Explorer restarts.
  - **Icons:** apps without a large icon are scaled up and can look soft; UWP/Store apps are
    matched through their frame window and may not show a running dot. Pinning by drag and drop
    and reordering in the dock itself are not in v0.6 (use the Dock page).
  - **Dock glass** is your wallpaper, blurred once (like the widgets), not a live blur of the
    windows behind it. With "keep windows clear of the dock" on (the default), only the wallpaper
    is ever behind it. Per-monitor wallpapers and Span are approximated.
  - Centred taskbar icons were not done (they need UI Automation on Explorer's taskbar).

## Known limits (v0.5)

- **v0.5 hasn't run on Windows yet.** The riskiest parts are listed below.
- **Wallpaper fit modes:** fill, fit, stretch, tile, centre and span are read from the registry and
  reproduced by Danger OS. If the glass behind a widget looks shifted, or doesn't match the wallpaper
  (most likely with *Span*, slideshows, Spotlight or a solid colour), switch the renderer to
  **Live blur** and send the log.
- **Per-monitor DPI:** widgets are per-monitor DPI aware (V2). Mixed-DPI setups and moving a
  widget between monitors haven't been tested.
- **Layered windows on integrated graphics:** each content change re-uploads that widget's bitmap,
  which is about 0.5 MB for a medium widget at 100 %. That's cheap when it happens once a minute.
  Dragging and hover animations upload every frame for at most 200 ms.
- **Album art** comes from GSMTC. Some players don't provide it; the widget then uses a gradient.
- **Weather by IP** uses ipwho.is with ip-api.com as fallback, and the fallback is HTTP only.
  VPNs give the VPN's city. Set a city manually if it's wrong.
- Live blur keeps the v0.4 behaviour: square corners on Windows 10 and a separate shadow window.

### Earlier limits (still apply)


- v0.4's settings window, glass title bar, address/search glass and readability shadow haven't
  been verified on Windows yet either.
- **Glass title bar (Windows 10):** the strip with the caption buttons keeps Windows' translucent
  dark frame colour (Windows 10 has no public way to change it without breaking the caption
  buttons). Only the tab row below it becomes fully clear. It's off by default.
- **Settings window on Windows 10** has square corners (Windows 10 can't round a glass window
  cleanly). Its text is drawn by Danger OS with Segoe UI, not ClearType, so it looks slightly softer
  than system text.
- **Address bar:** while you type in it, the caret may be hard to see on glass. Turn off
  "Address and search bar" if it bothers you.
- **Ribbon (Windows 10):** parts the ribbon draws through other paths may stay opaque. Collapse
  the ribbon (Ctrl+F1) for the cleanest look.
- **Some text may look wrong.** Text drawn with `ExtTextOutW` using per-character spacing isn't
  redrawn. If a label looks faded, turn off **See-through content area**.
- **Windows 11:** the WinUI/XAML command bar and header keep their own styling. Blur on 22H2+ may
  behave differently (Microsoft changed it); use Acrylic or Mica there.
- **Acrylic on Windows 10** can lag while you drag windows (a DWM issue since 1903). Blur is the
  default and the smoothest.
- **Lite mode on battery** applies to Explorer glass only, not the widgets.
- **Refraction / lens distortion** needs a custom DWM shader hook (OpenGlass-style). Not planned
  for the near term.
- Windows on ARM and 32-bit Windows aren't supported.

## Building from source

**Linux cross-compile (how the release zip was made):**

```bash
sudo apt install g++-mingw-w64-x86-64-posix gcc-mingw-w64-x86-64-posix zip
rustup target add x86_64-pc-windows-gnu
./build.sh            # also runs widgets/build.sh when it exists
./build.sh screens    # plus PNG renders of the settings window, the dock and the Explorer concepts in dist/screens/
```

**Windows (MSVC):** Visual Studio 2022 Build Tools (C++ workload, includes CMake), Rust and Git, then
`powershell -ExecutionPolicy Bypass -File .\build.ps1` (add `-NoFiles` to skip Danger Files, the slow part).
GitHub Actions runs the same build on every push (`.github/workflows/windows.yml`).

### Layout

```
daemon/          Rust tray daemon (DangerOS.exe): config, tray, injection, widgets process, settings window host
daemon/ui/       danger-ui: the settings UI (tiny-skia + fontdue), OS independent; examples/preview.rs renders PNGs
glass/           C++20 DLL (danger_glass.dll) + CMake + vendored MinHook
shared/          danger_shared.h - the binary settings contract (mirrored in daemon/src/shared.rs)
widgets/         DangerOS-Widgets.exe (its own workspace and build.sh)
dock/            DangerOS-Dock.exe (v0.6): src/core.rs (layout, springs, drawing, menu; OS independent),
                 src/win.rs (layered window, shell hook, icons, wallpaper, taskbar), src/bin/preview.rs
scripts/         uninstall.cmd, disable.cmd
daemon/src/optimize/  Optimize: sampler, startup apps, cleaner, tasks, disk, tweaks, undo journal, elevated helper
apps/files/      Danger Files (its own Cargo workspace; based on rustyfiles, MIT)
shared/res/      logo-suite.svg / logo-files.svg (+ 16-32 px variants), .ico and 256 px PNGs
```

## Credits and licence

Danger OS is MIT licensed (see `LICENSE`). It uses MinHook (BSD-2-Clause). The approach was inspired
by **ExplorerBlurMica** by Maplespe and ALTaleX (LGPL-3.0). No code from it is included. See
`THIRD_PARTY_NOTICES.md`.

Danger Files is based on rustyfiles by gelenmedya (MIT); its licence is in `apps/files/LICENSE` and the
release zip.
