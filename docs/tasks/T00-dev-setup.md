# T00: Dev environment setup (you do this, ~20 min)

**Depends on:** nothing. **Who:** you, with commands below (any AI can help debug).

Already on this PC: Python 3.13, Node, pnpm, git, uv. Missing: **Rust** and the **MSVC C++ build tools**.

## Steps
1. Install Visual Studio 2022 Build Tools with the "Desktop development with C++" workload:
   `winget install Microsoft.VisualStudio.2022.BuildTools --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"`
2. Install Rust: `winget install Rustlang.Rustup`, then open a new terminal and run `rustup default stable`.
3. Check: `rustc --version`, `cargo --version`.
4. Install the Tauri CLI: `cargo install tauri-cli --version "^2" --locked`.
5. WebView2 is already part of Windows 11, nothing to do.
6. `git init` in this folder and make a first commit of the docs.

## Acceptance criteria
- [x] `cargo --version` and `cargo tauri --version` both work
- [ ] The folder is a git repository with the docs committed (repo created, first commit waiting for the user's OK)

## Questions

## Done notes
2026-12-19: VS 2022 Build Tools (MSVC 14.44 + Windows 11 SDK), Rust 1.100.1 stable (rustup was already
present without a default toolchain), tauri-cli 2.13.1. `git init -b main` done, with a root `.gitignore`.
Open a **new** terminal before using cargo, so it picks up the updated PATH.
