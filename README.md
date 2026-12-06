# Myanmar Spelling

**Myanmar Spelling** is a lightweight Windows desktop application for looking up words in the official Myanmar spelling book (မြန်မာစာလုံးပေါင်းသတ်ပုံကျမ်း).

In addition to the main spelling dictionary, it searches supplementary Burmese word lists and provides suggestions for likely spellings when an exact match cannot be found.

Designed to be simple, fast, and easy to use, the application offers a convenient offline reference for checking Myanmar spelling.

<img width="334" height="371" alt="image" src="https://github.com/user-attachments/assets/066d6e5c-721f-4852-9d41-4d77a86e584c" />

## Download

Download the latest version of **Myanmar Spelling** (`MyanmarSpelling-1.3.1.exe`) from the [GitHub Releases](../../releases) page.

### Portable & Lightweight
- **Single executable:** The entire application is distributed as one `.exe` file.
- **No installation required:** Simply download and run.
- **Dependency-free:** No additional runtimes, frameworks, or external dependencies need to be installed.

Download, launch, and start checking Myanmar spelling!

## Usage

- **Search:** Enter a Burmese word to find matching entries.
- **Search sources:** Results indicate whether an entry comes from the official spelling book, Wiktionary, or supplementary word lists.
- **System tray:** Minimizing the application sends it to the Windows system tray, allowing it to continue running in the background.
- **Global shortcut:** Press `Ctrl + Alt + M` to bring the application back to the foreground from the system tray.
- **Close behavior:** The window's Close button exits the application rather than minimizing it to the tray.
- **Shortcut configuration:** The global shortcut can currently be changed only in the source code. If the shortcut is already registered by another application, Myanmar Spelling reports the conflict at startup.
- **Application data:** Settings and saved words are stored in the current Windows user's application data directory.


## Keyboard Shortcuts

Myanmar Spelling includes convenient keyboard shortcuts to make everyday use faster and easier.

## Keyboard Shortcuts

| Shortcut | Action |
|---|---|
| `Ctrl + T` | Toggle Always on Top |
| `Ctrl + +` | Increase Text Size |
| `Ctrl + -` | Decrease Text Size |
| `Ctrl + Alt + M` | Bring Application to Foreground |
| `F1` | Open About |

**Tip:** Use the text-size shortcuts to adjust the display according to your reading preference.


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
