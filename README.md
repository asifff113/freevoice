# FreeVoice

**Offline voice typing for Windows.** Press **Win+Space**, say what you want to write, and the words appear wherever your cursor is: ChatGPT, Claude, VS Code, Word, a browser, anything.

- **Private.** Speech recognition runs on your PC. No account, no cloud, no telemetry, no network calls.
- **Accurate.** Uses NVIDIA's Parakeet TDT 0.6B v2 model, which is far better with technical words than the built-in Windows voice typing (Win+H).
- **Light.** The installer is about 6 MB. The speech model is downloaded once, separately (see below).
- **Yours.** Add your own words ("My words") and fixes so names like "Claude", "pnpm" or "Tauri" come out right.

> **Status: early test build (v0.1.x).** It works, but expect rough edges. Please open an issue if something breaks.

## Download and install

1. Go to the [**Releases**](https://github.com/asifff113/freevoice/releases) page and download the newest `FreeVoice_x.y.z_x64-setup.exe`.
2. Run it. It installs for your user only and does not need administrator rights. (Windows SmartScreen may warn that the app is from an unknown publisher, because the installer is not code-signed yet. Choose **More info → Run anyway**.)
3. **Install the speech models (one time, about 650 MB).** The models are not inside the installer. From the same release page also download `setup-models.ps1`, then open PowerShell in the folder where you saved it and run:

   ```powershell
   powershell -ExecutionPolicy Bypass -File .\setup-models.ps1
   ```

   It downloads the speech model and the voice detector into `%LOCALAPPDATA%\FreeVoice\models` and skips anything that is already there. If you cloned this repo instead, run `scripts\setup-models.ps1` the same way.
4. Start **FreeVoice** from the Start menu. It lives in the system tray (bottom-right, near the clock).

## How to use it

| You do | What happens |
|---|---|
| **Tap Win+Space** (a quick press) | Hands-free dictation starts. Talk as long as you like; pause freely. Tap Win+Space again to stop. |
| **Hold Win+Space** | Push-to-talk: it listens while you hold the keys and stops when you let go. |
| **Esc** while dictating | Cancels. Nothing is typed. |
| **Tray icon → Settings** | Change the hotkey, hotkey mode, how text is inserted (paste or type), the model, CPU threads, and when the model unloads to save memory. |
| **Settings → My words** | Add names and technical terms so they are recognised and spelled your way. You can also add "replace this with that" fixes. |
| **Tray icon → History** | See recent dictations, copy or paste them again, and teach FreeVoice a correction. |

A small wave at the screen edge shows that it is listening.

Windows normally uses Win+Space to switch keyboard layouts. While FreeVoice runs, it takes over that shortcut. You can change the hotkey in Settings.

## System requirements

- Windows 10 or 11, 64-bit.
- About 700 MB of disk space for the models. The model loads into memory when you dictate and unloads after the idle time set in Settings.
- A microphone. No GPU is needed; it runs on the CPU.

## Known limits

- **Models are a separate download** for now (step 3 above). There is no in-app downloader yet.
- **English only.**
- **Programs running as administrator** reject the simulated paste/typing from a normal app. Dictation into an elevated window will not work unless FreeVoice is also run as administrator.
- Not code-signed yet, so SmartScreen warns on first run.
- Windows only.

## Privacy

FreeVoice does not send your audio or text anywhere. It makes no network connections while you dictate. The only network use is the one-time model download you start yourself with `setup-models.ps1`. Any future cloud feature will be off by default and clearly labelled. Dictation text is never written to the log at normal log levels.

Your last 500 dictations are kept in a History on this PC only (`%APPDATA%\FreeVoice\history.db`), so nothing you said gets lost. You can delete one, clear all, or turn it off in the History window or in Settings.

## Build from source

You need Windows, [Rust](https://rustup.rs) (stable), [Node.js](https://nodejs.org) 20+, [pnpm](https://pnpm.io), and the [Tauri 2 prerequisites](https://tauri.app/start/prerequisites/) (Visual Studio C++ build tools and WebView2).

```powershell
git clone https://github.com/asifff113/freevoice.git
cd freevoice
powershell -ExecutionPolicy Bypass -File scripts\setup-models.ps1   # models, once
cd app
pnpm install
pnpm tauri dev        # run in development
pnpm tauri build      # makes the installer under src-tauri\target\release\bundle\nsis\
```

Checks that must pass before a change is committed:

```powershell
cd app\src-tauri
cargo fmt --check; cargo clippy -- -D warnings; cargo test
cd ..; pnpm lint
```

The stack: Tauri 2 (Rust backend, React + TypeScript frontend), [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) for speech recognition, Silero VAD for voice detection, `cpal` for audio capture.

`bench/` is a separate Python (uv) evaluation lab that scores speech engines on your own recordings. It never ships inside the app. Your recordings stay on your PC and are not part of this repository.

## Documentation

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md): how the app is built and why
- [docs/ROADMAP.md](docs/ROADMAP.md): milestones
- [docs/tasks/](docs/tasks/): one ticket per piece of work
- [AGENTS.md](AGENTS.md): rules for AI coding agents working in this repo

## License

FreeVoice is free software under the **GNU General Public License v3.0**. See [LICENSE](LICENSE). Third-party components and the speech model have their own licences; see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
