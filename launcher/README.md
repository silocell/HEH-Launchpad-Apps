# HWL Launcher

Every HWL Systems app in one place: the Launchpad apps, Chausima Design, Chausima Suite and the API pages.

- `ui/index.html`: the launcher screen, shared by every version. It plans the downloads and asks the app around it for a
  few jobs (download, unzip, remove, prepare, open) through `window.ipc`.
- `catalog.json`: the app list. The launcher reads it from GitHub, so a push here updates every launcher; it also has a
  built-in copy. Chausima Design apps come from design.civilinitiatives.org (`/apps.json` and `/packs/index.json`; the
  server makes a zip "pack" of each app, see chausima-mail `server/design/packs.py`).
- The apps themselves are in Rust: `../rust/hwl-launcher` (Windows, Mac, Linux: wry + tao).

**First run downloads everything**, so every app opens straight away afterwards. Design apps then work offline: they're
served from the computer at `hwl://design/` (`https://hwl.design/` on Windows) with the same paths as the website.
New versions download by themselves when the launcher starts.

- **Windows:** run `HWLLauncher.exe`. It installs itself for you (no admin): Start menu, desktop, Settings > Apps.
- **Mac:** open `HWLLauncher.dmg` and drag HWL Launcher to Applications.
- **Linux:** `sudo apt install ./hwl-launcher_1.0.0_amd64.deb`, or run `HWLLauncher-x86_64.AppImage` (it adds itself
  to the app menu).

Builds: GitHub Actions (`.github/workflows/rust.yml`) puts them on the `rust-builds` branch.
