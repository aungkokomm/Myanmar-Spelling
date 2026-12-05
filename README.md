# Myanmar Spelling

A small Windows desktop app for searching the Myanmar spelling book (မြန်မာစာလုံးပေါင်းသတ်ပုံကျမ်း). It also searches supplementary Burmese word lists and suggests likely spellings when there is no direct match.

<img width="334" height="371" alt="image" src="https://github.com/user-attachments/assets/066d6e5c-721f-4852-9d41-4d77a86e584c" />

## Download

Download the latest `MyanmarSpelling-1.3.1.exe` from the [`dist`](dist/) folder or from the project's GitHub Releases page. The app is built for 64-bit Windows and does not require the Visual C++ Redistributable.

## Use

- Type a Burmese spelling to find matching entries.
- Results identify whether an entry comes from the spelling book, Wiktionary, or the supplementary word list.
- When minimized it will stay in Windows tray. Press **Ctrl+Alt+M** to bring up the app. Close button close the app. 
- The shortcut is configurable only in the source code; if another application already uses it, the app reports that at startup.
- The app keeps its settings and saved words in the current user's application data directory.

## Build from source

Requirements: 64-bit Windows, the stable Rust toolchain, and the MSVC C++ build tools required by the Rust `x86_64-pc-windows-msvc` target.

```powershell
git clone <repository-url>
cd MyanmarSpelling
cargo build --release
```

The executable is created at `target/release/MyanmarSpelling.exe`. The repository includes the required word-list data under `data/`; Cargo compresses and embeds it during the build.

To publish a new release, update the version in `Cargo.toml`, build with `cargo build --release`, replace the executable in `dist/` with the versioned file (for example, `MyanmarSpelling-1.3.2.exe`), and attach that executable to the matching GitHub Release. Keep only the newest executable in `dist/`; keep older release binaries in GitHub Releases.

## Data and attribution

The bundled lists have separate source and licensing terms. See [`data/README.md`](data/README.md) and retain the license notices in `data/` when redistributing the app. The MIT license at the repository root applies to the application code; it does not replace the word-list licenses.

`wiktionary-to-fix.txt` is a maintainer review list for Wiktionary entries and is not read by the build. Review entries before merging changes into `data/wiktionary.txt`.

## License

Application code: [MIT](LICENSE). Bundled word lists: see their individual notices in [`data/`](data/).

<p align="center"><sub>MIT licensed · © 2026 Aung Ko Ko · <a href="https://aungkokomm.github.io/">more of my apps</a></sub></p>
