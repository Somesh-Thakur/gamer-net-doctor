<div align="center">

<img src="static/logo.svg" width="96" alt="Gamer Net Doctor logo">

# Gamer Net Doctor

**Find out why your game lags. Then fix it in one click.**

A free, open-source Windows app for gamers: a speed test that shows lag spikes, a deep scan that finds and fixes connection problems, and a pre-game cleanup.

[![Latest release](https://img.shields.io/github/v/release/Somesh-Thakur/gamer-net-doctor?label=download&color=7c5cff)](https://github.com/Somesh-Thakur/gamer-net-doctor/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/Somesh-Thakur/gamer-net-doctor/total?color=3ddc97)](https://github.com/Somesh-Thakur/gamer-net-doctor/releases)
[![CI](https://github.com/Somesh-Thakur/gamer-net-doctor/actions/workflows/ci.yml/badge.svg)](https://github.com/Somesh-Thakur/gamer-net-doctor/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-98a2c4)](LICENSE)
![Windows](https://img.shields.io/badge/Windows-10%20%7C%2011-0078d4)

[**Website**](https://someshthakur.tech/gamer-net-doctor/) · [**Watch the 21-second demo**](https://someshthakur.tech/gamer-net-doctor/#demo) · [**Download for Windows**](https://github.com/Somesh-Thakur/gamer-net-doctor/releases/latest) · [Report a problem](https://github.com/Somesh-Thakur/gamer-net-doctor/issues)

<img src="site/assets/home.png" width="860" alt="Gamer Net Doctor after a speed test: download, upload, ping, a live speed trace with amber lag-spike marks, and the path from your PC to the internet">

</div>

## What it does

<a href="https://someshthakur.tech/gamer-net-doctor/#demo"><img src="site/assets/promo.jpg" width="720" alt="Play the 21-second demo video"></a>

**▶ [Watch the demo](https://someshthakur.tech/gamer-net-doctor/#demo)** (21 seconds, with sound)
- **Speed test**: download, upload, ping, jitter, packet loss, and *lag under load* (bufferbloat), the thing that makes your game stutter while someone else downloads.
- **Game regions**: real ping to Steam's relay servers around the world. Pick your region and every test checks it.
- **Deep scan**: works out where the problem is (your PC, your WiFi, your router or your provider), then splits it into *We can fix this* and *You can fix this*.
- **Pre-game cleanup**: lists apps eating your CPU, memory or bandwidth and closes the ones you tick.

No account, no ads, no tracking. Nothing runs in the background when the window is closed.

| A speed test that shows the lag | Pre-game cleanup |
|---|---|
| <img src="site/assets/live.png" alt="A speed test running with a live upload trace"> | <img src="site/assets/cleanup.png" alt="The cleanup screen listing apps with CPU and memory use"> |
| **Deep scan** | **Ping to game regions** |
| <img src="site/assets/scan.png" alt="The deep scan screen showing the path it checks"> | <img src="site/assets/regions.png" alt="Ping to Steam relay regions around the world"> |

## Download

Get the latest `Gamer.Net.Doctor_x.y.z_x64-setup.exe` from [Releases](../../releases/latest). The app updates itself when a new version is out.

**"Windows protected your PC"?** The installer isn't code-signed yet. Click **More info**, then **Run anyway**. The code is all here to check, and every release is built from it by GitHub Actions.

## What each fix changes

Every change is saved before it's made. **Undo all changes** on the deep-scan screen puts everything back.

| Fix | What it does | Undo |
|---|---|---|
| Faster DNS | Sets your network's DNS to the fastest of Cloudflare, Google or Quad9, then clears the DNS cache. Only offered when your current DNS is measurably slow; never offered if you use a VPN or a local DNS app. | Restores your previous DNS (or automatic) |
| WiFi power saving off | Sets *Wireless Adapter Settings → Power Saving Mode* to *Maximum Performance* in your power plan. Only offered when ping spikes show it's napping. | Restores the previous setting |
| Leave power saver | Switches from *Power saver* to *Balanced*. | Switches back |
| Close apps | Asks the apps you tick to close, just like clicking X, so they can still ask to save your work. *Force close* is a separate button. | Reopen them yourself |

Fixes that change Windows settings show one Windows permission prompt. Say no and nothing changes.

Things we **don't** do: registry "tweak packs", disabling Windows Update, installing drivers, logging into your router.

## Suggest a change to the app lists

Which apps are never touched and which are recommended to close live in [`lists/process-lists.json`](lists/process-lists.json). Open a pull request; the app picks up the new list within a day, with no update needed.

## Build it yourself

Needs Rust (stable), Node 22 and the Visual Studio C++ build tools.

```powershell
npm install
npm run tauri dev
```

```powershell
cargo test --manifest-path src-tauri/Cargo.toml
```

## Releasing (maintainers)

1. Add the repo secret `TAURI_SIGNING_PRIVATE_KEY` with the contents of your updater private key (`%USERPROFILE%\.tauri\gamer-net-doctor.key`). Never commit that file.
2. Bump `version` in `src-tauri/tauri.conf.json`, commit, then push a tag: `git tag v0.1.0; git push --tags`.

GitHub Actions builds the installer and publishes it with the update manifest.

## License

MIT
