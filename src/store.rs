//! The user's own files: favourites, recent copies, their words and settings.
//! Plain UTF-8 text, one entry per line, so they can be read, edited and backed up by hand.

use std::io;
use std::path::PathBuf;

pub const FAVOURITES: &str = "favourites.txt";
pub const RECENT: &str = "recent.txt";
pub const MY_WORDS: &str = "my-words.txt";
pub const SETTINGS: &str = "settings.ini";

pub struct Store {
    pub dir: PathBuf,
}

impl Store {
    /// %APPDATA%\MyanmarSpelling: outside the exe's folder, so it survives replacing the exe.
    pub fn appdata() -> Store {
        let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
        Store { dir: base.join("MyanmarSpelling") }
    }

    pub fn lines(&self, name: &str) -> Vec<String> {
        let text = std::fs::read_to_string(self.dir.join(name)).unwrap_or_default();
        text.trim_start_matches('\u{FEFF}')
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect()
    }

    /// Replaces the file in one step, so a crash mid-write can't leave it half written.
    pub fn save(&self, name: &str, lines: &[String]) -> io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let tmp = self.dir.join(format!("{name}.tmp"));
        let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, self.dir.join(name))
    }
}

pub struct Settings {
    /// Restored window rectangle: left, top, right, bottom.
    pub window: Option<[i32; 4]>,
    pub on_top: bool,
    /// Text size in percent.
    pub text_size: i32,
}

pub const TEXT_SIZES: std::ops::RangeInclusive<i32> = 80..=200;

impl Settings {
    pub fn read(store: &Store) -> Settings {
        let mut s = Settings { window: None, on_top: false, text_size: 100 };
        for line in store.lines(SETTINGS) {
            let Some((name, value)) = line.split_once('=') else { continue };
            let value = value.trim();
            match name.trim() {
                "window" => {
                    let n: Vec<i32> = value.split(',').filter_map(|v| v.trim().parse().ok()).collect();
                    if let [l, t, r, b] = n[..] {
                        if r > l && b > t {
                            s.window = Some([l, t, r, b]);
                        }
                    }
                }
                "on_top" => s.on_top = value == "1",
                "text_size" => {
                    if let Ok(v) = value.parse::<i32>() {
                        s.text_size = v.clamp(*TEXT_SIZES.start(), *TEXT_SIZES.end());
                    }
                }
                _ => {}
            }
        }
        s
    }

    pub fn save(&self, store: &Store) -> io::Result<()> {
        let mut lines = Vec::new();
        if let Some([l, t, r, b]) = self.window {
            lines.push(format!("window={l},{t},{r},{b}"));
        }
        lines.push(format!("on_top={}", self.on_top as u8));
        lines.push(format!("text_size={}", self.text_size));
        store.save(SETTINGS, &lines)
    }
}

#[cfg(test)]
pub fn scratch(name: &str) -> Store {
    let dir = std::env::temp_dir().join(format!("myanmar-spelling-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    Store { dir }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_round_trip_and_leave_no_temp_file() {
        let store = scratch("lines");
        let words = vec!["ကဏန်း(သတ္တဝါ)".to_string(), "ကခုန်-".to_string()];
        store.save(FAVOURITES, &words).unwrap();
        assert_eq!(store.lines(FAVOURITES), words);
        store.save(FAVOURITES, &words[1..]).unwrap();
        assert_eq!(store.lines(FAVOURITES), words[1..]);
        assert!(!store.dir.join("favourites.txt.tmp").exists());
        assert!(store.lines(RECENT).is_empty());
    }

    #[test]
    fn reads_a_file_saved_with_a_byte_order_mark() {
        let store = scratch("bom");
        std::fs::create_dir_all(&store.dir).unwrap();
        std::fs::write(store.dir.join(MY_WORDS), "\u{FEFF}အင်တာနက်\r\n\r\nမိုဘိုင်း\r\n").unwrap();
        assert_eq!(store.lines(MY_WORDS), vec!["အင်တာနက်", "မိုဘိုင်း"]);
    }

    #[test]
    fn settings_round_trip_and_ignore_nonsense() {
        let store = scratch("settings");
        let s = Settings::read(&store);
        assert_eq!((s.window, s.on_top, s.text_size), (None, false, 100));
        Settings { window: Some([10, 20, 430, 580]), on_top: true, text_size: 130 }.save(&store).unwrap();
        let s = Settings::read(&store);
        assert_eq!((s.window, s.on_top, s.text_size), (Some([10, 20, 430, 580]), true, 130));
        store.save(SETTINGS, &["window=5,5,1,1".into(), "text_size=900".into(), "junk".into()]).unwrap();
        let s = Settings::read(&store);
        assert_eq!((s.window, s.text_size), (None, 200));
    }
}
