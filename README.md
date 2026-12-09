# Gamer Net Doctor

A free Windows app that tells gamers **why** their connection is slow or laggy, fixes what software can fix, and explains the rest in plain words.

- **Speed test**: download, upload, ping, jitter, packet loss, and *lag under load* (bufferbloat), the thing that makes your game stutter while someone else downloads.
- **Game regions**: real ping to Steam's relay servers around the world. Pick your region and every test checks it.
- **Deep scan**: works out where the problem is (your PC, your WiFi, your router or your provider), then splits it into *We can fix this* and *You can fix this*.
- **Pre-game cleanup**: lists apps eating your CPU, memory or bandwidth and closes the ones you tick.

No account, no ads, no tracking. Nothing runs in the background when the window is closed.

## Download

Get the latest `Gamer.Net.Doctor_x.y.z_x64-setup.exe` from [Releases](../../releases/latest). The app updates itself when a new version is out.

**"Windows protected your PC"?** The app isn't code-signed yet (we've applied for free signing for open-source projects). Click **More info → Run anyway**.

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

## "Windows protected your PC"

The installer isn't code-signed yet, so Windows SmartScreen may warn you the first time. Click **More info**, then **Run anyway**. The code is all here to check, and every release is built by GitHub Actions from this repo.

## License

MIT
