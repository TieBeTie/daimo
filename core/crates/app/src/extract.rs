//! The text of a lecture PDF, taken from its Markdown extract (vlm_extracts), so that what the formula recognizer
//! read off a circled area can be replaced by the exact formula of that page.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Where the Markdown extract of a PDF lies: in the folder `vlm_extracts` beside the PDF's top folder, as
/// `vlm_extracts/<top>/<top>_<the rest of the path with "/" as "_">.md`.
pub fn extract_of(pdf: &Path) -> Option<PathBuf> {
    let beside = pdf.with_extension("md");
    if std::fs::read_to_string(&beside).is_ok_and(|t| t.contains("\n## Page ")) {
        return Some(beside);
    }
    pdf.ancestors().skip(1).find_map(|root| {
        let extracts = root.join("vlm_extracts");
        if !extracts.is_dir() {
            return None;
        }
        let rest = pdf.strip_prefix(root).ok()?.with_extension("");
        let mut parts: Vec<String> = rest.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
        let top = parts.first()?.clone();
        if parts.len() < 2 {
            return None;
        }
        let name = parts.join("_");
        parts.truncate(1);
        let found = extracts.join(&top).join(format!("{name}.md"));
        found.is_file().then_some(found)
    })
}

/// The `$$ ... $$` formulas of one page of an extract, whose pages start with a line `## Page N`.
pub fn page_formulas(markdown: &str, page: u32) -> Vec<String> {
    let mark = format!("## Page {page}");
    let mut on_page = false;
    let mut inside = false;
    let mut formulas = Vec::new();
    let mut current = String::new();
    for line in markdown.lines() {
        if let Some(n) = line.trim().strip_prefix("## Page ") {
            on_page = n.trim() == mark.trim_start_matches("## Page ");
            inside = false;
            continue;
        }
        if !on_page {
            continue;
        }
        if line.trim() == "$$" {
            if inside {
                formulas.push(current.trim().to_string());
                current.clear();
            }
            inside = !inside;
        } else if inside {
            current.push_str(line);
            current.push('\n');
        } else {
            formulas.extend(inline_formulas(line));
        }
    }
    formulas
}

/// The `$ ... $` formulas inside one line of text. A dollar sign with a space after it opens nothing (a price).
fn inline_formulas(line: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = line;
    while let Some(start) = rest.find('$') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('$') else { break };
        let body = &after[..end];
        if !body.is_empty() && !body.starts_with(' ') && !body.ends_with(' ') {
            found.push(body.to_string());
            rest = &after[end + 1..];
        } else {
            rest = after;
        }
    }
    found
}

/// What a formula is written with, without how it is spaced: no spaces, no `\left`, `\right`, `\,`.
fn plain(latex: &str) -> String {
    latex.replace("\\left", "").replace("\\right", "").replace("\\,", "").chars().filter(|c| !c.is_whitespace()).collect()
}

fn bigrams(s: &str) -> HashMap<(char, char), usize> {
    let chars: Vec<char> = s.chars().collect();
    let mut counts = HashMap::new();
    for w in chars.windows(2) {
        *counts.entry((w[0], w[1])).or_insert(0) += 1;
    }
    counts
}

/// How alike two formulas are, 0 to 1: the share of their pairs of neighbouring symbols that they have in common.
pub fn similarity(a: &str, b: &str) -> f64 {
    let (pa, pb) = (plain(a), plain(b));
    // one symbol has no pairs: it is alike every formula that contains it
    if pa.chars().count() < 2 {
        return if !pa.is_empty() && pb.contains(&pa) { 1.0 } else { 0.0 };
    }
    let (a, b) = (bigrams(&pa), bigrams(&pb));
    let (na, nb): (usize, usize) = (a.values().sum(), b.values().sum());
    if na + nb == 0 {
        return 0.0;
    }
    let common: usize = a.iter().map(|(k, n)| (*n).min(*b.get(k).unwrap_or(&0))).sum();
    let dice = 2.0 * common as f64 / (na + nb) as f64;
    // a circled piece is short against its formula: how much of the piece the formula has counts as well
    let held = common as f64 / na.min(nb).max(1) as f64;
    (dice + held) / 2.0
}

/// config.json, "extract_match": how formulas of an extract are matched to a circled area.
#[derive(Debug, Clone, Copy, serde::Deserialize)]
#[serde(default)]
pub struct Match {
    /// a formula less like the reading than this is never taken
    pub at_least: f64,
    /// how much the place on the page counts against the likeness (1 = as much as the likeness itself)
    pub position: f64,
}

impl Default for Match {
    fn default() -> Self {
        Self { at_least: 0.3, position: 0.5 }
    }
}

/// The formula of the page most like what was recognized. `at` is how far down the page the circled area lies, 0 to
/// 1: the formulas of an extract go from the top down, so among alike formulas the one at that height wins.
pub fn closest<'a>(recognized: &str, formulas: &'a [String], at: Option<f64>, m: &Match) -> Option<&'a str> {
    let n = formulas.len() as f64;
    formulas
        .iter()
        .enumerate()
        .map(|(i, f)| (similarity(recognized, f), i, f))
        .filter(|(s, _, _)| *s >= m.at_least)
        .map(|(s, i, f)| {
            let near = at.map_or(0.0, |at| 1.0 - ((i as f64 + 0.5) / n - at).abs());
            (s + m.position * near, f)
        })
        .max_by(|x, y| x.0.total_cmp(&y.0))
        .map(|(_, f)| f.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LECTURE: &str = "## Page 23\n\n$$\ndY_t = v(Y_t, t)dt\n$$\n\n---\n## Page 24\n\n## b-ODE\n\n$$\ndY_t^{(b)} = -v(Y_t^{(b)}, t-t) dt\n$$\n\n$$\n\\frac{\\partial}{\\partial t} q_t(x) = -\\frac{\\partial}{\\partial x} (q_t(x) (-v(x, t-t)))\n$$\n\n---\n## Page 25\n\n$$\nz\n$$\n";

    #[test]
    fn only_the_formulas_of_the_asked_page_are_taken() {
        let p24 = page_formulas(LECTURE, 24);
        assert_eq!(p24.len(), 2);
        assert!(p24[0].starts_with("dY_t^{(b)}") && p24[1].starts_with("\\frac{\\partial}{\\partial t}"));
        assert_eq!(page_formulas(LECTURE, 25), vec!["z".to_string()]);
        assert!(page_formulas(LECTURE, 99).is_empty());
    }

    #[test]
    fn formulas_inside_a_line_are_taken_too_in_the_order_of_the_page() {
        let md = "## Page 5\n\n$$\nA = 1\n$$\n\n- $dX_t = f(X_t, t) dt$ and text\n- plain line, costs $5 and $7 no\n\n$$\nB = 2\n$$\n";
        let p = page_formulas(md, 5);
        assert_eq!(p[0], "A = 1");
        assert_eq!(p[1], "dX_t = f(X_t, t) dt");
        assert_eq!(p.last().map(String::as_str), Some("B = 2"));
    }

    #[test]
    fn a_short_piece_of_a_long_formula_is_found_in_it() {
        let page = vec![
            "dX_t = f(X_t, t)dt + g(t)dW_t".to_string(),
            "dY_t = \\left(f(Y_t, t) - \\frac{g^2(t)}{2} \\frac{\\partial}{\\partial x} \\log p_t(Y_t)\\right)dt".to_string(),
            "dY_t^{(b)} = \\left(-f(Y_t^{(b)}, t-t) + \\frac{g^2(t-t)}{2} \\frac{\\partial}{\\partial x} \\log p_{t-t}(Y_t^{(b)})\\right)dt".to_string(),
        ];
        let m = Match::default();
        assert_eq!(closest("d Y _ { t } ^ { ( o ) } =", &page, Some(0.5), &m).map(|f| f.as_ptr()), Some(page[2].as_ptr()));
    }

    #[test]
    fn spacing_does_not_matter_and_alike_formulas_score_high() {
        assert_eq!(similarity("a _ { t } + b", "a_{t}+b"), 1.0);
        assert!(similarity("\\frac { 0 } { 2 x }", "\\int e^{-x} dx") < 0.3);
    }

    #[test]
    fn the_garbled_reading_is_replaced_by_the_formula_of_the_page() {
        let p24 = page_formulas(LECTURE, 24);
        let read = "\\frac { \\partial } { \\partial t } q _ { t } ( x ) = - \\frac { \\partial } { \\partial x } ( q _ { t } ( x ) (";
        let m = Match::default();
        assert_eq!(closest(read, &p24, None, &m), Some(p24[1].as_str()));
        assert_eq!(closest("\\sum_{k} w_k", &p24, None, &Match { at_least: 0.5, ..m }), None, "nothing alike: the reading stays");
    }

    #[test]
    fn among_equal_formulas_the_one_at_the_height_of_the_area_wins() {
        let page = vec!["w^T x + b".to_string(), "y = 1".to_string(), "w^T x + b".to_string()];
        let m = Match::default();
        assert_eq!(closest("w ^ T x + b", &page, Some(0.1), &m).map(|f| f.as_ptr()), Some(page[0].as_ptr()));
        assert_eq!(closest("w ^ T x + b", &page, Some(0.9), &m).map(|f| f.as_ptr()), Some(page[2].as_ptr()));
    }

    #[test]
    fn a_lone_symbol_is_found_in_the_formulas_that_have_it_and_the_height_picks_one() {
        let page = vec!["a = b".to_string(), "c + d".to_string(), "e = f".to_string()];
        let m = Match::default();
        assert_eq!(closest("=", &page, Some(0.1), &m).map(|f| f.as_ptr()), Some(page[0].as_ptr()));
        assert_eq!(closest("=", &page, Some(0.9), &m).map(|f| f.as_ptr()), Some(page[2].as_ptr()));
        assert_eq!(closest("*", &page, Some(0.5), &m), None, "a symbol no formula has");
    }

    #[test]
    fn the_match_is_read_from_json_with_defaults() {
        let m: Match = serde_json::from_str(r#"{"position":0.8}"#).unwrap();
        assert_eq!((m.position, m.at_least), (0.8, 0.3));
    }

    #[test]
    fn the_extract_is_found_by_the_name_of_the_pdf() {
        let d = tempfile::tempdir().unwrap();
        let pdf = d.path().join("Higgsfield/VisualGenAI/week2/lecture.pdf");
        let md = d.path().join("Higgsfield/vlm_extracts/VisualGenAI/VisualGenAI_week2_lecture.md");
        std::fs::create_dir_all(md.parent().unwrap()).unwrap();
        std::fs::write(&md, "## Page 1").unwrap();
        assert_eq!(extract_of(&pdf), Some(md));
        assert_eq!(extract_of(&d.path().join("Higgsfield/VisualGenAI/week2/other.pdf")), None);
    }
}
