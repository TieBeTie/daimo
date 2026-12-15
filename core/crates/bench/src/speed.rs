//! The speed gate: each version of Daimo is timed on the same cases, its samples kept in
//! voice/bench/speed/<version>.json with the commit they were taken at, and compared with the version before it. A case
//! fails when it is slower by the one-sided Mann–Whitney test at `alpha` and its median grew by more than
//! `min_change`; then the run is repeated to confirm it, and `git bisect` between the two commits finds the change.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// voice/bench/configs/<name>.json of kind "speed", checked strictly.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpeedCfg {
    pub kind: String,
    /// rounds of every case, the cases taking turns, so that a drift of the machine falls on all of them; a round
    /// gives one value, its median, and two versions are compared over these values
    pub rounds: usize,
    /// timed samples of a case in a round, after `warmup` untimed runs
    pub repeats: usize,
    pub warmup: usize,
    /// the shortest sample, s: a case faster than that is run several times per sample, so the clock's grain and
    /// the cost of reading it stay small beside it
    pub min_sample_s: f64,
    /// the false alarm rate of the test for "slower"
    pub alpha: f64,
    /// the smallest growth of the median that counts, as a share (0.05 = 5 %)
    pub min_change: f64,
    /// folder of the results under voice/
    pub results: String,
    /// the cases to run, by name; a case not built in is an error
    pub cases: Vec<String>,
}

impl SpeedCfg {
    pub fn parse(text: &str) -> Result<Self, String> {
        let c: SpeedCfg = serde_json::from_str(text).map_err(|e| format!("speed config: {e}"))?;
        if c.kind != "speed" {
            return Err(format!("speed config: kind is \"{}\", not \"speed\"", c.kind));
        }
        if !(c.alpha > 0.0 && c.alpha < 1.0) {
            return Err(format!("speed config: alpha {} is not between 0 and 1", c.alpha));
        }
        if c.repeats < 2 {
            return Err("speed config: repeats must be 2 or more, one sample has no spread".into());
        }
        if c.min_change < 0.0 {
            return Err("speed config: min_change below 0".into());
        }
        if c.min_sample_s <= 0.0 {
            return Err("speed config: min_sample_s must be above 0".into());
        }
        // the smallest p two fully separated sets of rounds can give must be under alpha, or nothing ever fails
        let low: Vec<f64> = (0..c.rounds).map(|i| i as f64).collect();
        let high: Vec<f64> = (0..c.rounds).map(|i| (c.rounds + i) as f64).collect();
        if c.rounds < 2 || p_larger(&low, &high) >= c.alpha {
            return Err(format!("speed config: {} rounds against as many can never reach alpha {}", c.rounds, c.alpha));
        }
        Ok(c)
    }
}

/// The samples of one version, seconds per run of each case.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub version: String,
    pub commit: String,
    pub cases: BTreeMap<String, Vec<f64>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Slower,
    Faster,
    Same,
}

/// One case of two versions side by side.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub case: String,
    pub before_s: f64,
    pub now_s: f64,
    /// now / before of the medians
    pub ratio: f64,
    /// the p-value of "now is slower" and of "now is faster"
    pub p_slower: f64,
    pub p_faster: f64,
    pub change: Change,
}

/// The one-sided p-value that the samples of `b` tend to be larger than those of `a` (Mann–Whitney U, the normal
/// approximation with the correction for ties and for continuity).
pub fn p_larger(a: &[f64], b: &[f64]) -> f64 {
    let (n1, n2) = (a.len() as f64, b.len() as f64);
    if a.is_empty() || b.is_empty() {
        return 0.5;
    }
    // ranks of the pooled samples, ties sharing their mean rank
    let mut all: Vec<(f64, bool)> = a.iter().map(|&x| (x, false)).chain(b.iter().map(|&x| (x, true))).collect();
    all.sort_by(|x, y| x.0.total_cmp(&y.0));
    let (mut rank_b, mut ties, mut i) = (0.0, 0.0, 0);
    while i < all.len() {
        let j = (i..all.len()).find(|&j| all[j].0 != all[i].0).unwrap_or(all.len());
        let mean_rank = (i + j + 1) as f64 / 2.0; // ranks i+1 ..= j
        let t = (j - i) as f64;
        ties += t * t * t - t;
        rank_b += all[i..j].iter().filter(|x| x.1).count() as f64 * mean_rank;
        i = j;
    }
    let u = rank_b - n2 * (n2 + 1.0) / 2.0;
    let n = n1 + n2;
    let var = n1 * n2 / 12.0 * ((n + 1.0) - ties / (n * (n - 1.0)));
    if var <= 0.0 {
        return 0.5;
    }
    let mu = n1 * n2 / 2.0;
    let d = u - mu;
    // continuity: half a step toward the mean
    let z = (d - 0.5 * d.signum()) / var.sqrt();
    0.5 * erfc(z / std::f64::consts::SQRT_2)
}

/// The complementary error function (W. J. Cody's rational approximation as in Numerical Recipes erfcc, error under
/// 1.2e-7: far below any alpha a gate uses).
fn erfc(x: f64) -> f64 {
    let z = x.abs();
    let t = 1.0 / (1.0 + 0.5 * z);
    let r = t * (-z * z - 1.26551223
        + t * (1.00002368 + t * (0.37409196 + t * (0.09678418 + t * (-0.18628806
        + t * (0.27886807 + t * (-1.13520398 + t * (1.48851587 + t * (-0.82215223 + t * 0.17087277)))))))))
        .exp();
    if x >= 0.0 { r } else { 2.0 - r }
}

/// The cases both runs have, compared.
pub fn compare(before: &Run, now: &Run, cfg: &SpeedCfg) -> Vec<Row> {
    now.cases
        .iter()
        .filter_map(|(case, b)| before.cases.get(case).map(|a| (case, a, b)))
        .map(|(case, a, b)| {
            let (before_s, now_s) = (median(a), median(b));
            let ratio = now_s / before_s;
            let (p_slower, p_faster) = (p_larger(a, b), p_larger(b, a));
            let change = if p_slower < cfg.alpha && ratio > 1.0 + cfg.min_change {
                Change::Slower
            } else if p_faster < cfg.alpha && ratio < 1.0 - cfg.min_change {
                Change::Faster
            } else {
                Change::Same
            };
            Row { case: case.clone(), before_s, now_s, ratio, p_slower, p_faster, change }
        })
        .collect()
}

/// The run of the newest version older than `version` in `dir`. Versions compare as numbers: 0.1.10 is after 0.1.9.
pub fn previous(dir: &Path, version: &str) -> Option<PathBuf> {
    let key = |v: &str| v.split('.').map(|p| p.parse::<u64>().ok()).collect::<Option<Vec<u64>>>();
    let now = key(version)?;
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter_map(|p| {
            let k = key(p.file_name()?.to_str()?.strip_suffix(".json")?)?;
            (k < now).then_some((k, p))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, p)| p)
}

/// The comparison as a Markdown table, milliseconds.
pub fn table(before: &Run, now: &Run, rows: &[Row]) -> String {
    let mut t = format!("| case | {}, ms | {}, ms | ratio | p slower | verdict |\n|---|---|---|---|---|---|\n", before.version, now.version);
    for r in rows {
        let verdict = match r.change {
            Change::Slower => "slower",
            Change::Faster => "faster",
            Change::Same => "same",
        };
        t += &format!("| {} | {:.3} | {:.3} | {:.2} | {:.4} | {verdict} |\n", r.case, r.before_s * 1e3, r.now_s * 1e3, r.ratio, r.p_slower);
    }
    t
}

/// The command that finds the commit which slowed `case` down: git bisect between the two runs' commits, each step
/// timing that case in turns with the build of the version before (`before_exe`), on the same machine at the same time.
pub fn bisect_line(before: &Run, now: &Run, case: &str, config: &str, before_exe: &str) -> String {
    format!(
        "git bisect start {} {} && git bisect run cargo run --release -p bench --bin daimo-bench -- {config} --case {case} --ab {before_exe} --no-save",
        now.commit, before.commit
    )
}

/// The order of the work: every case once per round, round after round.
pub fn schedule(cases: &[String], rounds: usize) -> Vec<(usize, String)> {
    (0..rounds).flat_map(|r| cases.iter().map(move |c| (r, c.clone()))).collect()
}

/// Rounds of two builds taken in turns A B B A A B B A ..., so that a drift of the machine in either direction falls
/// on both alike; the values of the first build, then of the second.
pub fn ab<A, B>(rounds: usize, mut before: A, mut now: B) -> Result<(Vec<f64>, Vec<f64>), String>
where
    A: FnMut() -> Result<f64, String>,
    B: FnMut() -> Result<f64, String>,
{
    let (mut a, mut b) = (Vec::with_capacity(rounds), Vec::with_capacity(rounds));
    for r in 0..rounds {
        if r % 2 == 0 {
            a.push(before()?);
            b.push(now()?);
        } else {
            b.push(now()?);
            a.push(before()?);
        }
    }
    Ok((a, b))
}

pub fn median(v: &[f64]) -> f64 {
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    let n = s.len();
    if n == 0 {
        f64::NAN
    } else if n % 2 == 1 {
        s[n / 2]
    } else {
        (s[n / 2 - 1] + s[n / 2]) / 2.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> SpeedCfg {
        SpeedCfg::parse(r#"{"kind": "speed", "rounds": 7, "repeats": 30, "warmup": 3, "min_sample_s": 0.001, "alpha": 0.01, "min_change": 0.05,
                            "results": "bench/speed", "cases": ["chunker"]}"#)
            .unwrap()
    }

    fn run(version: &str, samples: Vec<f64>) -> Run {
        Run { version: version.into(), commit: "abc".into(), cases: [("chunker".to_string(), samples)].into_iter().collect() }
    }

    #[test]
    fn the_config_is_strict() {
        assert_eq!((cfg().rounds, cfg().repeats), (7, 30));
        let with = |key: &str, value: &str| {
            let mut v: serde_json::Value = serde_json::from_str(r#"{"kind": "speed", "rounds": 7, "repeats": 30, "warmup": 3, "min_sample_s": 0.001,
                "alpha": 0.01, "min_change": 0.05, "results": "r", "cases": []}"#).unwrap();
            v[key] = serde_json::from_str(value).unwrap();
            SpeedCfg::parse(&v.to_string())
        };
        assert!(SpeedCfg::parse(r#"{"kind": "speed", "repeats": 30}"#).is_err(), "a missing key");
        assert!(with("seed", "1").unwrap_err().contains("seed"));
        assert!(with("kind", "\"wer\"").unwrap_err().contains("kind"));
        assert!(with("alpha", "1.5").unwrap_err().contains("alpha"));
        assert!(with("repeats", "0").unwrap_err().contains("repeats"));
        assert!(with("min_sample_s", "0").unwrap_err().contains("min_sample_s"));
        assert!(with("rounds", "2").unwrap_err().contains("rounds"), "2 against 2 can never reach alpha 0.01");
    }

    #[test]
    fn samples_all_above_the_others_have_a_small_p() {
        let a = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
        let b = [9.0, 10.0, 11.0, 12.0, 13.0, 14.0, 15.0, 16.0];
        assert!(p_larger(&a, &b) < 0.001, "{}", p_larger(&a, &b));
        assert!(p_larger(&b, &a) > 0.999);
    }

    #[test]
    fn the_same_samples_have_a_p_of_one_half() {
        let a = [1.0, 2.0, 3.0, 4.0, 5.0];
        assert!((p_larger(&a, &a) - 0.5).abs() < 0.1, "{}", p_larger(&a, &a));
        let ties = [2.0; 6];
        assert!((p_larger(&ties, &ties) - 0.5).abs() < 1e-9, "all tied: no evidence either way");
    }

    #[test]
    fn a_clear_slowdown_fails_and_a_clear_speedup_is_reported() {
        let before: Vec<f64> = (0..30).map(|i| 1.0 + 0.001 * i as f64).collect();
        let slower: Vec<f64> = before.iter().map(|x| x * 1.3).collect();
        let faster: Vec<f64> = before.iter().map(|x| x * 0.7).collect();
        let r = &compare(&run("0.1.44", before.clone()), &run("0.1.45", slower), &cfg())[0];
        assert_eq!(r.change, Change::Slower);
        assert!((r.ratio - 1.3).abs() < 1e-9);
        let r = &compare(&run("0.1.44", before), &run("0.1.45", faster), &cfg())[0];
        assert_eq!(r.change, Change::Faster);
    }

    #[test]
    fn a_significant_but_tiny_slowdown_is_noise() {
        let before: Vec<f64> = (0..30).map(|i| 1.0 + 0.0001 * i as f64).collect();
        let slower: Vec<f64> = before.iter().map(|x| x * 1.02).collect(); // 2 %, under min_change 5 %
        let r = &compare(&run("a", before), &run("b", slower), &cfg())[0];
        assert!(r.p_slower < 0.01, "the test sees it");
        assert_eq!(r.change, Change::Same, "but it is under min_change");
    }

    #[test]
    fn a_case_only_one_run_has_is_left_out() {
        let mut now = run("b", vec![1.0; 5]);
        now.cases.insert("new case".into(), vec![1.0; 5]);
        assert_eq!(compare(&run("a", vec![1.0; 5]), &now, &cfg()).len(), 1);
    }

    #[test]
    fn the_cases_take_turns_round_after_round() {
        let cases = vec!["a".to_string(), "b".to_string()];
        assert_eq!(schedule(&cases, 2), vec![(0, "a".into()), (0, "b".into()), (1, "a".into()), (1, "b".into())]);
    }

    #[test]
    fn two_builds_take_turns_abba_so_a_drift_falls_on_both() {
        let order = std::cell::RefCell::new(String::new());
        let (a, b) = ab(4, || { order.borrow_mut().push('A'); Ok(1.0) }, || { order.borrow_mut().push('B'); Ok(2.0) }).unwrap();
        assert_eq!(order.into_inner(), "ABBAABBA");
        assert_eq!((a, b), (vec![1.0; 4], vec![2.0; 4]));
    }

    #[test]
    fn a_drift_that_slows_the_machine_does_not_fail_the_same_build() {
        // the machine gets slower by 1 % every round: the same build must not look slower against itself
        let t = std::cell::Cell::new(1.0);
        let tick = || { let v = t.get(); t.set(v * 1.01); Ok(v) };
        let (a, b) = ab(8, tick, tick).unwrap();
        let p = p_larger(&a, &b);
        assert!(p > 0.01, "p {p}: the drift is shared");
    }

    #[test]
    fn a_failed_round_stops_the_comparison() {
        assert_eq!(ab(3, || Ok(1.0), || Err("crashed".into())), Err("crashed".into()));
    }

    #[test]
    fn the_table_shows_both_medians_the_ratio_and_the_verdict() {
        let rows = vec![Row { case: "reply".into(), before_s: 0.002, now_s: 0.003, ratio: 1.5, p_slower: 0.0001, p_faster: 0.9999, change: Change::Slower }];
        let t = table(&run("0.1.44", vec![]), &run("0.1.45", vec![]), &rows);
        assert!(t.contains("| case | 0.1.44, ms | 0.1.45, ms | ratio | p slower | verdict |"), "{t}");
        assert!(t.contains("| reply | 2.000 | 3.000 | 1.50 | 0.0001 | slower |"), "{t}");
    }

    #[test]
    fn the_bisect_line_runs_the_slow_case_between_the_two_commits() {
        let mut before = run("0.1.44", vec![]);
        before.commit = "aaa111".into();
        let mut now = run("0.1.45", vec![]);
        now.commit = "bbb222".into();
        let l = bisect_line(&before, &now, "vad", "voice/bench/configs/speed.json", "D:/b/aaa111/daimo-bench.exe");
        assert_eq!(l, "git bisect start bbb222 aaa111 && git bisect run cargo run --release -p bench --bin daimo-bench -- \
voice/bench/configs/speed.json --case vad --ab D:/b/aaa111/daimo-bench.exe --no-save");
    }

    #[test]
    fn the_previous_version_is_found_by_number() {
        let d = std::env::temp_dir().join(format!("speed-prev-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        for v in ["0.1.9", "0.1.10", "0.1.44", "0.1.45", "notes"] {
            std::fs::write(d.join(format!("{v}.json")), "{}").unwrap();
        }
        assert_eq!(previous(&d, "0.1.45").unwrap().file_name().unwrap(), "0.1.44.json");
        assert_eq!(previous(&d, "0.1.11").unwrap().file_name().unwrap(), "0.1.10.json", "0.1.10 is after 0.1.9");
        assert_eq!(previous(&d, "0.1.9"), None, "the first version has nothing to compare with");
        let _ = std::fs::remove_dir_all(&d);
    }
}
