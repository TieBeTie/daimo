use std::sync::LazyLock;

use regex::{Captures, Regex};

/// What the decoder says at one frame: the scores of the tokens, and how many frames to move on (TDT).
pub struct Step {
    pub logits: Vec<f32>,
    pub skip: usize,
}

fn argmax(x: &[f32]) -> usize {
    x.iter().enumerate().fold((0, f32::MIN), |b, (i, &v)| if v > b.1 { (i, v) } else { b }).0
}

/// Greedy TDT decoding over `frames` encoder frames. `step(prev_token, frame)` runs the decoder and joint network for
/// the last emitted token (or blank) and one frame; `commit()` keeps the decoder state of that step, which happens
/// only when a token is emitted. At most `max_per_step` tokens come from one frame.
pub fn tdt_greedy(
    frames: usize,
    blank: usize,
    max_per_step: usize,
    mut step: impl FnMut(usize, usize) -> Step,
    mut commit: impl FnMut(),
) -> Vec<usize> {
    let (mut tokens, mut t, mut emitted) = (Vec::new(), 0, 0);
    while t < frames {
        let s = step(tokens.last().copied().unwrap_or(blank), t);
        let token = argmax(&s.logits);
        if token != blank {
            commit();
            tokens.push(token);
            emitted += 1;
        }
        if s.skip > 0 {
            t += s.skip;
            emitted = 0;
        } else if token == blank || emitted == max_per_step {
            t += 1;
            emitted = 0;
        }
    }
    tokens
}

pub fn argmax_of(x: &[f32]) -> usize {
    argmax(x)
}

/// Tokens to text: "▁" is a space; a space at the start, or before something that is not a word, goes.
pub fn detokenize(pieces: &[&str]) -> String {
    static SPACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A\s|\s\B|(\s)\b").unwrap());
    let joined: String = pieces.iter().map(|p| p.replace('\u{2581}', " ")).collect();
    SPACE.replace_all(&joined, |c: &Captures| if c.get(1).is_some() { " " } else { "" }).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spaces_as_onnx_asr_puts_them() {
        assert_eq!(detokenize(&["▁При", "вет", ",", "▁мир", "!"]), "Привет, мир!");
        // a dash loses its space before it, as in onnx-asr: "\s\B"
        assert_eq!(detokenize(&["▁RMS", "Norm", "▁—", "▁это"]), "RMSNorm— это");
    }

    #[test]
    fn a_frame_gives_tokens_until_blank_or_a_skip() {
        // frame 0: token 5, then token 6 with a skip of 2; frame 2: blank; frame 3: token 7 and skip 1
        let script = [(5, 0), (6, 2), (0, 0), (7, 1)];
        let mut i = 0;
        let mut commits = 0;
        let tokens = tdt_greedy(
            4,
            0,
            10,
            |_, _| {
                let (tok, skip) = script[i];
                i += 1;
                let mut logits = vec![0.0; 8];
                logits[tok] = 1.0;
                Step { logits, skip }
            },
            || commits += 1,
        );
        assert_eq!(tokens, [5, 6, 7]);
        assert_eq!(commits, 3, "the state is kept only when a token comes");
    }

    #[test]
    fn no_more_than_max_tokens_from_one_frame() {
        let tokens = tdt_greedy(
            2,
            0,
            3,
            |_, _| {
                let mut logits = vec![0.0; 4];
                logits[2] = 1.0;
                Step { logits, skip: 0 }
            },
            || {},
        );
        assert_eq!(tokens.len(), 6, "3 a frame, 2 frames");
    }
}
