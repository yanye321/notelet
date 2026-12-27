# Notelet

**A lightweight multi-tab notepad written in Rust: ready the moment it opens, with a clean, modern look.** GPU-rendered, no WebView; drafts survive closing. Paste, process, glance, close. No workspace, no file tree.

[简体中文](./README.md) | English

<img alt="Rust" src="https://img.shields.io/badge/Rust-100%25-b7410e?style=flat-square&logo=rust&logoColor=white" /> <img alt="GPUI Kit" src="https://img.shields.io/badge/UI-GPUI%20Kit-6e56cf?style=flat-square" /> <img alt="No WebView" src="https://img.shields.io/badge/WebView-none-2ea44f?style=flat-square" /> <img alt="Windows" src="https://img.shields.io/badge/Windows-priority-0078d4?style=flat-square&logo=windows&logoColor=white" /> <img alt="macOS" src="https://img.shields.io/badge/macOS-CI%20build-000000?style=flat-square&logo=apple&logoColor=white" /> <img alt="License" src="https://img.shields.io/badge/license-Apache--2.0-blue?style=flat-square" />

> Status: latest release v0.9. Windows is the main test platform; the macOS build is produced by CI and has not been fully verified on real hardware yet.

## Download

Get it from [Releases](https://github.com/yanye321/notelet/releases):

- **Windows (x64)**: `Notelet-<version>-windows-x64.zip`. Unzip and run `Notelet.exe`. It is portable: drafts, session and settings live in `data/` next to the program, so the whole folder can be moved; delete the `portable` file to store them in `%LOCALAPPDATA%\Notelet` instead. The program is not signed yet; if SmartScreen says "Windows protected your PC" on first run, click "More info → Run anyway".
- **macOS (Apple Silicon)**: install with Homebrew, which removes the quarantine attribute so the first launch is not blocked:

  ```bash
  brew tap yanye321/tap
  brew trust yanye321/tap   # recent Homebrew requires trusting third-party taps
  brew install --cask notelet
  ```

  Upgrade with `brew upgrade --cask notelet`. Or download `Notelet-<version>-macos-arm64.dmg` from the pre-release "Notelet <version> (macOS)" and drag Notelet into Applications. It is not signed with a Developer ID or notarized yet, so a manual install is blocked on first launch: go to System Settings → Privacy & Security and click "Open Anyway" near the bottom.

Each file comes with a `.sha256` checksum.

## Why

Most people use a Notepad++-style editor for quick jobs: paste some text, change a few lines, take a look. Config files, SQL, URL and script snippets, temporary AI chat content. You come back to this text over the next few days, but it is not important enough for your knowledge base, and certainly not worth launching an IDE like VS Code and waiting for hundreds of megabytes to load.

Yet the lightweight notepads look dated, while the editors with a modern look mostly run on a WebView or browser engine and are not light. Notelet wants both: **as light and fast as a classic notepad, with the polish of a modern editor**. It keeps only what quick editing needs (tabs, syntax highlighting, multi-cursor, find and replace, text tools, Markdown preview), leaves out projects, file trees, plugins and a terminal, and spends the effort on startup time, memory use, and the quality of the UI and interaction.

**What goes in**: config snippets (JSON, YAML, etc.), SQL command-line statements, URL / script fragments, temporary AI chat content.

**Lifecycle**: once a snippet is stable, move it to your knowledge base; once it is obsolete, delete it. Notelet only covers the stash in between.

Notelet's goal fits in one sentence: **opens without waiting, closes without regret, and stays out of the way when left open.**

- **Type the moment it opens**: no project picker, no file name prompt, no splash screen.
- **Nearly free to keep around**: idle CPU ≈ 0, small enough to leave open all day.
- **Drafts saved automatically**: tabs, content, caret and scroll positions survive a restart.

## Core capabilities

| Capability | Description |
| --- | --- |
| Multi-tab drafts | A tab is a draft, not a file; fully restored after restart |
| Text toolbox | JSON formatting, JSON / YAML / TOML / CSV conversion, JWT decoding, text diff, URL / Base64, time and timestamps, MD5 / SHA hashes, dedupe and sort... The selection is kept after each step so operations can be chained; read-only results (timestamp conversion, hashes, word count) appear in a floating panel you can select and copy from |
| Editing core | Highlighting prioritizes config files (JSON, YAML, TOML, INI / conf, etc.), scripting languages (Python, Shell, JavaScript, etc.), SQL and Markdown; multi-cursor, column selection; find and replace with extended escapes (`\n`, `\t`, `\xHH`...) and regex, all matches highlighted, replace-all is one undo step, `Ctrl+Shift+F` searches every open tab; comment, move / copy / delete line and bracket matching with VS Code key bindings, all shortcuts customizable in Settings |
| Markdown preview | Split or toggle preview, rendered natively, no WebView; follows the editor zoom; from v0.4 also local images (relative paths resolve against the file's folder) and network images (off by default, cache cleans itself up), `$…$` math and Mermaid flowcharts / sequence diagrams |
| Files | Detects UTF-8, UTF-16 and GBK automatically; switch the encoding or reopen with another one from the status bar; files are saved back in their original encoding; files changed by another program are reloaded or you are asked, with no timers or file watchers |
| History and favorites | Opened files and closed drafts on one page, with favorites for the files you reuse; filter, search, multi-select to open or delete in bulk |
| Appearance | Four color themes (each with light and dark), eight preset accent colors, window materials (Mica on Windows 11, frosted glass on macOS and Windows) |
| Always at hand | Single instance: launching again brings the existing window forward; closing can hide it to the tray; a mini mode shrinks the window to a pinned sticky note |
| Lightweight | A single native program: no WebView, no bundled runtime; zero CPU when idle |

## Tech stack

- **Rust + [GPUI Kit](https://gpui-kit.com/)**: a native Rust UI framework drawn directly by the GPU, no browser engine.
- **Kernel / shell separation**: text processing, session, settings and file IO live in `notelet-core`, which depends on no UI framework and is tested in isolation; the UI layer can be replaced as a whole.
- **Platforms**: Windows is the main test platform; a macOS build is provided as well.
- **Languages**: Simplified Chinese and English UI, following the system language by default.

## Repository layout

```text
crates/
  core/      # Kernel: text operations, session model, settings, file IO, locales (no UI deps)
  shell/     # gpui-kit adapter: editor control and Markdown preview; business code reaches these two controls only through here
  app/       # Application shell: window, tab bar, menus, command palette, settings, tray, mini mode, startup
vendor/      # gpui Windows platform layer patched to stop idle wakeups
assets/      # Brand sources and exported icons
scripts/     # Validation scripts (idle wakeups, performance baseline) and the macOS bundling script
docs/        # Requirements, architecture, roadmap, i18n and platform policies (early tech selection and measurements are in archive/)
```

## Development

Requires the Rust toolchain (see `rust-toolchain.toml`).

```bash
cargo run -p notelet-app                       # run
cargo fmt                                      # format
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
scripts/bundle-macos.sh                        # macOS: build the .app and .dmg (target/bundle/)
```

Coding conventions live in [AGENTS.md](./AGENTS.md), the single source of truth for every coding tool, AI included.

## Documentation (Chinese)

- [Requirements](./docs/requirements.md)
- [Tech selection (archived)](./docs/archive/tech-selection.md)
- [Architecture](./docs/architecture.md)
- [Roadmap and validation gates](./docs/roadmap.md)
- [i18n policy](./docs/i18n.md)
- [Platform policy](./docs/platforms.md)
- [Changelog](./CHANGELOG.md)
- [Third-party notices](./THIRD-PARTY-NOTICES.md)

## License

[Apache-2.0](./LICENSE)
