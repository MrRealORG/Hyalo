# Danger Files

The file manager of the Danger OS suite: tabs, dual panes, archives that open like folders, a preview on Space, and a
listing that never waits on the disk. Native Rust (GPUI), Windows 10 and 11.

Built separately from the rest of the suite (it is its own Cargo workspace):

```powershell
cd apps\files
cargo build --release -p rf-app -p rf-dialog -p rf-shellguard -p rf-elevate -p rf-launcher
```

Outputs `dangerfiles.exe`, `directlook.exe` (Space preview), `dangerfiles-shellguard.exe`, `dangerfiles-elevated.exe`,
`dangerfiles-launcher.exe` and `dangerfiles_dialog.dll` in `target\release`.

## Differences from the upstream project

Danger Files is based on rustyfiles by gelenmedya (MIT, see `LICENSE`). Changes made for Danger OS:

- renamed (exe names, window titles, app-data folder `%APPDATA%\dangerfiles`, registry names, new icon); the interface
  shows "Danger Files" through one hook in `crates/rf-app/src/i18n.rs` (`APP_NAME`), so the translations stay as they are;
- no network calls to the upstream project: the Velopack update feed, the release-notes request, the speed-test result
  upload and the remote add-on list are switched off (`installer.rs`, `bench_view.rs`, `addons.rs`); the donation and
  "star on GitHub" strips are off; About links point to the Danger OS repository;
- removed: the macOS app and its bridge crate, the signing / MSIX / store packaging, the upstream CI workflows, funding
  files and translated READMEs.
