# v0.6 widgets part (for the top-level CHANGELOG)

Not run on Windows yet. Cross-compiled on Linux.

**Widgets: iOS look (new default)**
- New default theme **iOS** ("auto" = iOS Light / iOS Dark from Windows' app mode); Liquid, Frost,
  Midnight, Accent and Custom stay.
- Apple widget sizes (170×170, 364×170, 364×382 pt, scaled by DPI) on a 97-DIP grid.
- Continuous-curvature (superellipse) corners everywhere.
- Vibrant material (saturated, lightness-banded wallpaper blur), Apple system colours, SF-style type
  scale; opaque sky / black / paper cards for Weather, Activity, Notes and Calculator.
- Clock styles: iOS (Lock Screen), Pixel (dot matrix, round/square dots, glow, blinking colon,
  device-pixel snapped), Flip, Analog (iOS Clock face) and Minimal.
- Redesigned: Calendar (Up Next), Weather, Batteries, Music, Reminders, Photos, Activity rings,
  Notes and stickies, Countdown, World Clock.
- New: System Graph, Screen Time, Calculator, Clipboard history (opt-in), Moon phase, Sunrise &
  Sunset, Uptime, Search, Recycle Bin, Volume & Brightness, Wallpaper Palette (29 kinds).
- Spring animations for hover, add, remove, resize and drag; cached frames, no re-render per frame;
  drag moves the window only; optional jiggle; `animations = false` turns them off.
- Gallery: search, full-size live preview, clock style chips, size dots, Add Widget.
- Config format 6; v0.5 files migrate once (`widgets.v5.toml` kept), positions rescaled per
  monitor edge.
- Watchdog: new `animFrame` counter and an "animations off" backoff.
- Previews: `dist/screens/v06-widgets-*.png`; settings thumbnails: `dist/screens/gallery/`.
