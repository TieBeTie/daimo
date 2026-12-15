//! An English word the dictionary does not know, said the Russian way by the pronunciation:
//! English letters -> IPA (rules), IPA -> Russian letters (rules). Both rule tables come from the
//! eng-to-ru-transcriber library (MIT): en_ipa_rules.tsv and ipa_ru_rules.tsv, applied one after another.
use fancy_regex::{NoExpand, Regex};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

struct Rule {
    re: Option<Regex>,
    from: String,
    to: String,
}

fn load(text: &str) -> Vec<Rule> {
    text.lines()
        .filter_map(|l| {
            let mut p = l.split('\t');
            let (from, to, flag) = (p.next()?, p.next()?, p.next()?);
            let re = if flag.trim() == "1" { Some(Regex::new(from).ok()?) } else { None };
            Some(Rule { re, from: from.to_string(), to: to.to_string() })
        })
        .collect()
}

fn apply_rules(rules: &[Rule], mut s: String) -> String {
    for r in rules {
        s = match &r.re {
            Some(re) => re.replace_all(&s, NoExpand(&r.to)).into_owned(),
            None => s.replace(&r.from, &r.to),
        };
    }
    s
}

fn en_ipa() -> &'static Vec<Rule> {
    static R: OnceLock<Vec<Rule>> = OnceLock::new();
    R.get_or_init(|| load(include_str!("en_ipa_rules.tsv")))
}

fn ipa_ru() -> &'static Vec<Rule> {
    static R: OnceLock<Vec<Rule>> = OnceLock::new();
    R.get_or_init(|| load(include_str!("ipa_ru_rules.tsv")))
}

/// A piece of letters to IPA (cached: the rules are about two thousand substitutions).
fn ipa_of(piece: &str) -> String {
    static CACHE: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(v) = cache.lock().unwrap().get(piece) {
        return v.clone();
    }
    let v = apply_rules(en_ipa(), piece.to_string());
    cache.lock().unwrap().insert(piece.to_string(), v.clone());
    v
}

/// "RoPE" -> "ro-P-E", "GPU" -> "G-P-U": a new piece at every lower->upper step and between capitals.
fn smart_pieces(word: &str) -> Vec<String> {
    let c: Vec<char> = word.chars().collect();
    let mut pieces: Vec<String> = Vec::new();
    let mut cur = String::new();
    for i in 0..c.len() {
        let ch = c[i];
        if ch == '-' || ch == '\'' && cur.is_empty() {
            if !cur.is_empty() {
                pieces.push(std::mem::take(&mut cur));
            }
            continue;
        }
        if i > 0 && ch.is_ascii_uppercase() && c[i - 1].is_ascii_alphabetic() && !cur.is_empty() {
            // lower->Upper, Upper->Upper (spell the capitals), but "ABc": the last capital starts the word "Bc"
            pieces.push(std::mem::take(&mut cur));
        }
        cur.push(ch);
    }
    if !cur.is_empty() {
        pieces.push(cur);
    }
    // a capital before lowercase letters is the start of a word: it is read as a lowercase letter
    pieces
        .into_iter()
        .map(|p| {
            let n = p.chars().count();
            let mut it = p.chars();
            match (it.next(), it.next()) {
                (Some(a), Some(b)) if n > 1 && a.is_ascii_uppercase() && b.is_ascii_lowercase() => {
                    a.to_ascii_lowercase().to_string() + &p[a.len_utf8()..]
                }
                _ => p,
            }
        })
        .collect()
}

const SUFFIXES: [&str; 18] = [
    "ment", "ness", "tion", "sion", "able", "ible", "less", "ful", "ous", "ive", "ing", "est", "ed", "ly", "er", "or", "es", "s",
];
const MAX_DICT_WORD: usize = 8;

/// The word cut from its end into dictionary words of 4..8 letters and the letters between them.
fn split_from_end(word: &str, known: &HashMap<String, String>) -> Vec<(String, bool)> {
    let w: Vec<char> = word.chars().collect();
    let lower: Vec<char> = word.to_lowercase().chars().collect();
    let mut segs: Vec<(String, bool)> = Vec::new();
    let mut pos = w.len();
    while pos > 0 {
        let mut hit = None;
        for len in (4..=MAX_DICT_WORD.min(pos)).rev() {
            let cand: String = lower[pos - len..pos].iter().collect();
            if known.contains_key(&cand) {
                hit = Some(pos - len);
                break;
            }
        }
        match hit {
            Some(start) => {
                segs.push((w[start..pos].iter().collect(), true));
                pos = start;
            }
            None => {
                pos -= 1;
                match segs.last_mut() {
                    Some((t, false)) => t.insert(0, w[pos]),
                    _ => segs.push((w[pos].to_string(), false)),
                }
            }
        }
    }
    segs.reverse();
    segs
}

/// Russian letters for one word that is not in the dictionary: pieces of its own, suffixes, parts known to the dictionary.
pub fn to_russian(word: &str, known: &HashMap<String, String>) -> String {
    let mut out: Vec<String> = Vec::new();
    for piece in smart_pieces(word) {
        let lower = piece.to_lowercase();
        let one_capital = piece.chars().count() == 1 && piece.chars().all(|c| c.is_ascii_uppercase());
        if let Some(v) = known.get(&lower).filter(|_| !one_capital) {
            out.push(v.clone());
            continue;
        }
        let mut segs: Vec<(String, bool)> = match SUFFIXES.iter().find(|s| lower.ends_with(**s) && lower.len() > s.len()) {
            Some(s) => {
                let stem: String = piece.chars().take(piece.chars().count() - s.len()).collect();
                let mut v = split_from_end(&stem, known);
                v.push((s.to_string(), false));
                v
            }
            None => split_from_end(&piece, known),
        };
        // neighbouring unknown segments are read as one piece: the sounds of the join stay natural
        let mut i = 0;
        let mut said = String::new();
        while i < segs.len() {
            if segs[i].1 {
                said.push_str(known.get(&segs[i].0.to_lowercase()).map(String::as_str).unwrap_or(""));
                i += 1;
                continue;
            }
            let mut letters = String::new();
            while i < segs.len() && !segs[i].1 {
                letters.push_str(&std::mem::take(&mut segs[i].0));
                i += 1;
            }
            said.push_str(&apply_rules(ipa_ru(), ipa_of(&letters)));
        }
        out.push(said);
    }
    // the length mark (an acute accent) and stray signs are not for the voice
    out.join(" ").chars().filter(|c| *c != '\u{301}' && *c != 'ː').collect()
}

/// Reads the rule tables now, so the first unknown word is not delayed.
pub fn warm() {
    let _ = (en_ipa(), ipa_ru());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none() -> HashMap<String, String> {
        HashMap::new()
    }

    #[test]
    fn capitals_are_spelled_by_their_letter_names() {
        let said = to_russian("GPU", &none());
        assert_eq!(said, "джи пи ю", "{said}");
        assert_eq!(to_russian("D", &none()), "ди");
    }

    #[test]
    fn a_plain_word_is_read_by_its_sounds() {
        let said = to_russian("station", &none());
        assert!(!said.is_empty() && !said.chars().any(|c| c.is_ascii_alphabetic()), "{said}");
    }
}
