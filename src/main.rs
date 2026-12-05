#![windows_subsystem = "windows"]

//! Myanmar Spelling: type a word, see how the spelling book writes it.

mod store;
mod words;
mod zawgyi;

use std::cell::RefCell;
use std::collections::HashMap;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows_sys::Win32::System::Ole::CF_UNICODETEXT;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Controls::{
    DRAWITEMSTRUCT, EM_REPLACESEL, EM_SETCUEBANNER, EM_SETSEL, LIM_SMALL, LoadIconMetric, ODS_SELECTED, PFTASKDIALOGCALLBACK,
    TASKDIALOGCONFIG, TASKDIALOG_FLAGS, TDCBF_CLOSE_BUTTON, TDF_ALLOW_DIALOG_CANCELLATION, TDF_ENABLE_HYPERLINKS,
    TDF_POSITION_RELATIVE_TO_WINDOW, TDN_HYPERLINK_CLICKED, TaskDialogIndirect,
};
use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::{
    DefSubclassProc, SetWindowSubclass, ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP,
    NIM_ADD, NIM_DELETE, NIM_SETVERSION, NIN_SELECT, NOTIFYICONDATAW, NOTIFYICON_VERSION_4,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use store::{Settings, Store, FAVOURITES, MY_WORDS, RECENT, TEXT_SIZES};
use words::{Entry, Group, Source};

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}

const WHITE: COLORREF = rgb(255, 255, 255);
const TEXT: COLORREF = rgb(31, 31, 31);
const MUTED: COLORREF = rgb(136, 135, 128);
const LINE: COLORREF = rgb(229, 229, 229);
const BOX: COLORREF = rgb(196, 196, 196);
const SEL_BG: COLORREF = rgb(230, 241, 251);
const SEL_TEXT: COLORREF = rgb(12, 68, 124);
const WARN_BG: COLORREF = rgb(250, 238, 218);
const WARN_TEXT: COLORREF = rgb(133, 79, 11);
const STAR: COLORREF = rgb(186, 117, 23);
const WIKI_BG: COLORREF = rgb(238, 237, 254);
const WIKI_TEXT: COLORREF = rgb(60, 52, 137);
const MINE_BG: COLORREF = rgb(225, 245, 238);
const MINE_TEXT: COLORREF = rgb(8, 80, 65);
const LIST_BG: COLORREF = rgb(250, 236, 231);
const LIST_TEXT: COLORREF = rgb(113, 43, 19);

const ICON_SEARCH: &str = "\u{E721}";
const ICON_COPY: &str = "\u{E8C8}";
const ICON_STAR: &str = "\u{E734}";
const ICON_STARRED: &str = "\u{E735}";
const ICON_ADD: &str = "\u{E710}";
const ICON_PIN: &str = "\u{E718}";
const ICON_INFO: &str = "\u{E946}";

const CLASS: &str = "MyanmarSpelling";
const WM_APP_FOCUS: u32 = WM_APP + 1;
/// Sent by a second copy of the app: show yourself instead.
const WM_APP_SHOW: u32 = WM_APP + 2;
const HOTKEY: i32 = 1;
const HOTKEY_NAME: &str = "Ctrl+Alt+M";
const IDM_ON_TOP: usize = 0x10;
const IDM_LARGER: usize = 0x20;
const IDM_SMALLER: usize = 0x30;
const IDM_DATA: usize = 0x40;
const IDM_ABOUT: usize = 0x50;
const MK_CONTROL_KEY: usize = 0x0008;
const MAX_RECENT: usize = 20;
/// The tray icon's messages.
const WM_APP_TRAY: u32 = WM_APP + 3;
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;
const TRAY_SHOW: i32 = 1;
const TRAY_EXIT: i32 = 2;

/// Whether the tray icon is up; without it, minimizing goes to the taskbar.
static TRAY: AtomicBool = AtomicBool::new(false);
/// Explorer sends this after it restarts, when tray icons must be added again.
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

const HINT_SEARCH: &str = "Ctrl+D star  \u{00B7}  Enter copies";
const HINT_ADD: &str = "Ctrl+N adds  \u{00B7}  Esc clears";

enum Row {
    Header(&'static str),
    Banner(&'static str),
    /// A note on what was typed: a rule of the book it breaks, or that it was
    /// pasted in Zawgyi and converted.
    Note(String),
    Hint(&'static str),
    /// Offer to add what was typed to the user's words.
    Add(String),
    Word { entry: usize, marks: Vec<(usize, usize)> },
}

/// The status bar's left side: a label, then a word in the Myanmar font.
struct Status {
    text: String,
    word: Option<String>,
}

fn say(text: impl Into<String>) -> Status {
    Status { text: text.into(), word: None }
}

fn say_word(text: &str, word: &str) -> Status {
    Status { text: text.into(), word: Some(word.into()) }
}

struct Fonts {
    edit: HFONT,
    word: HFONT,
    note: HFONT,
    label: HFONT,
    ui: HFONT,
    small: HFONT,
    tag: HFONT,
    icon: HFONT,
    icon_small: HFONT,
    status: HFONT,
}

impl Drop for Fonts {
    fn drop(&mut self) {
        for f in [
            self.edit, self.word, self.note, self.label, self.ui, self.small, self.tag, self.icon, self.icon_small,
            self.status,
        ] {
            unsafe { DeleteObject(f) };
        }
    }
}

/// Font heights the layout depends on, in pixels.
struct Metrics {
    edit_h: i32,
    word_h: i32,
    word_ascent: i32,
    word_descent: i32,
    status_h: i32,
    status_ascent: i32,
}

struct App {
    main: HWND,
    edit: HWND,
    list: HWND,
    dpi: u32,
    /// In percent; the Myanmar text and the row icons follow it.
    text_size: i32,
    on_top: bool,
    myanmar_face: &'static str,
    icon_face: &'static str,
    fonts: Fonts,
    m: Metrics,
    store: Store,
    entries: Vec<Entry>,
    /// Entry index by `Entry::line`, the form the saved lists use.
    by_line: HashMap<String, usize>,
    /// Lines, newest first.
    favourites: Vec<String>,
    /// Lines, newest first.
    recent: Vec<String>,
    /// Lines, oldest first.
    mine: Vec<String>,
    query: String,
    /// Set while a paste converted from Zawgyi goes into the search box.
    zawgyi_paste: bool,
    /// The search text that paste made: the note shows while the text is still that.
    from_zawgyi: Option<String>,
    rows: Vec<Row>,
    status: Status,
    hint: &'static str,
}

struct Layout {
    search: RECT,
    edit: RECT,
    list: RECT,
    status: RECT,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Runs `f` on the app state. Never send messages to our own windows inside `f`:
/// they come straight back into the window procedures.
fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.borrow_mut().as_mut().map(f))
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn scale(v: i32, dpi: u32) -> i32 {
    v * dpi as i32 / 96
}

fn loword(v: usize) -> usize {
    v & 0xFFFF
}

fn hiword(v: usize) -> usize {
    (v >> 16) & 0xFFFF
}

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT { left, top, right, bottom }
}

fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{} {}", thousands(n), if n == 1 { one } else { many })
}

unsafe fn font_installed(face: &str) -> bool {
    unsafe extern "system" fn found(_: *const LOGFONTW, _: *const TEXTMETRICW, _: u32, flag: LPARAM) -> i32 {
        unsafe { *(flag as *mut bool) = true };
        0
    }
    let mut lf: LOGFONTW = zeroed();
    lf.lfCharSet = DEFAULT_CHARSET;
    for (d, s) in lf.lfFaceName.iter_mut().zip(face.encode_utf16()) {
        *d = s;
    }
    let mut ok = false;
    let hdc = GetDC(null_mut());
    EnumFontFamiliesExW(hdc, &lf, Some(found), &mut ok as *mut bool as LPARAM, 0);
    ReleaseDC(null_mut(), hdc);
    ok
}

unsafe fn font(face: &str, px: i32) -> HFONT {
    let mut lf: LOGFONTW = zeroed();
    lf.lfHeight = -px;
    lf.lfWeight = 400;
    lf.lfCharSet = DEFAULT_CHARSET;
    lf.lfQuality = CLEARTYPE_QUALITY;
    for (d, s) in lf.lfFaceName.iter_mut().take(31).zip(face.encode_utf16()) {
        *d = s;
    }
    CreateFontIndirectW(&lf)
}

unsafe fn metrics_of(hdc: HDC, f: HFONT) -> TEXTMETRICW {
    let old = SelectObject(hdc, f);
    let mut tm: TEXTMETRICW = zeroed();
    GetTextMetricsW(hdc, &mut tm);
    SelectObject(hdc, old);
    tm
}

unsafe fn extent(hdc: HDC, s: &[u16]) -> i32 {
    let mut size: SIZE = zeroed();
    GetTextExtentPoint32W(hdc, s.as_ptr(), s.len() as i32, &mut size);
    size.cx
}

unsafe fn fill(hdc: HDC, r: &RECT, color: COLORREF) {
    let b = CreateSolidBrush(color);
    FillRect(hdc, r, b);
    DeleteObject(b);
}

unsafe fn round_rect(hdc: HDC, r: &RECT, radius: i32, border: COLORREF, inside: COLORREF) {
    let pen = CreatePen(PS_SOLID, 1, border);
    let brush = CreateSolidBrush(inside);
    let old_pen = SelectObject(hdc, pen);
    let old_brush = SelectObject(hdc, brush);
    RoundRect(hdc, r.left, r.top, r.right, r.bottom, radius, radius);
    SelectObject(hdc, old_pen);
    SelectObject(hdc, old_brush);
    DeleteObject(pen);
    DeleteObject(brush);
}

unsafe fn draw_text(hdc: HDC, s: &str, mut r: RECT, format: u32) {
    let s = utf16(s);
    DrawTextW(hdc, s.as_ptr(), s.len() as i32, &mut r, format | DT_SINGLELINE | DT_NOPREFIX);
}

/// Shaped text on a baseline, clipped to `clip`.
unsafe fn text_at(hdc: HDC, x: i32, baseline: i32, s: &[u16], clip: &RECT) {
    SetTextAlign(hdc, TA_BASELINE | TA_LEFT);
    ExtTextOutW(hdc, x, baseline, ETO_CLIPPED, clip, s.as_ptr(), s.len() as u32, null());
    SetTextAlign(hdc, TA_TOP | TA_LEFT);
}

impl App {
    fn s(&self, v: i32) -> i32 {
        scale(v, self.dpi)
    }

    /// Scaled for the screen and the chosen text size.
    fn z(&self, v: i32) -> i32 {
        self.s(v) * self.text_size / 100
    }

    unsafe fn make_fonts(dpi: u32, text_size: i32, myanmar: &str, icons: &str) -> (Fonts, Metrics) {
        let s = |v| scale(v, dpi);
        let z = |v| scale(v, dpi) * text_size / 100;
        let fonts = Fonts {
            edit: font(myanmar, z(20)),
            word: font(myanmar, z(19)),
            note: font(myanmar, z(15)),
            label: font("Segoe UI", z(14)),
            ui: font("Segoe UI", s(13)),
            small: font("Segoe UI", s(12)),
            tag: font("Segoe UI", z(11)),
            icon: font(icons, z(15)),
            icon_small: font(icons, s(12)),
            status: font(myanmar, s(13)),
        };
        let hdc = GetDC(null_mut());
        let edit = metrics_of(hdc, fonts.edit);
        let word = metrics_of(hdc, fonts.word);
        let status = metrics_of(hdc, fonts.status);
        ReleaseDC(null_mut(), hdc);
        let m = Metrics {
            edit_h: edit.tmHeight,
            word_h: word.tmHeight,
            word_ascent: word.tmAscent,
            word_descent: word.tmDescent,
            status_h: status.tmHeight,
            status_ascent: status.tmAscent,
        };
        (fonts, m)
    }

    unsafe fn refont(&mut self) {
        let (fonts, m) = App::make_fonts(self.dpi, self.text_size, self.myanmar_face, self.icon_face);
        self.fonts = fonts;
        self.m = m;
    }

    fn row_height(&self) -> i32 {
        self.m.word_h + self.s(2)
    }

    unsafe fn layout(&self) -> Layout {
        let mut c: RECT = zeroed();
        GetClientRect(self.main, &mut c);
        let pad = self.s(12);
        let box_h = self.m.edit_h + self.s(12);
        let search = rect(pad, pad, c.right - pad, pad + box_h);
        let edit_top = search.top + (box_h - self.m.edit_h) / 2;
        let edit = rect(search.left + self.z(38), edit_top, search.right - self.s(10), edit_top + self.m.edit_h);
        let status_h = self.s(30).max(self.m.status_h + self.s(4));
        let status = rect(0, c.bottom - status_h, c.right, c.bottom);
        let list = rect(0, search.bottom + self.s(8), c.right, status.top);
        Layout { search, edit, list, status }
    }

    fn index_lines(&mut self) {
        self.by_line.clear();
        for (i, e) in self.entries.iter().enumerate() {
            self.by_line.entry(e.line()).or_insert(i);
        }
    }

    /// Saved lines as `Entry::line` writes them, so a plain word typed into a file
    /// by hand finds its entry (ယုံကြည် is the book's verb ယုံကြည်-).
    fn canonical(&self, lines: Vec<String>) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for l in lines {
            let line = if self.by_line.contains_key(&l) {
                l
            } else {
                words::find(&self.entries, &l).map_or(l, |i| self.entries[i].line())
            };
            if !out.contains(&line) {
                out.push(line);
            }
        }
        out
    }

    fn is_favourite(&self, entry: usize) -> bool {
        let line = self.entries[entry].line();
        self.favourites.contains(&line)
    }

    /// Entries for saved lines, skipping lines in `skip` and lines no list has any more.
    fn resolve(&self, lines: &[String], skip: &[String]) -> Vec<usize> {
        lines.iter().filter(|l| !skip.contains(l)).filter_map(|l| self.by_line.get(l).copied()).collect()
    }

    fn update(&mut self, query: &str) {
        self.query = query.to_string();
        self.rows.clear();
        self.hint = HINT_SEARCH;
        if std::mem::take(&mut self.zawgyi_paste) {
            self.from_zawgyi = Some(query.to_string());
        }
        if query.trim().is_empty() {
            self.home();
            return;
        }
        let hits = words::search(&self.entries, query);
        let addable = words::find(&self.entries, query).is_none() && words::is_myanmar(query);
        let suggesting = hits.first().is_some_and(|h| h.group == Group::Suggest);
        if self.from_zawgyi.as_deref() == Some(query) {
            self.rows.push(Row::Note("Pasted in Zawgyi, the old encoding: changed to Unicode".to_string()));
        }
        self.rows.extend(words::reasons(query).into_iter().map(Row::Note));
        if hits.is_empty() {
            self.rows.push(Row::Banner("Not in the book or the other lists"));
            self.status = say("No match");
            if addable {
                self.hint = HINT_ADD;
            }
        } else if suggesting {
            self.rows.push(Row::Banner("Not in the book or the other lists. Did you mean"));
            self.status = say(plural(hits.len(), "suggestion", "suggestions"));
        } else {
            self.status = say(plural(hits.len(), "match", "matches"));
        }
        let offer = addable && (hits.is_empty() || suggesting);
        let mut group = None;
        for hit in hits {
            if group != Some(hit.group) {
                group = Some(hit.group);
                match hit.group {
                    Group::Close => self.rows.push(Row::Header("Close spellings in the book")),
                    Group::Starts => self.rows.push(Row::Header("Starts with")),
                    Group::Contains => self.rows.push(Row::Header("Contains")),
                    Group::Suggest => {}
                }
            }
            self.rows.push(Row::Word { entry: hit.entry, marks: hit.marks });
        }
        if offer {
            self.rows.push(Row::Add(words::clean(query)));
        }
    }

    /// What an empty search box shows: favourites, then recent copies.
    fn home(&mut self) {
        let favourites = self.resolve(&self.favourites, &[]);
        let recent = self.resolve(&self.recent, &self.favourites);
        if !favourites.is_empty() {
            self.rows.push(Row::Header("Favourites"));
            self.rows.extend(favourites.iter().map(|&entry| Row::Word { entry, marks: Vec::new() }));
        }
        if !recent.is_empty() {
            self.rows.push(Row::Header("Recent"));
            self.rows.extend(recent.iter().map(|&entry| Row::Word { entry, marks: Vec::new() }));
        }
        if favourites.is_empty() && recent.is_empty() {
            self.rows.push(Row::Hint("Star words with Ctrl+D to keep them here."));
            self.rows.push(Row::Hint("Ctrl+Alt+M brings this window up from any app."));
        }
        let mut text = plural(self.entries.len(), "word", "words");
        if !favourites.is_empty() {
            text += &format!("  \u{00B7}  {}", plural(favourites.len(), "favourite", "favourites"));
        }
        self.status = say(text);
    }

    fn selectable(&self, i: i32) -> bool {
        i >= 0 && matches!(self.rows.get(i as usize), Some(Row::Word { .. } | Row::Add(_)))
    }

    fn first_selectable(&self) -> Option<i32> {
        (0..self.rows.len() as i32).find(|&i| self.selectable(i))
    }

    /// The row spelled exactly as typed, else the first one that can be picked.
    fn preferred(&self) -> Option<i32> {
        let exact = words::find(&self.entries, &self.query);
        let at = self.rows.iter().position(|r| matches!(r, Row::Word { entry, .. } if Some(*entry) == exact));
        at.map(|i| i as i32).or_else(|| self.first_selectable())
    }

    fn nearest_selectable(&self, i: i32) -> Option<i32> {
        let n = self.rows.len() as i32;
        let i = i.clamp(0, (n - 1).max(0));
        (i..n).find(|&p| self.selectable(p)).or_else(|| (0..i).rev().find(|&p| self.selectable(p)))
    }

    /// Where the selection lands after moving `delta` rows, skipping headers.
    fn target(&self, current: i32, delta: i32) -> Option<i32> {
        let n = self.rows.len() as i32;
        if n == 0 {
            return None;
        }
        if current < 0 {
            return self.first_selectable();
        }
        let from = (current + delta).clamp(0, n - 1);
        let dir = delta.signum();
        let mut found = None;
        for d in [dir, -dir] {
            let mut p = from;
            while (0..n).contains(&p) && !self.selectable(p) {
                p += d;
            }
            if self.selectable(p) {
                found = Some(p);
                break;
            }
        }
        found.filter(|&p| p != current)
    }

    fn entry_at(&self, row: i32) -> Option<usize> {
        match self.rows.get(usize::try_from(row).ok()?) {
            Some(Row::Word { entry, .. }) => Some(*entry),
            _ => None,
        }
    }

    fn star_visible(&self, row: i32, selected: i32) -> bool {
        self.entry_at(row).is_some_and(|e| row == selected || self.is_favourite(e))
    }

    fn star_slot(&self, rc: &RECT) -> RECT {
        let right = rc.right - self.s(10);
        rect(right - self.z(22), rc.top, right, rc.bottom)
    }

    fn toggle_favourite(&mut self, entry: usize) -> Status {
        let line = self.entries[entry].line();
        let word = self.entries[entry].word.clone();
        let starred = match self.favourites.iter().position(|l| *l == line) {
            Some(p) => {
                self.favourites.remove(p);
                false
            }
            None => {
                self.favourites.insert(0, line);
                true
            }
        };
        match self.store.save(FAVOURITES, &self.favourites) {
            Ok(()) => say_word(if starred { "Starred " } else { "Unstarred " }, &word),
            Err(_) => say("Couldn't save your favourites"),
        }
    }

    fn record_recent(&mut self, entry: usize) -> std::io::Result<()> {
        let line = self.entries[entry].line();
        self.recent.retain(|l| *l != line);
        self.recent.insert(0, line);
        self.recent.truncate(MAX_RECENT);
        self.store.save(RECENT, &self.recent)
    }

    fn add_word(&mut self, text: &str) -> Status {
        let word = words::clean(text);
        if !words::is_myanmar(&word) {
            return say("Type a Myanmar word to add it");
        }
        if let Some(i) = words::find(&self.entries, &word) {
            let e = &self.entries[i];
            let place = match e.source {
                Source::Book => "Already in the book: ",
                Source::Mine => "Already in your words: ",
                Source::Wiktionary => "Already in Wiktionary: ",
                Source::WordList => "Already in the word list: ",
            };
            return say_word(place, &e.word);
        }
        let entry = words::parse(&word, Source::Mine);
        let line = entry.line();
        self.mine.push(line.clone());
        if self.store.save(MY_WORDS, &self.mine).is_err() {
            self.mine.pop();
            return say("Couldn't save your words");
        }
        self.by_line.entry(line).or_insert(self.entries.len());
        self.entries.push(entry);
        say_word("Added to your words: ", &word)
    }

    /// Removes one of the user's own words; `None` if the entry isn't one.
    fn remove_mine(&mut self, entry: usize) -> Option<Status> {
        let e = self.entries.get(entry).filter(|e| e.source == Source::Mine)?;
        let (line, word) = (e.line(), e.word.clone());
        self.mine.retain(|l| *l != line);
        if self.store.save(MY_WORDS, &self.mine).is_err() {
            self.mine.push(line);
            return Some(say("Couldn't save your words"));
        }
        self.entries.remove(entry);
        self.index_lines();
        Some(say_word("Removed from your words: ", &word))
    }

    unsafe fn settings(&self) -> Settings {
        let mut wp: WINDOWPLACEMENT = zeroed();
        wp.length = size_of::<WINDOWPLACEMENT>() as u32;
        GetWindowPlacement(self.main, &mut wp);
        let r = wp.rcNormalPosition;
        Settings { window: Some([r.left, r.top, r.right, r.bottom]), on_top: self.on_top, text_size: self.text_size }
    }

    unsafe fn paint(&self, hdc: HDC) {
        let mut c: RECT = zeroed();
        GetClientRect(self.main, &mut c);
        let l = self.layout();
        fill(hdc, &rect(0, 0, c.right, l.list.top), WHITE);
        fill(hdc, &l.status, WHITE);
        SetBkMode(hdc, TRANSPARENT as _);

        round_rect(hdc, &l.search, self.s(10), BOX, WHITE);
        SelectObject(hdc, self.fonts.icon);
        SetTextColor(hdc, MUTED);
        let icon_left = l.search.left + self.s(13);
        draw_text(hdc, ICON_SEARCH, rect(icon_left, l.search.top, icon_left + self.z(24), l.search.bottom), DT_LEFT | DT_VCENTER);

        fill(hdc, &rect(0, l.status.top, c.right, l.status.top + 1), LINE);
        let inner = rect(self.s(12), l.status.top, c.right - self.s(12), l.status.bottom);
        SelectObject(hdc, self.fonts.small);
        SetTextColor(hdc, MUTED);
        let hint_w = extent(hdc, &utf16(self.hint));
        draw_text(hdc, self.hint, inner, DT_RIGHT | DT_VCENTER);
        let mut right = inner.right - hint_w - self.s(10);
        if self.on_top {
            SelectObject(hdc, self.fonts.icon_small);
            draw_text(hdc, ICON_PIN, rect(right - self.s(16), inner.top, right, inner.bottom), DT_RIGHT | DT_VCENTER);
            right -= self.s(24);
        }

        let clip = rect(inner.left, inner.top, right, inner.bottom);
        let baseline = l.status.top + (l.status.bottom - l.status.top - self.m.status_h) / 2 + self.m.status_ascent;
        SelectObject(hdc, self.fonts.small);
        let label = utf16(&self.status.text);
        text_at(hdc, inner.left, baseline, &label, &clip);
        if let Some(word) = &self.status.word {
            let x = inner.left + extent(hdc, &label);
            SelectObject(hdc, self.fonts.status);
            SetTextColor(hdc, TEXT);
            text_at(hdc, x, baseline, &utf16(word), &clip);
        }
    }

    unsafe fn draw_item(&self, d: &DRAWITEMSTRUCT) {
        let hdc = d.hDC;
        let rc = d.rcItem;
        let row = self.rows.get(d.itemID as usize);
        let pickable = matches!(row, Some(Row::Word { .. } | Row::Add(_)));
        let selected = d.itemState & ODS_SELECTED != 0 && pickable;
        fill(hdc, &rc, if selected { SEL_BG } else { WHITE });
        SetBkMode(hdc, TRANSPARENT as _);
        match row {
            None => {}
            Some(Row::Header(t)) => {
                SelectObject(hdc, self.fonts.small);
                SetTextColor(hdc, MUTED);
                draw_text(hdc, t, rect(rc.left + self.s(14), rc.top, rc.right, rc.bottom - self.s(5)), DT_LEFT | DT_BOTTOM);
            }
            Some(Row::Banner(t)) => {
                let band = rect(rc.left + self.s(12), rc.top + self.s(5), rc.right - self.s(12), rc.bottom - self.s(5));
                round_rect(hdc, &band, self.s(8), WARN_BG, WARN_BG);
                SelectObject(hdc, self.fonts.ui);
                SetTextColor(hdc, WARN_TEXT);
                draw_text(hdc, t, rect(band.left + self.s(10), band.top, band.right, band.bottom), DT_LEFT | DT_VCENTER);
            }
            Some(Row::Hint(t)) => {
                SelectObject(hdc, self.fonts.small);
                SetTextColor(hdc, MUTED);
                let r = rect(rc.left + self.s(14), rc.top, rc.right - self.s(14), rc.bottom);
                draw_text(hdc, t, r, DT_LEFT | DT_VCENTER | DT_END_ELLIPSIS);
            }
            Some(Row::Note(t)) => {
                SelectObject(hdc, self.fonts.icon_small);
                SetTextColor(hdc, SEL_TEXT);
                let icon = rect(rc.left + self.s(14), rc.top, rc.left + self.s(34), rc.bottom);
                draw_text(hdc, ICON_INFO, icon, DT_LEFT | DT_VCENTER);
                // The note font: the rule names Myanmar letters.
                SelectObject(hdc, self.fonts.note);
                SetTextColor(hdc, TEXT);
                draw_text(hdc, t, rect(icon.right, rc.top, rc.right - self.s(14), rc.bottom), DT_LEFT | DT_VCENTER | DT_END_ELLIPSIS);
            }
            Some(Row::Add(word)) => self.draw_add(hdc, rc, word, selected),
            Some(Row::Word { entry, marks }) => self.draw_word(hdc, rc, *entry, marks, selected),
        }
    }

    /// A small rounded label ending at `right`; returns its left edge.
    unsafe fn tag(&self, hdc: HDC, text: &str, right: i32, mid: i32, colors: (COLORREF, COLORREF, COLORREF)) -> i32 {
        let (border, inside, fg) = colors;
        SelectObject(hdc, self.fonts.tag);
        let w = extent(hdc, &utf16(text));
        let r = rect(right - w - self.z(12), mid - self.z(9), right, mid + self.z(9));
        round_rect(hdc, &r, self.s(6), border, inside);
        SetTextColor(hdc, fg);
        draw_text(hdc, text, r, DT_CENTER | DT_VCENTER);
        r.left
    }

    fn baseline(&self, rc: &RECT) -> i32 {
        rc.top + (rc.bottom - rc.top - self.m.word_h) / 2 + self.m.word_ascent
    }

    unsafe fn draw_word(&self, hdc: HDC, rc: RECT, entry: usize, marks: &[(usize, usize)], selected: bool) {
        let e = &self.entries[entry];
        let fg = if selected { SEL_TEXT } else { TEXT };
        let bg = if selected { SEL_BG } else { WHITE };
        let mid = (rc.top + rc.bottom) / 2;

        let star = self.star_slot(&rc);
        SelectObject(hdc, self.fonts.icon);
        if self.is_favourite(entry) {
            SetTextColor(hdc, STAR);
            draw_text(hdc, ICON_STARRED, star, DT_CENTER | DT_VCENTER);
        } else if selected {
            SetTextColor(hdc, SEL_TEXT);
            draw_text(hdc, ICON_STAR, star, DT_CENTER | DT_VCENTER);
        }
        let mut right = star.left - self.s(6);
        if selected {
            SetTextColor(hdc, SEL_TEXT);
            draw_text(hdc, ICON_COPY, rect(right - self.z(20), rc.top, right, rc.bottom), DT_CENTER | DT_VCENTER);
            right -= self.z(20) + self.s(8);
        }
        match e.source {
            Source::Book => {}
            Source::Mine => right = self.tag(hdc, "mine", right, mid, (MINE_BG, MINE_BG, MINE_TEXT)) - self.s(6),
            Source::Wiktionary => {
                right = self.tag(hdc, "Wiktionary", right, mid, (WIKI_BG, WIKI_BG, WIKI_TEXT)) - self.s(6)
            }
            Source::WordList => right = self.tag(hdc, "word list", right, mid, (LIST_BG, LIST_BG, LIST_TEXT)) - self.s(6),
        }
        if e.verb {
            right = self.tag(hdc, "verb", right, mid, (BOX, bg, MUTED)) - self.s(6);
        }

        let clip = rect(rc.left, rc.top, right, rc.bottom);
        let x = rc.left + self.s(14);
        let baseline = self.baseline(&rc);
        let word = utf16(&e.word);
        SelectObject(hdc, self.fonts.word);
        SetTextColor(hdc, fg);
        text_at(hdc, x, baseline, &word, &clip);
        for &(start, end) in marks {
            let x1 = x + extent(hdc, &word[..start]);
            let x2 = x + extent(hdc, &word[..end]);
            let y = baseline + self.m.word_descent / 2;
            fill(hdc, &rect(x1, y, x2.min(right), y + self.s(1).max(1)), fg);
        }
        if let Some(note) = &e.note {
            let nx = x + extent(hdc, &word) + self.s(8);
            SelectObject(hdc, self.fonts.note);
            SetTextColor(hdc, MUTED);
            text_at(hdc, nx, baseline, &utf16(note), &clip);
        }
    }

    unsafe fn draw_add(&self, hdc: HDC, rc: RECT, word: &str, selected: bool) {
        let fg = if selected { SEL_TEXT } else { TEXT };
        let left = rc.left + self.s(14);
        SelectObject(hdc, self.fonts.icon);
        SetTextColor(hdc, fg);
        draw_text(hdc, ICON_ADD, rect(left, rc.top, left + self.z(20), rc.bottom), DT_LEFT | DT_VCENTER);

        let right = rc.right - self.s(14);
        SelectObject(hdc, self.fonts.small);
        SetTextColor(hdc, if selected { SEL_TEXT } else { MUTED });
        let shortcut_w = extent(hdc, &utf16("Ctrl+N"));
        draw_text(hdc, "Ctrl+N", rect(right - shortcut_w, rc.top, right, rc.bottom), DT_RIGHT | DT_VCENTER);

        let clip = rect(rc.left, rc.top, right - shortcut_w - self.s(10), rc.bottom);
        let baseline = self.baseline(&rc);
        let mut x = left + self.z(28);
        for (f, text) in [(self.fonts.label, "Add "), (self.fonts.word, word), (self.fonts.label, " to my words")] {
            SelectObject(hdc, f);
            SetTextColor(hdc, fg);
            let t = utf16(text);
            text_at(hdc, x, baseline, &t, &clip);
            x += extent(hdc, &t);
        }
    }
}

unsafe fn app_hwnds() -> Option<(HWND, HWND, HWND)> {
    with(|a| (a.main, a.edit, a.list))
}

unsafe fn apply_fonts() {
    let Some((edit, list, edit_font, row_h)) = with(|a| (a.edit, a.list, a.fonts.edit, a.row_height())) else {
        return;
    };
    SendMessageW(edit, WM_SETFONT, edit_font as WPARAM, 1);
    SendMessageW(list, LB_SETITEMHEIGHT, 0, row_h as LPARAM);
}

unsafe fn relayout() {
    let Some((l, main, edit, list)) = with(|a| (a.layout(), a.main, a.edit, a.list)) else {
        return;
    };
    let place = |h: HWND, r: RECT| MoveWindow(h, r.left, r.top, r.right - r.left, r.bottom - r.top, 1);
    place(edit, l.edit);
    place(list, l.list);
    InvalidateRect(main, null(), 0);
}

unsafe fn invalidate_status() {
    if let Some((main, status)) = with(|a| (a.main, a.layout().status)) {
        InvalidateRect(main, &status, 0);
    }
}

unsafe fn tell(status: Status) {
    with(|a| a.status = status);
    invalidate_status();
}

unsafe fn text_of(h: HWND) -> String {
    let len = GetWindowTextLengthW(h);
    let mut buf = vec![0u16; len as usize + 1];
    let n = GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32);
    String::from_utf16_lossy(&buf[..n as usize])
}

unsafe fn selection() -> i32 {
    match app_hwnds() {
        Some((_, _, list)) => SendMessageW(list, LB_GETCURSEL, 0, 0) as i32,
        None => -1,
    }
}

/// Rebuilds the rows for what's typed. `keep` holds the selection and scroll
/// position, for changes made from the list itself.
unsafe fn refresh(keep: bool) {
    let Some((_, edit, list)) = app_hwnds() else { return };
    let query = text_of(edit);
    let previous = SendMessageW(list, LB_GETCURSEL, 0, 0) as i32;
    let top = SendMessageW(list, LB_GETTOPINDEX, 0, 0) as usize;
    let Some((count, sel)) = with(|a| {
        a.update(&query);
        let sel = if keep { a.nearest_selectable(previous) } else { a.preferred() };
        (a.rows.len(), sel)
    }) else {
        return;
    };
    SendMessageW(list, LB_SETCOUNT, count, 0);
    SendMessageW(list, LB_SETTOPINDEX, if keep { top } else { 0 }, 0);
    SendMessageW(list, LB_SETCURSEL, sel.map_or(usize::MAX, |i| i as usize), 0);
    InvalidateRect(list, null(), 1);
    invalidate_status();
}

unsafe fn select(index: i32) {
    let Some((_, _, list)) = app_hwnds() else { return };
    SendMessageW(list, LB_SETCURSEL, index as usize, 0);
    // Keep the group heading in view when landing on the first word.
    if with(|a| a.first_selectable() == Some(index)) == Some(true) {
        SendMessageW(list, LB_SETTOPINDEX, 0, 0);
    }
}

unsafe fn step(delta: i32) {
    let current = selection();
    if let Some(Some(t)) = with(|a| a.target(current, delta)) {
        select(t);
    }
}

unsafe fn page_rows() -> i32 {
    with(|a| {
        let l = a.layout();
        ((l.list.bottom - l.list.top) / a.row_height().max(1) - 1).max(1)
    })
    .unwrap_or(1)
}

unsafe fn set_clipboard(owner: HWND, text: &str) -> bool {
    let w = wide(text);
    if OpenClipboard(owner) == 0 {
        return false;
    }
    EmptyClipboard();
    let mem = GlobalAlloc(GMEM_MOVEABLE, w.len() * 2);
    let mut ok = false;
    if !mem.is_null() {
        let p = GlobalLock(mem) as *mut u16;
        if !p.is_null() {
            std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
            GlobalUnlock(mem);
            ok = !SetClipboardData(CF_UNICODETEXT as u32, mem).is_null();
        }
    }
    CloseClipboard();
    ok
}

/// The clipboard's text, if it has any.
unsafe fn clipboard_text(owner: HWND) -> Option<String> {
    if OpenClipboard(owner) == 0 {
        return None;
    }
    let mut text = None;
    let mem = GetClipboardData(CF_UNICODETEXT as u32);
    if !mem.is_null() {
        let p = GlobalLock(mem) as *const u16;
        if !p.is_null() {
            let len = (0..).take_while(|&i| *p.add(i) != 0).count();
            text = Some(String::from_utf16_lossy(std::slice::from_raw_parts(p, len)));
            GlobalUnlock(mem);
        }
    }
    CloseClipboard();
    text
}

/// Pastes `text` into the search box in Unicode when it is Zawgyi, as text copied
/// from older sites and posts often is. False for any other text, which the box
/// pastes itself.
unsafe fn paste_zawgyi(edit: HWND, text: &str) -> bool {
    // The box is one line: like its own paste, the first line only.
    let line = text.lines().next().unwrap_or("");
    if !zawgyi::looks_zawgyi(line) {
        return false;
    }
    let unicode = zawgyi::to_unicode(line);
    with(|a| a.zawgyi_paste = true);
    SendMessageW(edit, EM_REPLACESEL, 1, wide(&unicode).as_ptr() as LPARAM);
    with(|a| a.zawgyi_paste = false);
    true
}

/// Enter or a click: copy a word, or add the typed one.
unsafe fn activate_selected() {
    let Some((main, edit, _)) = app_hwnds() else { return };
    let current = selection();
    let Some(row) = with(|a| match a.rows.get(current.max(0) as usize).filter(|_| current >= 0) {
        Some(Row::Word { entry, .. }) => Some(Ok((*entry, a.entries[*entry].word.clone()))),
        Some(Row::Add(_)) => Some(Err(())),
        _ => None,
    }) else {
        return;
    };
    match row {
        Some(Ok((entry, word))) => {
            if set_clipboard(main, &word) {
                let saved = with(|a| a.record_recent(entry).is_ok()).unwrap_or(false);
                tell(if saved { say_word("Copied ", &word) } else { say("Copied, but couldn't save recent words") });
            }
        }
        Some(Err(())) => add_typed(&text_of(edit)),
        None => {}
    }
}

unsafe fn toggle_star(row: i32) {
    let Some(Some(status)) = with(|a| a.entry_at(row).map(|e| a.toggle_favourite(e))) else { return };
    let home = with(|a| a.query.trim().is_empty()).unwrap_or(false);
    if home {
        refresh(true);
    } else if let Some((_, _, list)) = app_hwnds() {
        InvalidateRect(list, null(), 0);
    }
    tell(status);
}

unsafe fn add_typed(text: &str) {
    let Some(status) = with(|a| a.add_word(text)) else { return };
    refresh(false);
    tell(status);
}

/// Ctrl+Delete on one of the user's words; false lets the search box have the key.
unsafe fn remove_selected_mine() -> bool {
    let row = selection();
    let Some(Some(status)) = with(|a| a.entry_at(row).and_then(|e| a.remove_mine(e))) else { return false };
    refresh(true);
    tell(status);
    true
}

/// `change` is +1 or -1 for a step, 0 to go back to 100%.
unsafe fn set_text_size(change: i32) {
    let Some(size) = with(|a| {
        let size = if change == 0 { 100 } else { (a.text_size + change * 10).clamp(*TEXT_SIZES.start(), *TEXT_SIZES.end()) };
        if size != a.text_size {
            a.text_size = size;
            a.refont();
        }
        size
    }) else {
        return;
    };
    apply_fonts();
    relayout();
    if let Some((_, _, list)) = app_hwnds() {
        InvalidateRect(list, null(), 1);
    }
    tell(say(format!("Text size {size}%")));
}

unsafe fn apply_on_top(main: HWND, on: bool) {
    let after = if on { HWND_TOPMOST } else { HWND_NOTOPMOST };
    SetWindowPos(main, after, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    CheckMenuItem(GetSystemMenu(main, 0), IDM_ON_TOP as u32, if on { MF_CHECKED } else { MF_UNCHECKED });
}

unsafe fn toggle_on_top() {
    let Some((main, on)) = with(|a| {
        a.on_top = !a.on_top;
        (a.main, a.on_top)
    }) else {
        return;
    };
    apply_on_top(main, on);
    tell(say(if on { "Always on top" } else { "No longer on top" }));
}

unsafe fn bring_up(main: HWND) {
    ShowWindow(main, if IsIconic(main) != 0 { SW_RESTORE } else { SW_SHOW });
    SetForegroundWindow(main);
    if let Some((_, edit, _)) = app_hwnds() {
        SetFocus(edit);
        SendMessageW(edit, EM_SETSEL, 0, -1);
    }
}

unsafe fn tray_data(main: HWND) -> NOTIFYICONDATAW {
    let mut nid: NOTIFYICONDATAW = zeroed();
    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = main;
    nid.uID = 1;
    nid
}

/// The notification-area icon: click to show the window, right-click for Show and Exit.
unsafe fn add_tray(main: HWND) {
    let mut nid = tray_data(main);
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
    nid.uCallbackMessage = WM_APP_TRAY;
    LoadIconMetric(GetModuleHandleW(null()), 1 as _, LIM_SMALL, &mut nid.hIcon);
    for (d, s) in nid.szTip.iter_mut().take(127).zip(format!("Myanmar Spelling ({HOTKEY_NAME})").encode_utf16()) {
        *d = s;
    }
    let added = Shell_NotifyIconW(NIM_ADD, &nid) != 0;
    nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;
    Shell_NotifyIconW(NIM_SETVERSION, &nid);
    DestroyIcon(nid.hIcon);
    TRAY.store(added, Relaxed);
}

unsafe fn remove_tray(main: HWND) {
    if TRAY.swap(false, Relaxed) {
        Shell_NotifyIconW(NIM_DELETE, &tray_data(main));
    }
}

/// Into the tray when its icon is up, else down to the taskbar.
unsafe fn minimize(main: HWND) {
    ShowWindow(main, if TRAY.load(Relaxed) { SW_HIDE } else { SW_MINIMIZE });
}

unsafe fn tray_menu(main: HWND, x: i32, y: i32) {
    let menu = CreatePopupMenu();
    AppendMenuW(menu, MF_STRING, TRAY_SHOW as usize, wide(&format!("Show\t{HOTKEY_NAME}")).as_ptr());
    AppendMenuW(menu, MF_STRING, TRAY_EXIT as usize, wide("Exit").as_ptr());
    SetMenuDefaultItem(menu, TRAY_SHOW as u32, 0);
    // Without this the menu stays open when clicking elsewhere.
    SetForegroundWindow(main);
    let picked = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, x, y, 0, main, null());
    DestroyMenu(menu);
    PostMessageW(main, WM_NULL, 0, 0);
    match picked {
        TRAY_SHOW => bring_up(main),
        TRAY_EXIT => {
            DestroyWindow(main);
        }
        _ => {}
    }
}

unsafe fn open_data_folder() {
    let Some(dir) = with(|a| a.store.dir.clone()) else { return };
    let _ = std::fs::create_dir_all(&dir);
    let path = wide(&dir.to_string_lossy());
    ShellExecuteW(null_mut(), wide("open").as_ptr(), path.as_ptr(), null(), null(), SW_SHOWNORMAL);
}

/// What the app does and where its words come from, with links.
const ABOUT: &str = "Type a Myanmar word to see how the spelling book writes it. Words the book doesn't have come from two more lists, tagged with their names.\n\n\
The book: မြန်မာစာလုံးပေါင်း သတ်ပုံကျမ်း, as a word list from the <a href=\"https://github.com/kanaung/wordlists\">Kanaung wordlists</a> project (WTFPL).\n\n\
Wiktionary: the Burmese page titles of the <a href=\"https://my.wiktionary.org\">Myanmar Wiktionary</a> (dump of 2015-09-01) from Kanaung wordlists, with corrections by Aung Ko Ko. <a href=\"https://creativecommons.org/licenses/by-sa/3.0/\">CC BY-SA 3.0</a>.\n\n\
Word list: the Burmese list from Myanmar Karen Word Lists by LeRoy Benjamin Sharon (<a href=\"https://github.com/dangerchitthu/myanmar-karen-word-lists\">copy on GitHub</a>). BSD licence, below.\n\n\
Text pasted in Zawgyi, the old encoding, is changed to Unicode with the rules of <a href=\"https://github.com/Rabbit-Converter/Rabbit\">Rabbit</a> (WTFPL).";

/// The word list's BSD licence asks for its notice in every copy of the program.
/// Its file wraps lines at 80 columns; the dialog joins the wrapped ones, which
/// run past 60, and keeps the short "Copyright" and "All rights reserved" lines.
fn word_list_licence() -> String {
    let text = include_str!("../data/LICENSE-burmese-word-list.txt").replace("\r\n", "\n");
    let notice = &text[text.find("Copyright (c)").unwrap_or(0)..];
    let paragraph = |p: &str| {
        let mut out = String::new();
        for line in p.lines().map(str::trim).filter(|l| !l.is_empty()) {
            out.push_str(line);
            out.push(if line.len() >= 60 { ' ' } else { '\n' });
        }
        out.trim_end().to_string()
    };
    notice.split("\n\n").map(paragraph).collect::<Vec<_>>().join("\n\n")
}

unsafe fn show_about(owner: HWND) {
    about(owner, Some(open_link), 0);
}

/// The About as a task dialog: `callback` gets its notifications, `flags` add to its own.
unsafe fn about(owner: HWND, callback: PFTASKDIALOGCALLBACK, flags: TASKDIALOG_FLAGS) -> windows_sys::core::HRESULT {
    let title = wide("About Myanmar Spelling");
    let heading = wide(&format!("Myanmar Spelling {}", env!("CARGO_PKG_VERSION")));
    let content = wide(ABOUT);
    let licence = wide(&format!("Myanmar Karen Word Lists licence\n\n{}", word_list_licence()));
    let (show, hide) = (wide("Word list licence"), wide("Hide the licence"));
    let footer = wide("Made by Aung Ko Ko. MIT licence.");
    let mut c: TASKDIALOGCONFIG = zeroed();
    c.cbSize = size_of::<TASKDIALOGCONFIG>() as u32;
    c.hwndParent = owner;
    c.dwFlags = TDF_ENABLE_HYPERLINKS | TDF_ALLOW_DIALOG_CANCELLATION | TDF_POSITION_RELATIVE_TO_WINDOW | flags;
    c.dwCommonButtons = TDCBF_CLOSE_BUTTON;
    c.pszWindowTitle = title.as_ptr();
    c.pszMainInstruction = heading.as_ptr();
    c.pszContent = content.as_ptr();
    c.pszExpandedInformation = licence.as_ptr();
    c.pszCollapsedControlText = show.as_ptr();
    c.pszExpandedControlText = hide.as_ptr();
    c.pszFooter = footer.as_ptr();
    c.pfCallback = callback;
    TaskDialogIndirect(&c, null_mut(), null_mut(), null_mut())
}

unsafe extern "system" fn open_link(_: HWND, msg: u32, _: WPARAM, link: LPARAM, _: isize) -> windows_sys::core::HRESULT {
    if msg == TDN_HYPERLINK_CLICKED as u32 {
        ShellExecuteW(null_mut(), wide("open").as_ptr(), link as *const u16, null(), null(), SW_SHOWNORMAL);
    }
    S_OK
}

unsafe extern "system" fn edit_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _: usize, _: usize) -> LRESULT {
    match msg {
        WM_KEYDOWN => {
            // AltGr is Ctrl+Alt: leave it to type characters.
            let ctrl = GetKeyState(VK_CONTROL as i32) < 0 && GetKeyState(VK_MENU as i32) >= 0;
            let handled = match (wp as u16, ctrl) {
                (VK_DOWN, _) => {
                    step(1);
                    true
                }
                (VK_UP, _) => {
                    step(-1);
                    true
                }
                (VK_NEXT, _) => {
                    step(page_rows());
                    true
                }
                (VK_PRIOR, _) => {
                    step(-page_rows());
                    true
                }
                (VK_RETURN, _) => {
                    activate_selected();
                    true
                }
                (VK_ESCAPE, _) => {
                    if GetWindowTextLengthW(h) > 0 {
                        SetWindowTextW(h, wide("").as_ptr());
                    } else if let Some((main, _, _)) = app_hwnds() {
                        // Minimize rather than close, so Ctrl+Alt+M can bring it back.
                        minimize(main);
                    }
                    true
                }
                (0x41, true) => {
                    SendMessageW(h, EM_SETSEL, 0, -1);
                    true
                }
                (0x44, true) => {
                    toggle_star(selection());
                    true
                }
                (0x4E, true) => {
                    add_typed(&text_of(h));
                    true
                }
                (0x54, true) => {
                    toggle_on_top();
                    true
                }
                (VK_OEM_PLUS | VK_ADD, true) => {
                    set_text_size(1);
                    true
                }
                (VK_OEM_MINUS | VK_SUBTRACT, true) => {
                    set_text_size(-1);
                    true
                }
                (0x30 | VK_NUMPAD0, true) => {
                    set_text_size(0);
                    true
                }
                (VK_DELETE, true) => remove_selected_mine(),
                (VK_F1, _) => {
                    if let Some((main, _, _)) = app_hwnds() {
                        show_about(main);
                    }
                    true
                }
                _ => false,
            };
            if handled { 0 } else { DefSubclassProc(h, msg, wp, lp) }
        }
        // Ctrl+V, Shift+Insert and the box's own menu all paste through here.
        WM_PASTE => {
            let text = app_hwnds().and_then(|(main, _, _)| clipboard_text(main));
            if text.is_some_and(|t| paste_zawgyi(h, &t)) { 0 } else { DefSubclassProc(h, msg, wp, lp) }
        }
        // Control characters from the shortcuts above would beep or type a box.
        WM_CHAR if matches!(wp, 0x01 | 0x04 | 0x0D | 0x0E | 0x14 | 0x1B | 0x1F | 0x7F) => 0,
        WM_MOUSEWHEEL => match app_hwnds() {
            Some((_, _, list)) => SendMessageW(list, msg, wp, lp),
            None => 0,
        },
        _ => DefSubclassProc(h, msg, wp, lp),
    }
}

unsafe extern "system" fn list_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _: usize, _: usize) -> LRESULT {
    match msg {
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let hit = SendMessageW(h, LB_ITEMFROMPOINT, 0, lp) as usize;
            let index = loword(hit) as i32;
            if hiword(hit) == 0 {
                let x = loword(lp as usize) as i16 as i32;
                let current = SendMessageW(h, LB_GETCURSEL, 0, 0) as i32;
                let mut r: RECT = zeroed();
                SendMessageW(h, LB_GETITEMRECT, index as usize, &mut r as *mut RECT as LPARAM);
                let on_star = with(|a| {
                    let star = a.star_slot(&r);
                    a.star_visible(index, current) && (star.left..star.right).contains(&x)
                }) == Some(true);
                // A double click on a star would undo its first click.
                if on_star && msg == WM_LBUTTONDOWN {
                    toggle_star(index);
                } else if !on_star && with(|a| a.selectable(index)) == Some(true) {
                    SendMessageW(h, LB_SETCURSEL, index as usize, 0);
                    activate_selected();
                }
            }
            if let Some((_, edit, _)) = app_hwnds() {
                SetFocus(edit);
            }
            0
        }
        WM_MOUSEWHEEL if loword(wp) & MK_CONTROL_KEY != 0 => {
            set_text_size((hiword(wp) as i16).signum() as i32);
            0
        }
        WM_SETFOCUS => {
            // Typing always goes to the search box.
            if let Some((main, _, _)) = app_hwnds() {
                PostMessageW(main, WM_APP_FOCUS, 0, 0);
            }
            DefSubclassProc(h, msg, wp, lp)
        }
        _ => DefSubclassProc(h, msg, wp, lp),
    }
}

unsafe extern "system" fn wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_SIZE => {
            relayout();
            0
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = zeroed();
            let hdc = BeginPaint(h, &mut ps);
            with(|a| a.paint(hdc));
            EndPaint(h, &ps);
            0
        }
        WM_PRINTCLIENT => {
            with(|a| a.paint(wp as HDC));
            0
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            SetBkColor(wp as HDC, WHITE);
            SetTextColor(wp as HDC, TEXT);
            GetStockObject(WHITE_BRUSH) as LRESULT
        }
        WM_DRAWITEM => {
            let d = &*(lp as *const DRAWITEMSTRUCT);
            with(|a| a.draw_item(d));
            1
        }
        WM_COMMAND => {
            if hiword(wp) == EN_CHANGE as usize {
                refresh(false);
            }
            0
        }
        WM_SETFOCUS | WM_APP_FOCUS => {
            if let Some((_, edit, _)) = app_hwnds() {
                SetFocus(edit);
            }
            0
        }
        WM_APP_SHOW => {
            bring_up(h);
            0
        }
        WM_HOTKEY => {
            if IsWindowVisible(h) != 0 && IsIconic(h) == 0 && GetForegroundWindow() == h {
                minimize(h);
            } else {
                bring_up(h);
            }
            0
        }
        WM_APP_TRAY => {
            // Version 4 callbacks: the event in the low word, the anchor point in wParam.
            match loword(lp as usize) as u32 {
                NIN_SELECT | NIN_KEYSELECT => bring_up(h),
                WM_CONTEXTMENU => tray_menu(h, loword(wp) as i16 as i32, hiword(wp) as i16 as i32),
                _ => {}
            }
            0
        }
        WM_SYSCOMMAND => match wp & 0xFFF0 {
            c if c == SC_MINIMIZE as usize && TRAY.load(Relaxed) => {
                minimize(h);
                0
            }
            IDM_ON_TOP => {
                toggle_on_top();
                0
            }
            IDM_LARGER => {
                set_text_size(1);
                0
            }
            IDM_SMALLER => {
                set_text_size(-1);
                0
            }
            IDM_DATA => {
                open_data_folder();
                0
            }
            IDM_ABOUT => {
                show_about(h);
                0
            }
            _ => DefWindowProcW(h, msg, wp, lp),
        },
        WM_DPICHANGED => {
            let dpi = loword(wp) as u32;
            with(|a| {
                a.dpi = dpi;
                a.refont();
            });
            apply_fonts();
            let r = &*(lp as *const RECT);
            SetWindowPos(h, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            relayout();
            0
        }
        WM_GETMINMAXINFO => {
            let dpi = GetDpiForWindow(h).max(96);
            let info = &mut *(lp as *mut MINMAXINFO);
            info.ptMinTrackSize = POINT { x: scale(320, dpi), y: scale(300, dpi) };
            0
        }
        WM_DESTROY => {
            with(|a| {
                let _ = a.settings().save(&a.store);
            });
            remove_tray(h);
            APP.with(|a| a.borrow_mut().take());
            PostQuitMessage(0);
            0
        }
        m if m != 0 && m == TASKBAR_CREATED.load(Relaxed) => {
            add_tray(h);
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

/// Creates the window, hidden, with the word lists loaded and the user's
/// favourites, recent words, own words and settings read from `store`.
unsafe fn create(entries: Vec<Entry>, store: Store) -> HWND {
    let inst = GetModuleHandleW(null());
    let class = wide(CLASS);
    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wnd_proc),
        hInstance: inst,
        hIcon: LoadIconW(inst, 1 as _),
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        lpszClassName: class.as_ptr(),
        ..zeroed()
    };
    RegisterClassExW(&wc);

    let settings = Settings::read(&store);
    // Only where a screen still is: a monitor may have been unplugged since.
    let saved = settings.window.map(|[l, t, r, b]| rect(l, t, r, b)).filter(|r| !MonitorFromRect(r, MONITOR_DEFAULTTONULL).is_null());
    let style = (WS_OVERLAPPEDWINDOW & !WS_MAXIMIZEBOX) | WS_CLIPCHILDREN;
    // Created where it was, so it starts with that screen's scaling.
    let (x, y, w, h) = match saved {
        Some(r) => (r.left, r.top, r.right - r.left, r.bottom - r.top),
        None => (CW_USEDEFAULT, CW_USEDEFAULT, CW_USEDEFAULT, CW_USEDEFAULT),
    };
    let main = CreateWindowExW(0, class.as_ptr(), wide("Myanmar Spelling").as_ptr(), style, x, y, w, h, null_mut(), null_mut(), inst, null());
    let child = |class: &str, style: u32, id: isize| {
        CreateWindowExW(0, wide(class).as_ptr(), null(), WS_CHILD | WS_VISIBLE | style, 0, 0, 0, 0, main, id as HMENU, inst, null())
    };
    let edit = child("EDIT", ES_AUTOHSCROLL as u32, 1);
    let list = child("LISTBOX", WS_VSCROLL | (LBS_OWNERDRAWFIXED | LBS_NODATA | LBS_NOINTEGRALHEIGHT) as u32, 2);
    SetWindowSubclass(edit, Some(edit_proc), 1, 0);
    SetWindowSubclass(list, Some(list_proc), 1, 0);
    SendMessageW(edit, EM_SETCUEBANNER, 1, wide("Type a Myanmar word").as_ptr() as LPARAM);

    let menu = GetSystemMenu(main, 0);
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(menu, MF_STRING, IDM_ON_TOP, wide("Always on top\tCtrl+T").as_ptr());
    AppendMenuW(menu, MF_STRING, IDM_LARGER, wide("Larger text\tCtrl++").as_ptr());
    AppendMenuW(menu, MF_STRING, IDM_SMALLER, wide("Smaller text\tCtrl+-").as_ptr());
    AppendMenuW(menu, MF_STRING, IDM_DATA, wide("Open data folder").as_ptr());
    AppendMenuW(menu, MF_STRING, IDM_ABOUT, wide("About Myanmar Spelling\tF1").as_ptr());

    let dpi = GetDpiForWindow(main).max(96);
    let myanmar_face = if font_installed("Pyidaungsu") { "Pyidaungsu" } else { "Myanmar Text" };
    let icon_face = if font_installed("Segoe Fluent Icons") { "Segoe Fluent Icons" } else { "Segoe MDL2 Assets" };
    let (fonts, m) = App::make_fonts(dpi, settings.text_size, myanmar_face, icon_face);
    let mine = store.lines(MY_WORDS);
    let entries = words::merge(entries, mine.iter().map(|l| words::parse(l, Source::Mine)).collect());
    let mut app = App {
        main,
        edit,
        list,
        dpi,
        text_size: settings.text_size,
        on_top: settings.on_top,
        myanmar_face,
        icon_face,
        fonts,
        m,
        favourites: store.lines(FAVOURITES),
        recent: store.lines(RECENT),
        mine,
        store,
        entries,
        by_line: HashMap::new(),
        query: String::new(),
        zawgyi_paste: false,
        from_zawgyi: None,
        rows: Vec::new(),
        status: say(""),
        hint: HINT_SEARCH,
    };
    app.index_lines();
    let (favourites, recent) = (std::mem::take(&mut app.favourites), std::mem::take(&mut app.recent));
    app.favourites = app.canonical(favourites);
    app.recent = app.canonical(recent);
    APP.with(|a| *a.borrow_mut() = Some(app));
    apply_fonts();

    match saved {
        Some(r) => {
            let mut wp: WINDOWPLACEMENT = zeroed();
            wp.length = size_of::<WINDOWPLACEMENT>() as u32;
            wp.showCmd = SW_HIDE as u32;
            wp.rcNormalPosition = r;
            SetWindowPlacement(main, &wp);
        }
        None => {
            let mut r = rect(0, 0, scale(420, dpi), scale(560, dpi));
            AdjustWindowRectExForDpi(&mut r, style, 0, 0, dpi);
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            let mut work: RECT = zeroed();
            SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut work as *mut RECT as _, 0);
            let x = work.left + (work.right - work.left - w) / 2;
            let y = work.top + (work.bottom - work.top - h) / 2;
            SetWindowPos(main, null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
    relayout();
    apply_on_top(main, settings.on_top);
    refresh(false);
    main
}

fn main() {
    unsafe {
        // One window: opening the app again brings up the one already running.
        let _single = CreateMutexW(null(), 0, wide("Local\\MyanmarSpelling").as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let other = FindWindowW(wide(CLASS).as_ptr(), null());
            if !other.is_null() {
                let mut pid = 0;
                GetWindowThreadProcessId(other, &mut pid);
                AllowSetForegroundWindow(pid);
                PostMessageW(other, WM_APP_SHOW, 0, 0);
            }
            return;
        }

        let main = create(words::embedded(), Store::appdata());
        ShowWindow(main, SW_SHOW);
        TASKBAR_CREATED.store(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()), Relaxed);
        add_tray(main);
        if RegisterHotKey(main, HOTKEY, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, 'M' as u32) == 0 {
            tell(say(format!("{HOTKEY_NAME} is taken by another app")));
        }
        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe fn pump() {
        let mut msg: MSG = zeroed();
        while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    unsafe fn type_text(text: &str) {
        let edit = with(|a| a.edit).unwrap();
        SetWindowTextW(edit, wide(text).as_ptr());
    }

    /// The selected row's word and source, or "add" for the add row.
    unsafe fn selected() -> Option<(String, Option<Source>)> {
        let current = selection();
        with(|a| match a.rows.get(current as usize) {
            Some(Row::Word { entry, .. }) => Some((a.entries[*entry].word.clone(), Some(a.entries[*entry].source))),
            Some(Row::Add(w)) => Some((format!("add {w}"), None)),
            _ => None,
        })
        .flatten()
    }

    unsafe fn headers() -> Vec<&'static str> {
        with(|a| a.rows.iter().filter_map(|r| if let Row::Header(h) = r { Some(*h) } else { None }).collect()).unwrap()
    }

    #[link(name = "user32")]
    extern "system" {
        fn PrintWindow(hwnd: HWND, hdc: HDC, flags: u32) -> i32;
    }
    /// PrintWindow: the window's own drawing, even off-screen.
    const PW_RENDERFULLCONTENT: u32 = 2;

    /// Where the next About picture goes, if one is wanted.
    static ABOUT_PICTURE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

    /// Keeps the About off-screen, then on its first timer tick saves a picture of
    /// it when one is wanted, and closes it.
    unsafe extern "system" fn close_about(h: HWND, msg: u32, _: WPARAM, _: LPARAM, _: isize) -> windows_sys::core::HRESULT {
        use windows_sys::Win32::UI::Controls::{TDM_CLICK_BUTTON, TDN_CREATED, TDN_TIMER};
        match msg as i32 {
            TDN_CREATED => {
                SetWindowPos(h, null_mut(), -20000, -20000, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            }
            TDN_TIMER => {
                if let Some(path) = ABOUT_PICTURE.lock().unwrap().take() {
                    let mut r: RECT = zeroed();
                    GetWindowRect(h, &mut r);
                    let (w, ht) = (r.right - r.left, r.bottom - r.top);
                    let screen = GetDC(null_mut());
                    let mem = CreateCompatibleDC(screen);
                    let bmp = CreateCompatibleBitmap(screen, w, ht);
                    let old = SelectObject(mem, bmp);
                    PrintWindow(h, mem, PW_RENDERFULLCONTENT);
                    SelectObject(mem, old);
                    write_bmp(&path, mem, bmp, w, ht);
                    DeleteObject(bmp);
                    DeleteDC(mem);
                    ReleaseDC(null_mut(), screen);
                }
                SendMessageW(h, TDM_CLICK_BUTTON as u32, IDCLOSE as WPARAM, 0);
            }
            _ => {}
        }
        S_OK
    }

    #[test]
    fn the_about_opens_and_credits_every_list() {
        use windows_sys::Win32::UI::Controls::TDF_CALLBACK_TIMER;
        unsafe {
            let main = create(words::embedded(), store::scratch("about"));
            assert_eq!(about(main, Some(close_about), TDF_CALLBACK_TIMER), S_OK);
            DestroyWindow(main);
        }
        for credit in ["Kanaung wordlists", "Myanmar Wiktionary", "CC BY-SA", "LeRoy Benjamin Sharon", "BSD", "Rabbit"] {
            assert!(ABOUT.contains(credit), "{credit}");
        }
        let licence = word_list_licence();
        assert!(licence.starts_with("Copyright (c) 2013, LeRoy Benjamin Sharon\nAll rights reserved.\n\n"));
        assert!(licence.contains("Redistributions in binary form must reproduce the above copyright notice, this list"), "lines joined");
        assert_eq!(licence.split("\n\n").count(), 6, "paragraphs kept");
    }

    #[test]
    fn a_rule_the_typed_word_breaks_shows_above_the_matches() {
        unsafe {
            let main = create(words::embedded(), store::scratch("rule"));
            type_text("ဓား");
            let first = with(|a| match &a.rows[0] { Row::Note(t) => Some(t.clone()), _ => None }).unwrap();
            assert_eq!(first.as_deref(), Some("ဓါ, not ဓာ: ခ ဂ င ဒ ဓ ပ ဝ take ါ"));
            // Above the banner when there is one: why first, then what to pick.
            type_text("ဖါးကြီး");
            assert!(with(|a| matches!(a.rows[0], Row::Note(_)) && matches!(a.rows[1], Row::Banner(_))).unwrap());
            type_text("ဓား");
            assert_eq!(headers()[0], "Close spellings in the book");
            assert!(!with(|a| a.selectable(0)).unwrap());
            type_text("ဓါး");
            assert!(with(|a| a.rows.iter().all(|r| !matches!(r, Row::Note(_)))).unwrap());
            DestroyWindow(main);
        }
    }

    /// Saves the bitmap selected out of `mem` as a .bmp.
    unsafe fn write_bmp(path: &str, mem: HDC, bmp: HBITMAP, w: i32, h: i32) {
        let mut info: BITMAPINFO = zeroed();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = w;
        info.bmiHeader.biHeight = -h;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        GetDIBits(mem, bmp, 0, h as u32, pixels.as_mut_ptr() as _, &mut info, DIB_RGB_COLORS);

        let mut file = Vec::new();
        let data_at = 14 + 40;
        file.extend_from_slice(b"BM");
        file.extend_from_slice(&((data_at + pixels.len()) as u32).to_le_bytes());
        file.extend_from_slice(&0u32.to_le_bytes());
        file.extend_from_slice(&(data_at as u32).to_le_bytes());
        file.extend_from_slice(&40u32.to_le_bytes());
        file.extend_from_slice(&w.to_le_bytes());
        file.extend_from_slice(&(-h).to_le_bytes());
        file.extend_from_slice(&1u16.to_le_bytes());
        file.extend_from_slice(&32u16.to_le_bytes());
        file.extend_from_slice(&[0u8; 24]);
        file.extend_from_slice(&pixels);
        std::fs::write(path, file).unwrap();
    }

    /// Draws the hidden window into a bitmap and saves it as a .bmp.
    unsafe fn snapshot(main: HWND, path: &str) {
        let mut c: RECT = zeroed();
        GetClientRect(main, &mut c);
        let (w, h) = (c.right, c.bottom);
        let screen = GetDC(null_mut());
        let mem = CreateCompatibleDC(screen);
        let bmp = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(mem, bmp);
        SendMessageW(main, WM_PRINTCLIENT, mem as WPARAM, (PRF_CLIENT | PRF_ERASEBKGND) as LPARAM);
        // Children draw themselves at their own position.
        for child in [with(|a| a.edit).unwrap(), with(|a| a.list).unwrap()] {
            let mut r: RECT = zeroed();
            GetWindowRect(child, &mut r);
            let mut p = POINT { x: r.left, y: r.top };
            ScreenToClient(main, &mut p);
            let saved = SaveDC(mem);
            SetViewportOrgEx(mem, p.x, p.y, null_mut());
            IntersectClipRect(mem, 0, 0, r.right - r.left, r.bottom - r.top);
            SendMessageW(child, WM_PRINT, mem as WPARAM, (PRF_CLIENT | PRF_NONCLIENT | PRF_ERASEBKGND) as LPARAM);
            RestoreDC(mem, saved);
        }
        SelectObject(mem, old);
        write_bmp(path, mem, bmp, w, h);
        DeleteObject(bmp);
        DeleteDC(mem);
        ReleaseDC(null_mut(), screen);
    }

    #[test]
    #[ignore = "writes pictures of the window for a person to look at"]
    fn snapshots() {
        let dir = std::env::var("SNAPSHOT_DIR").unwrap_or_else(|_| ".".into());
        let store = store::scratch("snapshots");
        store.save(MY_WORDS, &["အင်တာနက်".into()]).unwrap();
        store.save(FAVOURITES, &["ယုံကြည်".into(), "ဆရာ".into(), "အင်တာနက်".into(), "ကြိုးစား".into()]).unwrap();
        store.save(RECENT, &["ကဏန်း(သတ္တဝါ)".into(), "ပုဂ္ဂိုလ်".into(), "ကျောင်းသား".into()]).unwrap();
        unsafe {
            let main = create(words::embedded(), store);
            for (name, query) in [("1-home", ""), ("2-typing", "ကျောင်း"), ("3-add", "အီးမေးလ်"), ("4-close", "ကနန်း"), ("5-suggest", "ရုံကြည်"), ("6-word-list", "မိုဘိုင်း")] {
                type_text(query);
                pump();
                snapshot(main, &format!("{dir}/{name}.bmp"));
            }
            type_text("");
            set_text_size(1);
            set_text_size(1);
            set_text_size(1);
            toggle_on_top();
            pump();
            snapshot(main, &format!("{dir}/6-larger-on-top.bmp"));
            set_text_size(0);
            toggle_on_top();
            // Why a spelling is wrong: ါ/ာ with the book's spelling close by, the digit
            // ၀ in a word that is found, and a suggestion.
            for (name, query) in [("7-rule-aa", "ဓား"), ("8-rule-digit", "ကတိက\u{1040}တ်"), ("9-rule-suggest", "ဖါးကြီး")] {
                type_text(query);
                pump();
                snapshot(main, &format!("{dir}/{name}.bmp"));
            }
            use windows_sys::Win32::UI::Controls::{TDF_CALLBACK_TIMER, TDF_EXPANDED_BY_DEFAULT};
            for (name, flags) in [("10-about", 0), ("11-about-licence", TDF_EXPANDED_BY_DEFAULT)] {
                *ABOUT_PICTURE.lock().unwrap() = Some(format!("{dir}/{name}.bmp"));
                about(main, Some(close_about), TDF_CALLBACK_TIMER | flags);
            }
            DestroyWindow(main);
        }
    }

    #[test]
    fn stepping_skips_headings() {
        unsafe {
            let main = create(words::embedded(), store::scratch("stepping"));
            type_text("ကစား");
            let (rows, words) = with(|a| (a.rows.len(), (0..a.rows.len() as i32).filter(|&i| a.selectable(i)).count())).unwrap();
            assert!(headers().len() >= 2 && words > 2);
            let mut seen = vec![selection()];
            for _ in 0..rows {
                step(1);
                if selection() != *seen.last().unwrap() {
                    seen.push(selection());
                }
            }
            assert_eq!(seen.len(), words, "every word reached once, in order");
            assert!(seen.windows(2).all(|p| p[0] < p[1]));
            assert!(seen.iter().all(|&i| with(|a| a.selectable(i)).unwrap()));
            step(-1000);
            assert_eq!(selection(), seen[0]);
            DestroyWindow(main);
        }
    }

    #[test]
    fn the_typed_word_is_selected_even_below_close_spellings() {
        unsafe {
            let main = create(words::embedded(), store::scratch("close"));
            type_text("ကနန်း");
            assert_eq!(headers()[0], "Close spellings in the book");
            assert_eq!(selected(), Some(("ကနန်း".into(), Some(Source::Wiktionary))));
            DestroyWindow(main);
        }
    }

    #[test]
    fn favourites_are_saved_and_shown_when_the_box_is_empty() {
        unsafe {
            let store = store::scratch("favourites");
            let file = store.dir.join(FAVOURITES);
            let main = create(words::embedded(), store);
            assert_eq!(headers(), Vec::<&str>::new());
            type_text("ကဏန်း");
            toggle_star(selection());
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "ကဏန်း(သတ္တဝါ)\n");
            type_text("");
            assert_eq!(headers(), vec!["Favourites"]);
            assert_eq!(selected(), Some(("ကဏန်း".into(), Some(Source::Book))));
            assert!(with(|a| a.status.text.contains("1 favourite")).unwrap());
            // Unstarring from the list takes it off the list.
            toggle_star(selection());
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "");
            assert_eq!(headers(), Vec::<&str>::new());
            DestroyWindow(main);
        }
    }

    #[test]
    fn plain_words_typed_into_the_favourites_file_are_found() {
        unsafe {
            let store = store::scratch("hand-typed");
            store.save(FAVOURITES, &["ယုံကြည်".into(), "ယုံ ကြည်".into(), "မရှိသောစကားလုံး".into()]).unwrap();
            let main = create(words::embedded(), store);
            assert_eq!(selected(), Some(("ယုံကြည်".into(), Some(Source::Book))));
            let row = selection();
            let starred = with(|a| a.entry_at(row).is_some_and(|e| a.is_favourite(e))).unwrap();
            assert!(starred, "drawn with a filled star");
            let shown = with(|a| a.rows.iter().filter(|r| matches!(r, Row::Word { .. })).count()).unwrap();
            assert_eq!(shown, 1, "the same word twice shows once; an unknown line is skipped");
            DestroyWindow(main);
        }
    }

    #[test]
    fn recent_copies_show_under_favourites() {
        unsafe {
            let main = create(words::embedded(), store::scratch("recent"));
            for word in ["ဆရာ", "ကဏန်း", "ဆရာ"] {
                type_text(word);
                let row = selection();
                let entry = with(|a| a.entry_at(row)).unwrap().unwrap();
                with(|a| a.record_recent(entry).unwrap());
            }
            type_text("");
            assert_eq!(headers(), vec!["Recent"]);
            assert_eq!(selected(), Some(("ဆရာ".into(), Some(Source::Wiktionary))));
            let n = with(|a| a.rows.iter().filter(|r| matches!(r, Row::Word { .. })).count()).unwrap();
            assert_eq!(n, 2, "a word copied twice shows once");
            DestroyWindow(main);
        }
    }

    #[test]
    fn own_words_can_be_added_found_and_removed() {
        unsafe {
            let store = store::scratch("mine");
            let file = store.dir.join(MY_WORDS);
            let main = create(words::embedded(), store);
            type_text("အီးမေးလ်");
            // With nothing close, the add row is picked, so Enter adds.
            assert_eq!(selected(), Some(("add အီးမေးလ်".into(), None)));
            activate_selected();
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "အီးမေးလ်\n");
            assert_eq!(selected(), Some(("အီးမေးလ်".into(), Some(Source::Mine))));
            add_typed("အီးမေးလ်");
            assert_eq!(with(|a| a.status.text.clone()).unwrap(), "Already in your words: ");
            add_typed("ကဏန်း");
            assert_eq!(with(|a| a.status.text.clone()).unwrap(), "Already in the book: ");
            type_text("အီးမေးလ်");
            assert!(remove_selected_mine());
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "");
            assert_eq!(selected(), Some(("add အီးမေးလ်".into(), None)));
            // Book words can't be removed: Ctrl+Delete goes to the search box.
            type_text("ကဏန်း");
            assert!(!remove_selected_mine());
            DestroyWindow(main);
        }
    }

    #[test]
    fn the_add_row_follows_suggestions() {
        unsafe {
            let main = create(words::embedded(), store::scratch("add-after"));
            type_text("ရုံကြည်");
            let kinds = with(|a| {
                a.rows.iter().map(|r| match r { Row::Banner(_) => 'b', Row::Word { .. } => 'w', Row::Add(_) => 'a', _ => '?' }).collect::<String>()
            })
            .unwrap();
            assert!(kinds.starts_with("bw") && kinds.ends_with("wa"), "{kinds}");
            assert_ne!(selected(), Some(("add ရုံကြည်".into(), None)), "a suggestion is picked first");
            DestroyWindow(main);
        }
    }

    #[test]
    fn own_words_load_after_the_lists_and_skip_known_words() {
        unsafe {
            let store = store::scratch("mine-load");
            store.save(MY_WORDS, &["အင်တာနက်".into(), "ကဏန်း".into()]).unwrap();
            let main = create(words::embedded(), store);
            type_text("အင်တာနက်");
            assert_eq!(selected(), Some(("အင်တာနက်".into(), Some(Source::Mine))));
            let mine = with(|a| a.entries.iter().filter(|e| e.source == Source::Mine).count()).unwrap();
            assert_eq!(mine, 1, "ကဏန်း is the book's already");
            DestroyWindow(main);
        }
    }

    #[test]
    fn settings_are_restored_and_saved_on_close() {
        unsafe {
            let store = store::scratch("app-settings");
            let dir = store.dir.clone();
            Settings { window: Some([100, 100, 600, 800]), on_top: true, text_size: 130 }.save(&store).unwrap();
            let main = create(words::embedded(), store);
            let mut wp: WINDOWPLACEMENT = zeroed();
            wp.length = size_of::<WINDOWPLACEMENT>() as u32;
            GetWindowPlacement(main, &mut wp);
            let r = wp.rcNormalPosition;
            assert_eq!([r.left, r.top, r.right, r.bottom], [100, 100, 600, 800]);
            assert_eq!(with(|a| (a.text_size, a.on_top)).unwrap(), (130, true));
            assert!(GetWindowLongW(main, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0);
            set_text_size(1);
            toggle_on_top();
            DestroyWindow(main);
            let s = Settings::read(&Store { dir });
            assert_eq!((s.window, s.on_top, s.text_size), (Some([100, 100, 600, 800]), false, 140));
        }
    }

    #[test]
    fn text_size_stays_in_range() {
        unsafe {
            let main = create(words::embedded(), store::scratch("size"));
            for _ in 0..30 {
                set_text_size(1);
            }
            assert_eq!(with(|a| a.text_size).unwrap(), 200);
            for _ in 0..30 {
                set_text_size(-1);
            }
            assert_eq!(with(|a| a.text_size).unwrap(), 80);
            set_text_size(0);
            assert_eq!(with(|a| a.text_size).unwrap(), 100);
            DestroyWindow(main);
        }
    }
}
