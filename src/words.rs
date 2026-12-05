//! The word lists: parsing, match keys and search.

use std::collections::HashSet;

/// Where a word comes from, in the order results show them.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Source {
    /// The spelling book: the official spelling.
    Book,
    /// Words the user added.
    Mine,
    Wiktionary,
    /// The Burmese word list from Myanmar Karen Word Lists.
    WordList,
}

/// One word, as a line of the book.
pub struct Entry {
    /// Headword as printed, without the usage note or the verb dash.
    pub word: String,
    /// Usage note, brackets included, e.g. "(သတ္တဝါ)".
    pub note: Option<String>,
    /// The book marks verbs with a trailing "-".
    pub verb: bool,
    pub source: Source,
    key: Vec<char>,
    /// UTF-16 offset in `word` of each `key` char.
    at: Vec<u16>,
}

impl Entry {
    /// The entry written back in the book's own line format; saved lists use it.
    pub fn line(&self) -> String {
        format!("{}{}{}", self.word, if self.verb { "-" } else { "" }, self.note.as_deref().unwrap_or(""))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Group {
    /// Book words one slip away from a word typed exactly as only another source has it.
    Close,
    Starts,
    Contains,
    Suggest,
}

pub struct Hit {
    pub entry: usize,
    pub group: Group,
    /// UTF-16 ranges of the word that differ from what was typed (suggestions only).
    pub marks: Vec<(usize, usize)>,
}

/// The cleaned word lists that build.rs embeds: the book, then the Wiktionary
/// words the book doesn't have, then the word list's words neither has.
pub fn embedded() -> Vec<Entry> {
    let entries = merge(unpack(BOOK, Source::Book), unpack(WIKTIONARY, Source::Wiktionary));
    merge(entries, unpack(WORD_LIST, Source::WordList))
}

const BOOK: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/book.bin"));
const WIKTIONARY: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/wiktionary.bin"));
const WORD_LIST: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/word-list.bin"));

fn unpack(packed: &[u8], source: Source) -> Vec<Entry> {
    let text = miniz_oxide::inflate::decompress_to_vec(packed).expect("embedded word list");
    load(std::str::from_utf8(&text).expect("embedded word list is UTF-8"), source)
}

pub fn load(text: &str, source: Source) -> Vec<Entry> {
    text.lines().map(str::trim).filter(|l| !l.is_empty()).map(|l| parse(l, source)).collect()
}

/// `entries` followed by the entries of `more` whose spelling isn't there yet.
pub fn merge(mut entries: Vec<Entry>, more: Vec<Entry>) -> Vec<Entry> {
    let mut seen: HashSet<Vec<char>> = entries.iter().map(|e| e.key.clone()).collect();
    entries.extend(more.into_iter().filter(|e| seen.insert(e.key.clone())));
    entries
}

pub fn parse(line: &str, source: Source) -> Entry {
    let (head, note) = match line.find('(') {
        Some(i) => (&line[..i], Some(line[i..].trim().to_string())),
        None => (line, None),
    };
    let head = head.trim_end();
    let verb = head.ends_with('-');
    let word = head.trim_end_matches('-').trim_end().to_string();
    let (key, at) = key(&word);
    Entry { word, note, verb, source, key, at }
}

/// Typed text as a word to add: invisible characters dropped, ends trimmed.
pub fn clean(text: &str) -> String {
    let s: String = text.chars().filter(|c| !matches!(c, '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{FEFF}')).collect();
    s.trim().to_string()
}

pub fn is_myanmar(text: &str) -> bool {
    text.chars().any(|c| ('\u{1000}'..='\u{109F}').contains(&c))
}

/// The entry spelled exactly like `text`, if any.
pub fn find(entries: &[Entry], text: &str) -> Option<usize> {
    let (q, _) = key(text);
    if q.is_empty() {
        return None;
    }
    entries.iter().position(|e| e.key == q)
}

fn is_mark(c: u32) -> bool {
    matches!(c, 0x102B..=0x103E | 0x1056..=0x1059 | 0x105E..=0x1060 | 0x1062..=0x1064
        | 0x1067..=0x106D | 0x1071..=0x1074 | 0x1082..=0x108D | 0x108F | 0x109A..=0x109D)
}

const ASAT: char = '\u{103A}';
const VIRAMA: u16 = 0x1039;

/// Match key: invisible characters and spaces dropped, look-alike encodings unified,
/// and the marks after each letter sorted, so spellings that look the same match.
fn key(s: &str) -> (Vec<char>, Vec<u16>) {
    let mut chars: Vec<(char, u16)> = Vec::new();
    let mut off = 0u16;
    for c in s.chars() {
        let here = off;
        off += c.len_utf16() as u16;
        if !(matches!(c, '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{FEFF}' | '-') || c.is_whitespace()) {
            chars.push((c, here));
        }
    }
    for i in 0..chars.len() {
        match chars[i].0 {
            // The digit ၀ typed for the letter ဝ
            '\u{1040}' => chars[i].0 = '\u{101D}',
            // ဥ typed where ဉ belongs: ဥ never takes asat
            '\u{1025}' if chars[i + 1..].iter().take_while(|c| is_mark(c.0 as u32)).any(|c| c.0 == ASAT) => {
                chars[i].0 = '\u{1009}'
            }
            // ဥ + ီ is ဦ
            '\u{1025}' if chars.get(i + 1).is_some_and(|c| c.0 == '\u{102E}') => {
                chars[i].0 = '\u{1026}';
                chars[i + 1].0 = '\0';
            }
            _ => {}
        }
    }
    chars.retain(|c| c.0 != '\0');
    let mut i = 0;
    while i < chars.len() {
        let mut j = i + 1;
        while j < chars.len() && is_mark(chars[j].0 as u32) {
            j += 1;
        }
        chars[i + 1..j].sort_by_key(|c| c.0);
        i = j;
    }
    chars.into_iter().unzip()
}

/// Words that start with the query, then words that contain it.
/// When nothing matches, the closest spellings instead.
pub fn search(entries: &[Entry], query: &str) -> Vec<Hit> {
    let (q, _) = key(query);
    if q.is_empty() {
        return Vec::new();
    }
    let mut starts = Vec::new();
    let mut contains = Vec::new();
    for (i, e) in entries.iter().enumerate() {
        if e.key.starts_with(&q) {
            starts.push(i);
        } else if e.key.windows(q.len()).any(|w| w == q.as_slice()) {
            contains.push(i);
        }
    }
    if starts.is_empty() && contains.is_empty() {
        return suggest(entries, &q);
    }
    // The word itself before the longer words built on it, and the book first.
    starts.sort_by_key(|&i| (entries[i].key.len() != q.len(), entries[i].source));
    contains.sort_by_key(|&i| entries[i].source);
    let hit = |group| move |entry| Hit { entry, group, marks: Vec::new() };
    close_in_book(entries, &q)
        .into_iter()
        .chain(starts.into_iter().map(hit(Group::Starts)))
        .chain(contains.into_iter().map(hit(Group::Contains)))
        .collect()
}

/// When the query is spelled exactly as another list or the user has it but the
/// book doesn't, the book's words one slip away: often the book's spelling of the same word.
fn close_in_book(entries: &[Entry], q: &[char]) -> Vec<Hit> {
    let exact = |in_book: bool| entries.iter().any(|e| (e.source == Source::Book) == in_book && e.key == q);
    if exact(true) || !exact(false) {
        return Vec::new();
    }
    let classes = classes();
    let mut grid = Vec::new();
    entries
        .iter()
        .enumerate()
        .filter(|(_, e)| e.source == Source::Book && e.key.len().abs_diff(q.len()) <= 1)
        .filter_map(|(i, e)| {
            let a = align(q, &e.key, 1, classes, &mut grid)?;
            let whole = a.start == 0 && a.end == e.key.len();
            whole.then(|| Hit { entry: i, group: Group::Close, marks: marks(e, &a.diff) })
        })
        .collect()
}

const MAX_SUGGESTIONS: usize = 50;

fn suggest(entries: &[Entry], q: &[char]) -> Vec<Hit> {
    let limit = match q.len() {
        0..=2 => return Vec::new(),
        3..=4 => 2,
        _ => 3,
    };
    let classes = classes();
    let mut grid = Vec::new();
    let mut found = Vec::new();
    for (i, e) in entries.iter().enumerate() {
        if let Some(a) = align(q, &e.key, limit, classes, &mut grid) {
            // Whole word, then start of a word, then anywhere inside one.
            let place = if a.start > 0 { 2 } else if a.end < e.key.len() { 1 } else { 0 };
            found.push((a.cost, place, e.source, i, a.diff));
        }
    }
    found.sort_by_key(|f| (f.0, f.1, f.2, f.3));
    // Only the closest spellings: one step further away is mostly noise.
    let best = found.first().map_or(0, |f| f.0);
    found.retain(|f| f.0 == best);
    found.truncate(MAX_SUGGESTIONS);
    found
        .into_iter()
        .map(|(_, _, _, i, diff)| Hit { entry: i, group: Group::Suggest, marks: marks(&entries[i], &diff) })
        .collect()
}

/// UTF-16 ranges of the word to underline, from the key positions that differ.
fn marks(e: &Entry, diff: &[usize]) -> Vec<(usize, usize)> {
    let units: Vec<u16> = e.word.encode_utf16().collect();
    let mut marks: Vec<(usize, usize)> = diff.iter().map(|&k| cluster(&units, e.at[k] as usize)).collect();
    marks.sort();
    marks.dedup();
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for m in marks {
        match merged.last_mut() {
            Some(last) if m.0 <= last.1 => last.1 = last.1.max(m.1),
            _ => merged.push(m),
        }
    }
    merged
}

/// The letter and its marks around a UTF-16 offset: what draws as one unit.
fn cluster(units: &[u16], at: usize) -> (usize, usize) {
    let starts_cluster =
        |p: usize| p == 0 || (!is_mark(units[p] as u32) && units[p - 1] != VIRAMA);
    let mut start = at;
    while !starts_cluster(start) {
        start -= 1;
    }
    let mut end = at + 1;
    while end < units.len() && !starts_cluster(end) {
        end += 1;
    }
    (start, end)
}

/// Letters that take the tall aa ါ in the book; every other letter takes ာ. The
/// book has no exception, and it counts ဓ among them (ဓါး, ဓါတ်), where the other
/// lists mostly write ဓာ.
const TALL_AA: &str = "ခဂငဒဓပဝ";

/// Why the typed spelling breaks one of the book's rules, a line for each rule
/// broken: the mix-ups that have a rule behind them, not the ones that only sound alike.
pub fn reasons(text: &str) -> Vec<String> {
    let c: Vec<char> = text.chars().collect();
    let mut found: Vec<String> = Vec::new();
    for (i, &ch) in c.iter().enumerate() {
        let reason = match ch {
            'ါ' | 'ာ' => {
                // The letter right before it, past ေ: a medial between (ပြော) or a
                // letter stacked under another (သိက္ခာ) follows no such rule.
                let j = if i > 0 && c[i - 1] == 'ေ' { i - 1 } else { i };
                let letter = j.checked_sub(1).map(|k| c[k]).filter(|l| ('\u{1000}'..='\u{1021}').contains(l));
                let stacked = j >= 2 && c[j - 2] == '\u{1039}';
                match letter.filter(|_| !stacked) {
                    Some(l) if TALL_AA.contains(l) != (ch == 'ါ') => {
                        // The syllable as typed and as the book writes it: ပော and ပေါ.
                        let typed: String = c[j - 1..=i].iter().collect();
                        let right: String = c[j - 1..i].iter().chain([if ch == 'ါ' { &'ာ' } else { &'ါ' }]).collect();
                        let only = if ch == 'ါ' { "only " } else { "" };
                        Some(format!("{right}, not {typed}: {only}ခ ဂ င ဒ ဓ ပ ဝ take ါ"))
                    }
                    _ => None,
                }
            }
            // The digit ၀ among letters and signs, rather than in a number. The two
            // look the same, so the note names them.
            '\u{1040}' => {
                let is = |k: Option<&char>, from: char, to: char| k.is_some_and(|c| (from..=to).contains(c));
                let (before, after) = (i.checked_sub(1).and_then(|k| c.get(k)), c.get(i + 1));
                let in_word = is(before, '\u{1000}', '\u{103F}') || is(after, '\u{1000}', '\u{103F}');
                let in_number = is(before, '\u{1040}', '\u{1049}') || is(after, '\u{1040}', '\u{1049}');
                (in_word && !in_number).then(|| "Typed with the digit zero, not the letter ဝ (wa)".to_string())
            }
            // ဥ never takes asat or has a letter stacked under it; ဉ does.
            'ဥ' if c[i + 1..].iter().take_while(|&&m| is_mark(m as u32) && m != '\u{1039}').any(|&m| m == ASAT) => {
                Some("ဉ်, not ဥ်: ဥ never takes asat".to_string())
            }
            'ဥ' if c.get(i + 1) == Some(&'\u{1039}') => {
                let under: String = c.get(i + 2).into_iter().collect();
                Some(format!("ဉ္{under}, not ဥ္{under}: no letter stacks under ဥ"))
            }
            'ဥ' if c.get(i + 1) == Some(&'ီ') => Some("ဦ is one letter, not ဥ and ီ".to_string()),
            _ => None,
        };
        if let Some(r) = reason.filter(|r| !found.contains(r)) {
            found.push(r);
        }
    }
    found
}

/// Letters that are pronounced alike and get mixed up in spelling.
const ALIKE: &[&str] = &[
    "ျြ", "ိီ", "ုူ", "ယရ", "ဗဘ", "ဒဓဍဎ", "တဋ", "ထဌ", "နဏ", "လဠ", "သဿ", "ဉညဥ", "ဝ၀", "ရ၇", "ါာ",
];
/// Final consonants (before asat) that sound alike.
const ALIKE_FINAL: &[&str] = &["ကတပ", "နမ", "ဉင"];

/// For each Myanmar character, one bit per `ALIKE` and `ALIKE_FINAL` group it is in.
struct Classes {
    alike: [u16; 0xA0],
    finals: [u8; 0xA0],
}

fn classes() -> &'static Classes {
    static CLASSES: std::sync::OnceLock<Classes> = std::sync::OnceLock::new();
    CLASSES.get_or_init(|| {
        let mut t = Classes { alike: [0; 0xA0], finals: [0; 0xA0] };
        for (bit, g) in ALIKE.iter().enumerate() {
            for c in g.chars() {
                t.alike[c as usize - 0x1000] |= 1 << bit;
            }
        }
        for (bit, g) in ALIKE_FINAL.iter().enumerate() {
            for c in g.chars() {
                t.finals[c as usize - 0x1000] |= 1 << bit;
            }
        }
        t
    })
}

impl Classes {
    fn of(&self, c: char) -> (u16, u8) {
        match (c as usize).checked_sub(0x1000) {
            Some(i) if i < 0xA0 => (self.alike[i], self.finals[i]),
            _ => (0, 0),
        }
    }
}

fn is_final(s: &[char], i: usize) -> bool {
    s[i + 1..].iter().take_while(|&&c| is_mark(c as u32)).any(|&c| c == ASAT)
}

fn sub_cost(q: &[char], i: usize, w: &[char], j: usize, t: &Classes) -> u32 {
    let (a, b) = (q[i], w[j]);
    if a == b {
        return 0;
    }
    let ((alike_a, final_a), (alike_b, final_b)) = (t.of(a), t.of(b));
    if alike_a & alike_b != 0 || (final_a & final_b != 0 && is_final(q, i) && is_final(w, j)) {
        1
    } else {
        2
    }
}

/// Tone marks, asat, the stacking mark and the like are easy to forget or add by mistake.
fn gap_cost(c: char) -> u32 {
    if matches!(c, 'း' | '့' | '်' | 'ံ' | 'ှ' | 'ွ' | '္') { 1 } else { 2 }
}

struct Alignment {
    cost: u32,
    start: usize,
    end: usize,
    /// Indexes into the word's key that differ from the query.
    diff: Vec<usize>,
}

/// Cheapest match of the whole query against any stretch of the word, if within `limit`.
fn align(q: &[char], w: &[char], limit: u32, t: &Classes, grid: &mut Vec<u32>) -> Option<Alignment> {
    let (m, n) = (q.len(), w.len());
    if n == 0 {
        return None;
    }
    let cols = n + 1;
    grid.clear();
    grid.resize((m + 1) * cols, 0);
    let at = |i: usize, j: usize| i * cols + j;
    for i in 1..=m {
        grid[at(i, 0)] = grid[at(i - 1, 0)] + gap_cost(q[i - 1]);
        let mut best = grid[at(i, 0)];
        for j in 1..=n {
            let v = (grid[at(i - 1, j - 1)] + sub_cost(q, i - 1, w, j - 1, t))
                .min(grid[at(i - 1, j)] + gap_cost(q[i - 1]))
                .min(grid[at(i, j - 1)] + gap_cost(w[j - 1]));
            grid[at(i, j)] = v;
            best = best.min(v);
        }
        if best > limit {
            return None;
        }
    }
    // Prefer the longest stretch among equally cheap ones.
    let end = (0..=n).rev().min_by_key(|&j| grid[at(m, j)]).unwrap();
    let cost = grid[at(m, end)];
    if cost > limit {
        return None;
    }
    let (mut i, mut j) = (m, end);
    let mut diff = Vec::new();
    while i > 0 {
        let here = grid[at(i, j)];
        if j > 0 && here == grid[at(i - 1, j - 1)] + sub_cost(q, i - 1, w, j - 1, t) {
            if q[i - 1] != w[j - 1] {
                diff.push(j - 1);
            }
            i -= 1;
            j -= 1;
        } else if here == grid[at(i - 1, j)] + gap_cost(q[i - 1]) {
            // Typed a letter the word doesn't have: mark the letter before the gap.
            diff.push(j.saturating_sub(1).min(n - 1));
            i -= 1;
        } else {
            // The word has a letter that wasn't typed.
            diff.push(j - 1);
            j -= 1;
        }
    }
    Some(Alignment { cost, start: j, end, diff })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::OnceLock;

    /// The book alone: the search tests below were written against it.
    fn book() -> &'static [Entry] {
        static BOOK_ONLY: OnceLock<Vec<Entry>> = OnceLock::new();
        BOOK_ONLY.get_or_init(|| unpack(BOOK, Source::Book))
    }

    /// Everything the app loads.
    fn all() -> &'static [Entry] {
        static ALL: OnceLock<Vec<Entry>> = OnceLock::new();
        ALL.get_or_init(embedded)
    }

    fn words(query: &str) -> Vec<(&'static str, Group)> {
        search(book(), query).iter().map(|h| (book()[h.entry].word.as_str(), h.group)).collect()
    }

    fn top(query: &str) -> &'static str {
        words(query).first().map(|w| w.0).unwrap_or("")
    }

    #[test]
    fn embedded_list_is_clean() {
        let b = book();
        assert_eq!(b.len(), 13467);
        assert_eq!(b[0].word, "က");
        assert_eq!(b.last().unwrap().word, "ဥဿုံ");
        assert!(b.iter().all(|e| !e.word.contains('\u{200B}') && !e.word.contains('`')));
        assert!(b.iter().all(|e| !e.word.is_empty()));
    }

    #[test]
    fn other_lists_add_only_burmese_words_not_there_yet() {
        let a = all();
        assert!(a[..13467].iter().all(|e| e.source == Source::Book));
        let rest = &a[13467..];
        let count = |s: Source| rest.iter().filter(|e| e.source == s).count();
        assert_eq!((count(Source::Wiktionary), count(Source::WordList)), (18_738, 15_995));
        assert!(rest.windows(2).all(|p| p[0].source <= p[1].source), "Wiktionary, then the word list");
        assert!(rest.iter().all(|e| e.word.chars().all(|c| ('\u{1000}'..='\u{104F}').contains(&c))));
        // The book lists a word twice for another note or a verb; the others never repeat one.
        let mut keys: HashSet<&Vec<char>> = a[..13467].iter().map(|e| &e.key).collect();
        assert!(rest.iter().all(|e| keys.insert(&e.key)), "no spelling the book or an earlier list has");
    }

    #[test]
    fn the_word_list_fills_more_gaps_with_old_encodings_repaired() {
        let source = |w: &str| find(all(), w).map(|i| all()[i].source);
        assert_eq!(source("မိုဘိုင်းဖုန်း"), Some(Source::WordList));
        // Zawgyi's stacked ဘ (U+1093) as ္ဘ: the list's ကမ႓ာ… words become the
        // ကမ္ဘာ… the other lists spell, and this one is the list's own.
        assert_eq!(source("ကမ္ဘာ့လှည့်ခရီးသည်"), Some(Source::WordList));
        assert_eq!(source("ကမ္ဘာစစ်"), Some(Source::Wiktionary));
        // No joiner inside any word, and the Wiktionary titles a conversion from
        // Zawgyi damaged are now the spellings the user fixed by hand.
        assert!(all().iter().all(|e| !e.word.contains(['\u{1093}', '\u{200C}', '\u{200D}'])));
        assert_eq!(source("အေကြွးထား"), None);
        assert_eq!(source("မူးယစ်ဆေးဝါး"), Some(Source::Wiktionary));
        assert_eq!(source("အဆော်အချ"), Some(Source::Wiktionary), "typed with a joiner, kept without it");
        assert_eq!(source("အကြွေ"), Some(Source::Wiktionary));
        // The user's corrections to Wiktionary.
        assert_eq!(source("ပြဿဿနာ"), None);
        assert_eq!(source("ကီလိုဟတ်ဇ်"), Some(Source::Wiktionary));
    }

    #[test]
    fn ra_typed_before_its_letter_is_put_after_it() {
        let source = |w: &str| find(all(), w).map(|i| all()[i].source);
        // Wiktionary's ပန်တော်ြမက် and the word list's လက်ြပန်ကြိုးချည်, in Zawgyi's order.
        assert_eq!(source("ပန်တော်မြက်"), Some(Source::Wiktionary));
        assert_eq!(source("လက်ပြန်ကြိုးချည်"), Some(Source::WordList));
        assert_eq!(source("ပိုင်း\u{1031}"), None, "ေ after a sign: its letter is missing");
        assert_eq!(source("ရေ"), Some(Source::Book), "a word may end in ေ after its letter");
        for e in all() {
            let c: Vec<char> = e.word.chars().collect();
            let letter = |i: usize| i > 0 && ('\u{1000}'..='\u{1021}').contains(&c[i - 1]);
            let medial = |i: usize| i > 0 && ('\u{103B}'..='\u{103E}').contains(&c[i - 1]);
            assert!((0..c.len()).all(|i| c[i] != '\u{103C}' || letter(i)), "{}", e.word);
            // The book's one exception, ဥု့ေဩာင်း, is the book's own: it stays as printed.
            // ဩော, an old way of writing ဪ, is a spelling, not a typing slip.
            let o = |i: usize| i > 0 && c[i - 1] == '\u{1029}';
            if e.source != Source::Book {
                assert!((0..c.len()).all(|i| c[i] != '\u{1031}' || letter(i) || medial(i) || o(i)), "{}", e.word);
            }
        }
    }

    #[test]
    fn merge_skips_spellings_already_there() {
        let first = vec![parse("ကန်း", Source::Book), parse("ကန်း-(မျက်စိ...-)", Source::Book)];
        let more = vec![parse("ကန်း", Source::Wiktionary), parse("ဆ\u{200B}ရာ", Source::Wiktionary), parse("ဆရာ", Source::Wiktionary)];
        let merged = merge(first, more);
        let got: Vec<(&str, Source)> = merged.iter().map(|e| (e.word.as_str(), e.source)).collect();
        assert_eq!(got, vec![("ကန်း", Source::Book), ("ကန်း", Source::Book), ("ဆ\u{200B}ရာ", Source::Wiktionary)]);
    }

    #[test]
    fn wiktionary_fills_gaps_but_the_book_comes_first() {
        let hits = search(all(), "ဆရာ");
        assert_eq!((all()[hits[0].entry].word.as_str(), all()[hits[0].entry].source), ("ဆရာ", Source::Wiktionary));
        let starts: Vec<Source> =
            search(all(), "ကျောင်း").iter().filter(|h| h.group == Group::Starts).map(|h| all()[h.entry].source).collect();
        assert_eq!(starts[0], Source::Book);
        assert!(starts.contains(&Source::Wiktionary));
        // Apart from the word itself, which leads, the book's words come before Wiktionary's.
        assert!(starts[1..].windows(2).all(|p| p[0] <= p[1]));
    }

    #[test]
    fn finds_exact_spellings_only() {
        assert_eq!(find(all(), "ဆ\u{200B}ရာ").map(|i| all()[i].word.as_str()), Some("ဆရာ"));
        assert_eq!(find(all(), "ကစားခုန်"), None); // only inside a longer word
        assert_eq!(find(all(), " "), None);
    }

    #[test]
    fn wrongly_encoded_words_find_the_book_spelling() {
        // The digit ၀ for the letter ဝ, and ဥ for ဉ before asat (with ့ typed first)
        assert_eq!(top("ကတိက၀တ်"), "ကတိကဝတ်");
        assert_eq!(top("ကစဥ့်ကရဲ"), "ကစဉ့်ကရဲ");
        // and the build repairs Wiktionary's own copies
        assert!(all().iter().all(|e| !e.word.contains('\u{1040}')));
        assert!(find(all(), "ကောင်စီဝင်").is_some());
    }

    #[test]
    fn two_whole_letters_off_is_not_a_suggestion() {
        assert!(search(all(), "အီးမေးလ်").is_empty());
    }

    #[test]
    fn close_book_spellings_lead_when_only_wiktionary_has_the_word() {
        let hits = search(all(), "ကနန်း");
        let first = &all()[hits[0].entry];
        assert_eq!((first.word.as_str(), hits[0].group), ("ကဏန်း", Group::Close));
        assert_eq!(hits[0].marks, vec![(1, 2)]);
        assert!(hits.iter().any(|h| h.group == Group::Starts && all()[h.entry].word == "ကနန်း"));
        // A book word typed exactly gets no such group.
        assert!(search(all(), "ကဏန်း").iter().all(|h| h.group != Group::Close));
        // Nor does a word only part-way typed.
        assert!(search(all(), "ကနန").iter().all(|h| h.group != Group::Close));
    }

    #[test]
    fn parses_notes_and_verbs() {
        let e = parse("ကဏန်း(သတ္တဝါ)", Source::Book);
        assert_eq!((e.word.as_str(), e.note.as_deref(), e.verb), ("ကဏန်း", Some("(သတ္တဝါ)"), false));
        let e = parse("အုံ့-(မိုး...-)", Source::Book);
        assert_eq!((e.word.as_str(), e.note.as_deref(), e.verb), ("အုံ့", Some("(မိုး...-)"), true));
        let e = parse("နုံ့- (ဉာဏ် ...)", Source::Book);
        assert_eq!((e.word.as_str(), e.note.as_deref(), e.verb), ("နုံ့", Some("(ဉာဏ် ...)"), true));
        let e = parse("ကခုန်-", Source::Book);
        assert_eq!((e.word.as_str(), e.note, e.verb), ("ကခုန်", None, true));
    }

    #[test]
    fn lines_read_back_as_the_same_entry() {
        for e in book() {
            let again = parse(&e.line(), Source::Book);
            assert_eq!((&again.word, &again.note, again.verb), (&e.word, &e.note, e.verb), "{}", e.line());
        }
    }

    #[test]
    fn cleans_words_to_add() {
        assert_eq!(clean("  ဆ\u{200B}ရာ \n"), "ဆရာ");
        assert!(is_myanmar("ဆရာ") && !is_myanmar("abc"));
    }

    #[test]
    fn prefix_matches_come_before_contains() {
        let w = words("ကစား");
        assert_eq!(w[0], ("ကစားခုန်စား", Group::Starts));
        assert_eq!(w[1], ("ကစားဒိုင်", Group::Starts));
        assert!(w[2..].iter().all(|x| x.1 == Group::Contains));
        assert!(w.contains(&("ကံချာကစား", Group::Contains)));
    }

    #[test]
    fn the_word_itself_comes_first() {
        let w = words("ရေ");
        assert_eq!(w[0].0, "ရေ");
    }

    #[test]
    fn invisible_characters_and_mark_order_do_not_matter() {
        assert_eq!(top("ယုံ\u{200B}ကြည်"), "ယုံကြည်");
        assert_eq!(top("ယုံ ကြည်"), "ယုံကြည်");
        // ု before ိ instead of the usual ိ before ု
        assert_eq!(top("ပုဂ္ဂုိလ်"), "ပုဂ္ဂိုလ်");
        // ဥ typed for ဉ in the final
        assert_eq!(top("ဥယျာဥ်"), "ဥယျာဉ်");
    }

    #[test]
    fn suggests_the_right_spelling_and_marks_the_letter() {
        let hits = search(book(), "ကနန်း");
        assert!(hits.iter().all(|h| h.group == Group::Suggest));
        let first = &book()[hits[0].entry];
        assert_eq!(first.word, "ကဏန်း");
        assert_eq!(hits[0].marks, vec![(1, 2)]); // ဏ
        let w: Vec<&str> = hits.iter().map(|h| book()[h.entry].word.as_str()).collect();
        assert!(w.contains(&"ကဏန်းမြင်း"));
        assert!(w.contains(&"ဖောင်စီးကဏန်း"));
    }

    #[test]
    fn suggests_across_common_mix_ups() {
        assert_eq!(top("ရုံကြည်"), "ယုံကြည်"); // ယ / ရ
        assert_eq!(top("ကျိုးစား"), "ကြိုးစား"); // ျ / ြ
        assert_eq!(top("ဘိုလ်"), "ဗိုလ်"); // ဗ / ဘ
        assert_eq!(top("ပုဂိုလ်"), "ပုဂ္ဂိုလ်"); // stacked ဂ left out
        assert_eq!(top("ပျော်ရွင်"), "ပျော်ရွှင်မြူးထူး"); // ှ left out
        assert!(words("အိန်").iter().any(|w| w.0 == "အိမ်")); // final န / မ
        assert!(words("ဘုရာ").iter().any(|w| w.0 == "ဘုရား")); // missing း
    }

    #[test]
    fn says_why_a_spelling_breaks_a_rule() {
        assert_eq!(reasons("ဖါး"), vec!["ဖာ, not ဖါ: only ခ ဂ င ဒ ဓ ပ ဝ take ါ"]);
        assert_eq!(reasons("ဒါပော့"), vec!["ပေါ, not ပော: ခ ဂ င ဒ ဓ ပ ဝ take ါ"]);
        // The book writes ဓ with ါ (ဓါး, ဓါတ်), where the other lists mostly have ဓာ.
        assert_eq!(reasons("ဓား"), vec!["ဓါ, not ဓာ: ခ ဂ င ဒ ဓ ပ ဝ take ါ"]);
        assert_eq!(reasons("ကတိက\u{1040}တ်"), vec!["Typed with the digit zero, not the letter ဝ (wa)"]);
        assert_eq!(reasons("\u{1025}ယျာ\u{1025}\u{103A}"), vec!["\u{1009}\u{103A}, not \u{1025}\u{103A}: \u{1025} never takes asat"]);
        assert_eq!(reasons("ပ\u{1025}\u{1039}စမ"), vec!["\u{1009}\u{1039}စ, not \u{1025}\u{1039}စ: no letter stacks under \u{1025}"]);
        assert_eq!(reasons("\u{1025}\u{102E}း"), vec!["\u{1026} is one letter, not \u{1025} and \u{102E}"]);
        assert_eq!(reasons("ဖါဖါ"), vec!["ဖာ, not ဖါ: only ခ ဂ င ဒ ဓ ပ ဝ take ါ"], "each reason once");
        // Right spellings, a letter stacked under another, and numbers say nothing.
        let right = ["ပြော", "ဒေါ်", "သိက္ခာ", "ဓါး", "\u{1025}ယျာ\u{1009}\u{103A}", "ပ\u{1009}\u{1039}စမ", "\u{1041}\u{1040}", "\u{1026}း", "\u{1025}", "ါ", "abc"];
        for w in right {
            assert!(reasons(w).is_empty(), "{w}");
        }
        // The rules are the book's own: none of its words breaks one.
        assert!(book().iter().all(|e| reasons(&e.word).is_empty()));
    }

    #[test]
    fn suggests_the_other_aa() {
        // The book has ဓါး, never ဓား.
        let hits = search(book(), "ဓား");
        assert_eq!((book()[hits[0].entry].word.as_str(), hits[0].group), ("ဓါး", Group::Suggest));
        assert_eq!(hits[0].marks, vec![(0, 3)], "the letter with its signs");
        // A word list has ဓား: the book's spelling leads.
        assert!(search(all(), "ဓား").iter().any(|h| h.group == Group::Close && all()[h.entry].word == "ဓါး"));
    }

    #[test]
    fn nothing_for_empty_or_very_short_nonsense() {
        assert!(search(book(), "").is_empty());
        assert!(search(book(), "   ").is_empty());
        assert!(search(book(), "xy").is_empty());
    }

    #[test]
    fn cluster_keeps_stacked_letters_together() {
        let u: Vec<u16> = "ပုဂ္ဂိုလ်".encode_utf16().collect();
        // ဂ္ဂို is one unit: the second ဂ is stacked under the first
        assert_eq!(cluster(&u, 3), (2, 7));
        assert_eq!(cluster(&u, 0), (0, 2));
    }
}
