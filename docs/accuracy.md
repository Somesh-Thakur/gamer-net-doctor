# Game monitor accuracy

Game monitor's FPS, 1% low and 0.1% low must be within **1%** of [PresentMon](https://github.com/GameTechDev/PresentMon)'s on the same run before a release ships. PresentMon is Intel's open-source frame-time tool that benchmark reviewers use. It's a development tool only and is never shipped with the app.

## How to run one comparison

1. Download `PresentMon-<version>-x64.exe` from PresentMon's GitHub releases.
2. Start the game and get into gameplay.
3. In an admin PowerShell window, start PresentMon:
   ```powershell
   .\PresentMon-x64.exe --process_name VALORANT-Win64-Shipping.exe --output_file pm.csv
   ```
4. In Gamer Net Doctor, open **Monitor** and press **Record**.
5. Play for at least 60 seconds: half in a calm scene, half in a busy one.
6. Press **Stop recording** in Gamer Net Doctor, then stop PresentMon with Ctrl+C.
7. Compare. `frames.csv` is in the folder the recording report links to:
   ```powershell
   $env:OURS="C:\Users\<you>\Documents\Gamer Net Doctor\VALORANT-Win64-Shipping 2026-12-10 21-05\frames.csv"; $env:PM="C:\path\to\pm.csv"; cargo test --manifest-path src-tauri/Cargo.toml --test presentmon_compare matches -- --nocapture
   ```

The test lines both frame lists up frame by frame, compares only the frames both tools captured, and fails if any of the three numbers differs by more than 1%.

## Results

| Game | API | Frames compared | FPS diff | 1% low diff | 0.1% low diff | Pass |
|---|---|---|---|---|---|---|
| Rocket League | DirectX 11 | | | | | |
| Godot 4.6 frame test (tools/frame-test) | DirectX 12 | 8065 | 0.00% | 0.00% | 0.00% | Yes |
| Valorant (The Range, with alt-tabs) | DirectX 11 | 18046 | 0.00% | 0.00% | 0.00% | Yes |
| R.E.P.O. | DirectX 11 | | | | | |
| Godot 4.6 frame test (tools/frame-test) | Vulkan | 7565 | 0.00% | 0.01% | 0.00% | Yes |
