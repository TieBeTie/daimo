//! English words inside Russian text, written the Russian way before the local voices read them
//! (they skip or spell Latin letters). A dictionary of terms first, then letter rules for any other word.
use std::collections::HashMap;
use std::sync::OnceLock;

fn terms() -> &'static HashMap<String, String> {
    static TERMS: OnceLock<HashMap<String, String>> = OnceLock::new();
    TERMS.get_or_init(|| {
        // the big dictionary (eng-to-ru-transcriber, MIT, made by voice/local_tts/gen_terms_big.py) first, our own terms over it
        let mut m = HashMap::with_capacity(120_000);
        // the big dictionary writes some English "e" as Russian "е" (soft); in English words it is "э"
        for l in include_str!("terms_big.tsv").lines() {
            if l.trim().is_empty() || l.starts_with('#') {
                continue;
            }
            if let Some((k, v)) = l.split_once('=') {
                m.insert(k.trim().to_lowercase(), v.trim().replace('е', "э"));
            }
        }
        m
    })
}

/// The few exceptions to the letter rule for capitals (terms_own.tsv).
fn own() -> &'static HashMap<String, String> {
    static OWN: OnceLock<HashMap<String, String>> = OnceLock::new();
    OWN.get_or_init(|| {
        let mut m = HashMap::new();
        for l in include_str!("terms_own.tsv").lines() {
            if l.trim().is_empty() || l.starts_with('#') {
                continue;
            }
            if let Some((k, v)) = l.split_once('=') {
                m.insert(k.trim().to_lowercase(), v.trim().to_string());
            }
        }
        m
    })
}

/// Loads the dictionary now (about a tenth of a second), so the first sentence is not delayed.
pub fn warm() {
    let _ = terms();
    crate::phonetic::warm();
}

/// Up to three digits as words; `fem` for the thousands ("одна тысяча", "две тысячи").
fn triple(n: u32, fem: bool, out: &mut Vec<String>) {
    const H: [&str; 10] = ["", "сто", "двести", "триста", "четыреста", "пятьсот", "шестьсот", "семьсот", "восемьсот", "девятьсот"];
    const T: [&str; 10] = ["", "", "двадцать", "тридцать", "сорок", "пятьдесят", "шестьдесят", "семьдесят", "восемьдесят", "девяносто"];
    const TEEN: [&str; 10] = [
        "десять", "одиннадцать", "двенадцать", "тринадцать", "четырнадцать", "пятнадцать", "шестнадцать", "семнадцать", "восемнадцать",
        "девятнадцать",
    ];
    const U: [&str; 10] = ["", "один", "два", "три", "четыре", "пять", "шесть", "семь", "восемь", "девять"];
    let (h, t, u) = ((n / 100) as usize, ((n / 10) % 10) as usize, (n % 10) as usize);
    if h > 0 {
        out.push(H[h].into());
    }
    if t == 1 {
        out.push(TEEN[u].into());
        return;
    }
    if t > 1 {
        out.push(T[t].into());
    }
    if u > 0 {
        out.push(match (fem, u) {
            (true, 1) => "одна",
            (true, 2) => "две",
            _ => U[u],
        }
        .into());
    }
}

fn plural<'a>(n: u32, one: &'a str, few: &'a str, many: &'a str) -> &'a str {
    match (n % 100, n % 10) {
        (11..=14, _) => many,
        (_, 1) => one,
        (_, 2..=4) => few,
        _ => many,
    }
}

/// A whole number written in digits, said in words (nominative); very long ones digit by digit.
fn number_words(digits: &str) -> String {
    let n: u64 = match digits.parse() {
        // a number with a leading zero (007, 0123) is a code: said digit by digit
        Ok(n) if digits.len() <= 9 && !(digits.len() > 1 && digits.starts_with('0')) => n,
        _ => {
            return digits.chars().map(|c| number_words(&c.to_string())).collect::<Vec<_>>().join(" ");
        }
    };
    if n == 0 {
        return "ноль".into();
    }
    let mut w: Vec<String> = Vec::new();
    let (m, th, rest) = ((n / 1_000_000) as u32, ((n / 1000) % 1000) as u32, (n % 1000) as u32);
    if m > 0 {
        triple(m, false, &mut w);
        w.push(plural(m, "миллион", "миллиона", "миллионов").into());
    }
    if th > 0 {
        triple(th, true, &mut w);
        w.push(plural(th, "тысяча", "тысячи", "тысяч").into());
    }
    if rest > 0 {
        triple(rest, false, &mut w);
    }
    w.join(" ")
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '\''
}

/// The text with every English word or term written the Russian way; everything else stays as it was.
pub fn apply(text: &str) -> String {
    // split into words (ASCII letters and digits) and the rest
    let mut parts: Vec<(bool, String)> = Vec::new();
    for c in text.chars() {
        let word = is_word(c);
        match parts.last_mut() {
            Some((w, s)) if *w == word => s.push(c),
            _ => parts.push((word, c.to_string())),
        }
    }
    let t = terms();
    let mut out = String::with_capacity(text.len() + 16);
    let mut i = 0;
    while i < parts.len() {
        let (word, s) = &parts[i];
        if !*word {
            out.push_str(s);
            i += 1;
            continue;
        }
        if !s.chars().any(|c| c.is_ascii_alphabetic()) {
            // a number: the voice does not always read digits. "1 000 001" is one number (groups of three after a space)
            let mut num = s.clone();
            let mut j = i + 1;
            while s.len() <= 3
                && j + 1 < parts.len()
                && parts[j].1 == " "
                && parts[j + 1].0
                && parts[j + 1].1.len() == 3
                && parts[j + 1].1.chars().all(|c| c.is_ascii_digit())
            {
                num.push_str(&parts[j + 1].1);
                j += 2;
            }
            let is_digits = |k: usize| k < parts.len() && parts[k].0 && parts[k].1.chars().all(|c| c.is_ascii_digit());
            // a decimal fraction "3.5" / "3,5"; "1.2.3" is a version, said with "точка"
            if j + 1 < parts.len() && (parts[j].1 == "." || parts[j].1 == ",") && is_digits(j + 1) {
                let version = j + 2 < parts.len() && parts[j + 2].1 == "." && is_digits(j + 3);
                if version {
                    let mut k = j;
                    out.push_str(&number_words(&num));
                    while k + 1 < parts.len() && parts[k].1 == "." && is_digits(k + 1) {
                        out.push_str(" точка ");
                        out.push_str(&number_words(&parts[k + 1].1));
                        k += 2;
                    }
                    i = k;
                    continue;
                }
                let frac = &parts[j + 1].1;
                if frac.len() <= 3 && num.len() <= 3 {
                    let whole: u32 = num.parse().unwrap_or(0);
                    let mut w = Vec::new();
                    triple(whole, true, &mut w);
                    if whole == 0 {
                        w.push("ноль".into());
                    }
                    w.push(plural(whole, "целая", "целых", "целых").into());
                    let f: u32 = frac.parse().unwrap_or(0);
                    triple(f, true, &mut w);
                    if f == 0 {
                        w.push("ноль".into());
                    }
                    let (one, many) = match frac.len() {
                        1 => ("десятая", "десятых"),
                        2 => ("сотая", "сотых"),
                        _ => ("тысячная", "тысячных"),
                    };
                    w.push(plural(f, one, many, many).into());
                    out.push_str(&w.join(" "));
                    i = j + 2;
                    if i < parts.len() && parts[i].1.starts_with('%') {
                        out.push_str(" процента");
                        out.push_str(&parts[i].1[1..]);
                        i += 1;
                    }
                    continue;
                }
            }
            // a time "10:30"
            if j + 1 < parts.len() && parts[j].1 == ":" && is_digits(j + 1) && num.len() <= 2 && parts[j + 1].1.len() == 2 {
                out.push_str(&number_words(&num));
                out.push(' ');
                out.push_str(&number_words(&parts[j + 1].1));
                i = j + 2;
                continue;
            }
            out.push_str(&number_words(&num));
            i = j;
            // a percent: "25%"
            if i < parts.len() && parts[i].1.starts_with('%') {
                let n: u32 = num.parse().unwrap_or(0);
                out.push(' ');
                out.push_str(plural(n, "процент", "процента", "процентов"));
                out.push_str(&parts[i].1[1..]);
                i += 1;
            }
            continue;
        }
        // a term of up to three words separated by single spaces
        let mut done = false;
        for n in (2..=3).rev() {
            let end = i + 2 * (n - 1);
            if end < parts.len() && (i..=end).all(|k| (k - i) % 2 == 1 && parts[k].1 == " " || (k - i) % 2 == 0 && parts[k].0) {
                let key = (i..=end).map(|k| parts[k].1.to_lowercase()).collect::<String>();
                if let Some(v) = t.get(&key) {
                    out.push_str(v);
                    i = end + 1;
                    done = true;
                    break;
                }
            }
        }
        if done {
            continue;
        }
        // the rule: an abbreviation in capitals (ODE, SDE, GPU) is spelled by letters; the exceptions are said by sound
        if let Some(v) = own().get(&s.to_lowercase()) {
            out.push_str(v);
            i += 1;
            continue;
        }
        if (2..=4).contains(&s.len()) && s.chars().all(|c| c.is_ascii_uppercase()) {
            let spelled: Vec<String> = s.chars().map(|c| crate::phonetic::to_russian(&c.to_string(), t)).collect();
            out.push_str(&spelled.join(" "));
            i += 1;
            continue;
        }
        match t.get(&s.to_lowercase()) {
            Some(v) => out.push_str(v),
            None => {
                // letters and digits inside one token (FP8, mp3): each letter run on its own
                let mut run = String::new();
                let mut digits = String::new();
                let mut after_digit = false;
                let flush_digits = |out: &mut String, digits: &mut String| {
                    if !digits.is_empty() {
                        if !out.is_empty() && !out.ends_with(' ') {
                            out.push(' ');
                        }
                        out.push_str(&number_words(digits));
                        digits.clear();
                    }
                };
                for c in s.chars().chain(std::iter::once('\0')) {
                    if c.is_ascii_alphabetic() || c == '\'' {
                        if !digits.is_empty() {
                            flush_digits(&mut out, &mut digits);
                            after_digit = true;
                        }
                        run.push(c);
                        continue;
                    }
                    if !run.is_empty() {
                        if after_digit || (!out.is_empty() && !out.ends_with(' ')) {
                            out.push(' ');
                        }
                        if after_digit && run.len() == 1 {
                            // the rule: one letter after a number is a unit or a dimension (3D, 5G, 4K): said by its letter name
                            out.push_str(&crate::phonetic::to_russian(&run.to_uppercase(), t));
                        } else {
                            match t.get(&run.to_lowercase()) {
                                Some(v) => out.push_str(v),
                                None => out.push_str(&crate::phonetic::to_russian(&run, t)),
                            }
                        }
                        run.clear();
                        after_digit = false;
                    }
                    if c.is_ascii_digit() {
                        digits.push(c);
                    } else {
                        flush_digits(&mut out, &mut digits);
                    }
                }
            }
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terms_come_from_the_dictionary_in_any_case() {
        let said = apply("Нужен prompt и GPU.");
        assert!(said.starts_with("Нужен ") && !said.chars().any(|c| c.is_ascii_alphabetic()), "{said}");
    }

    #[test]
    fn an_unknown_word_goes_through_the_pronunciation_rules() {
        let said = apply("xyzzy");
        assert!(!said.is_empty() && !said.chars().any(|c| c.is_ascii_alphabetic()), "{said}");
    }

    #[test]
    fn the_big_dictionary_knows_ordinary_words() {
        assert_eq!(apply("hello data"), "халоу дэта");
        assert!(terms().len() > 100_000);
    }

    #[test]
    fn a_single_capital_is_spelled_and_digits_keep_their_place() {
        let said = apply("3D и 2d");
        assert_eq!(said.split_whitespace().collect::<Vec<_>>().join(" "), "три ди и два ди");
        let said = apply("5d и 4K и 5G");
        assert_eq!(said.split_whitespace().collect::<Vec<_>>().join(" "), "пять ди и четыре кэй и пять джи");
    }

    #[test]
    fn russian_text_stays_and_numbers_are_said_in_words() {
        assert_eq!(apply("Раз, два 3 и 25 кадров."), "Раз, два три и двадцать пять кадров.");
        assert_eq!(number_words("2026"), "две тысячи двадцать шесть");
        assert_eq!(number_words("1001"), "одна тысяча один");
        assert_eq!(number_words("0"), "ноль");
        assert_eq!(number_words("007"), "ноль ноль семь");
        assert_eq!(apply("1 000 001 кадр"), "один миллион один кадр");
    }

    #[test]
    fn decimals_percents_and_times() {
        assert_eq!(apply("3.5 раза"), "три целых пять десятых раза");
        assert_eq!(apply("1,25 м"), "одна целая двадцать пять сотых м");
        assert_eq!(apply("21%"), "двадцать один процент");
        assert_eq!(apply("5% и 12%."), "пять процентов и двенадцать процентов.");
        assert_eq!(apply("в 10:30"), "в десять тридцать");
        assert_eq!(apply("версия 1.2.3"), "версия один точка два точка три");
        assert_eq!(apply("Раз. 5. Два"), "Раз. пять. Два");
    }

    #[test]
    fn a_word_with_a_digit_keeps_the_digit_apart() {
        let said = apply("FP8 и mp3 файл");
        assert!(!said.chars().any(|c| c.is_ascii_alphabetic()) && said.contains("восемь") && said.contains("три"), "{said}");
    }
}
