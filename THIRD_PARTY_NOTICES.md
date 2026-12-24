# Third-party notices

FreeVoice itself is licensed under the GNU General Public License v3.0 (see [LICENSE](LICENSE)).
It uses the following components. All of them are under licences that allow use inside a GPL-3.0 program.

## Speech model (downloaded separately, not part of this repository or the installer)

**NVIDIA Parakeet TDT 0.6B v2** (`nvidia/parakeet-tdt-0.6b-v2`)
Copyright NVIDIA Corporation. Licensed under **Creative Commons Attribution 4.0 International (CC-BY-4.0)**.
Source: <https://huggingface.co/nvidia/parakeet-tdt-0.6b-v2> · Licence: <https://creativecommons.org/licenses/by/4.0/>
FreeVoice uses the int8 ONNX conversion published by the sherpa-onnx project
(`sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8`). The conversion changes the file format and numeric precision only.
The model is fetched to your PC by `scripts/setup-models.ps1`; FreeVoice does not redistribute it.

**Silero VAD** (`silero_vad.onnx`)
Copyright Silero Team. Licensed under the **MIT License**. Source: <https://github.com/snakers4/silero-vad>
Also fetched by `scripts/setup-models.ps1`.

## Libraries linked into the app

| Component | Licence | Notes |
|---|---|---|
| [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) (and the Rust crates `sherpa-onnx`, `sherpa-onnx-sys`) | Apache-2.0 | Speech recognition runtime |
| [ONNX Runtime](https://github.com/microsoft/onnxruntime) | MIT | Pulled in by sherpa-onnx |
| [Tauri 2](https://tauri.app) and its plugins | MIT OR Apache-2.0 | App shell |
| [cpal](https://github.com/RustAudio/cpal), [arboard](https://github.com/1Password/arboard), [windows-rs](https://github.com/microsoft/windows-rs), [tracing](https://github.com/tokio-rs/tracing), [serde](https://serde.rs), [anyhow](https://github.com/dtolnay/anyhow), [thiserror](https://github.com/dtolnay/thiserror), [ringbuf](https://github.com/agerasev/ringbuf), [crossbeam-channel](https://github.com/crossbeam-rs/crossbeam) | MIT and/or Apache-2.0 | |
| [SQLite](https://sqlite.org) and [rusqlite](https://github.com/rusqlite/rusqlite) | Public domain; MIT | Dictation history |
| [React](https://react.dev) and [React DOM](https://react.dev) | MIT | Settings and History UI |

The full dependency list is in `app/src-tauri/Cargo.lock` and `app/pnpm-lock.yaml`. A scan of the Rust dependency tree (about 500 crates) found only permissive licences (MIT, Apache-2.0, BSD, ISC, Zlib, Unicode-3.0, CC0, 0BSD, BSL-1.0, Unlicense, CDLA-Permissive-2.0) plus five crates under **MPL-2.0** (`cssparser`, `cssparser-macros`, `dtoa-short`, `selectors`, `option-ext`; build-time or UI-engine dependencies of Tauri), which MPL-2.0 section 3.3 allows to be combined with GPL-3.0 code. One dual-licensed crate (`r-efi`) offers `MIT OR Apache-2.0 OR LGPL-2.1-or-later`; FreeVoice uses it under MIT.

## Compatibility notes

- Apache-2.0 code may be combined with GPL-3.0 (but not GPL-2.0-only); this is why FreeVoice uses GPL-3.0.
- The CC-BY-4.0 model is data, loaded at runtime from a separate download, and is not distributed with FreeVoice. Its attribution requirement is met by this file and the README.
- Your own recordings and text are never part of this repository.

This file is a good-faith summary, not legal advice. If you find a mistake, please open an issue.
