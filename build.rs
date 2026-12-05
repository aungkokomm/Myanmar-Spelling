use std::collections::HashSet;
use std::{env, fs, path::Path};

fn main() {
    println!("cargo:rerun-if-changed=data/words.txt");
    println!("cargo:rerun-if-changed=data/wiktionary.txt");
    println!("cargo:rerun-if-changed=data/burmese-word-list.txt");
    println!("cargo:rerun-if-changed=app.rc");
    println!("cargo:rerun-if-changed=app.ico");
    println!("cargo:rerun-if-changed=app.manifest");

    // Clean the word lists once, at build time, and embed them compressed.
    let raw = fs::read_to_string("data/words.txt").expect("data/words.txt");
    let mut seen = HashSet::new();
    let mut book = String::new();
    let mut ended = false;
    for line in raw.lines() {
        // Zero-width spaces and stray backticks are left over from the PDF extraction.
        let line: String = line
            .chars()
            .filter(|c| !matches!(c, '\u{200B}' | '\u{FEFF}' | '`'))
            .collect();
        let line = line.trim();
        // The word list ends where the book's appendix on graded spelling begins.
        if line == "အဆင့်သတ်ပုံ" {
            ended = true;
            break;
        }
        if !line.is_empty() && seen.insert(line.to_string()) {
            book.push_str(line);
            book.push('\n');
        }
    }
    assert!(ended, "appendix heading not found; the word list would include prose");

    let wiktionary = other_list("data/wiktionary.txt");
    let word_list = other_list("data/burmese-word-list.txt");

    let out = Path::new(&env::var("OUT_DIR").unwrap()).to_path_buf();
    for (name, text) in [("book.bin", &book), ("wiktionary.bin", &wiktionary), ("word-list.bin", &word_list)] {
        fs::write(out.join(name), miniz_oxide::deflate::compress_to_vec(text.as_bytes(), 10)).unwrap();
    }

    // The manifest goes into every binary, tests included, so test snapshots
    // draw with the same common controls and DPI awareness as the app.
    let manifest = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("app.manifest");
    println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", manifest.display());

    embed_resource::compile("app.rc", embed_resource::NONE)
        .manifest_optional()
        .unwrap();
}

/// Wiktionary's titles or the Burmese word list, one word a line: Burmese only.
/// Shan, Mon and Karen letters sit higher in the Myanmar block, and a line of
/// digits or punctuation is no word.
fn other_list(path: &str) -> String {
    let raw = fs::read_to_string(path).expect(path);
    let mut seen = HashSet::new();
    let mut out = String::new();
    for line in raw.lines() {
        let mut word = String::new();
        for c in line.chars() {
            match c {
                // The joiners U+200C and U+200D marked Wiktionary titles damaged by a
                // conversion from Zawgyi; the user fixed those by hand on 2026-10-09. A
                // keyboard can still leave one inside a word typed since, so drop them.
                '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{FEFF}' => {}
                // The digit ၀ typed for the letter ဝ; no word mixes it with other digits.
                '\u{1040}' => word.push('\u{101D}'),
                // Zawgyi's stacked ဘ, left in the word list by the old encoding.
                '\u{1093}' => word.push_str("\u{1039}\u{1018}"),
                _ => word.push(c),
            }
        }
        let word = ra_after_its_letter(word.trim());
        let burmese = word.chars().all(|c| ('\u{1000}'..='\u{104F}').contains(&c));
        let letter = word.chars().any(|c| ('\u{1000}'..='\u{102A}').contains(&c));
        // Zawgyi, the old non-Unicode encoding: a vowel sign first, ္ last, or ေ
        // last after a sign (ပိုင်းေ), the letter it was typed before missing.
        let mut tail = word.chars().rev();
        let dangling = tail.next() == Some('\u{1031}')
            && tail.next().is_some_and(|c| !('\u{1000}'..='\u{1021}').contains(&c) && !('\u{103B}'..='\u{103E}').contains(&c));
        let zawgyi = word.starts_with(|c| ('\u{102B}'..='\u{103E}').contains(&c)) || word.ends_with('\u{1039}') || dangling;
        if burmese && letter && !zawgyi && seen.insert(word.clone()) {
            out.push_str(&word);
            out.push('\n');
        }
    }
    out
}

/// Zawgyi typed ြ before the letter it belongs to, where Unicode puts it after:
/// ကြက်ြခံ is ကြက်ခြံ, and ကေြာင်, with ေ typed first too, is ကြောင်.
fn ra_after_its_letter(word: &str) -> String {
    let mut c: Vec<char> = word.chars().collect();
    let letter = |ch: char| ('\u{1000}'..='\u{1021}').contains(&ch);
    for i in 0..c.len() {
        if c[i] != '\u{103C}' {
            continue;
        }
        if i >= 2 && c[i - 1] == '\u{1031}' && letter(c[i - 2]) {
            c.swap(i - 1, i);
        } else if (i == 0 || !(letter(c[i - 1]) || c[i - 1] == '\u{1039}')) && c.get(i + 1).is_some_and(|&n| letter(n)) {
            c.swap(i, i + 1);
        }
    }
    c.into_iter().collect()
}
