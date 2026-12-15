//! Where the speech is, from the detector's probability per window: faster-whisper's get_speech_timestamps
//! (faster_whisper/vad.py), the same rules, so that the pauses of the Python tutor stay.

pub const WINDOW: usize = 512;
const SAMPLE_RATE: f64 = 16_000.0;

#[derive(Debug, Clone, Copy)]
pub struct VadOptions {
    pub threshold: f32,
    pub min_speech_ms: f64,
    pub min_silence_ms: f64,
    pub speech_pad_ms: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

/// probs: one per window of 512 samples; len: the samples of the audio.
pub fn speech_spans(probs: &[f32], len: usize, o: &VadOptions) -> Vec<Span> {
    let neg = (o.threshold - 0.15).max(0.01);
    let min_speech = SAMPLE_RATE * o.min_speech_ms / 1000.0;
    let pad = SAMPLE_RATE * o.speech_pad_ms / 1000.0;
    let min_silence = SAMPLE_RATE * o.min_silence_ms / 1000.0;
    let (mut triggered, mut temp_end, mut start) = (false, 0usize, 0usize);
    let mut spans = Vec::new();
    for (i, &p) in probs.iter().enumerate() {
        let at = WINDOW * i;
        if p >= o.threshold && temp_end != 0 {
            temp_end = 0;
        }
        if p >= o.threshold && !triggered {
            triggered = true;
            start = at;
            continue;
        }
        // (max_speech_duration_s is infinite in the tutor's options: a phrase is never split by length here)
        if p < neg && triggered {
            if temp_end == 0 {
                temp_end = at;
            }
            if ((at - temp_end) as f64) < min_silence {
                continue;
            }
            if ((temp_end - start) as f64) > min_speech {
                spans.push(Span { start, end: temp_end });
            }
            temp_end = 0;
            triggered = false;
        }
    }
    if triggered && ((len - start) as f64) > min_speech {
        spans.push(Span { start, end: len });
    }
    let n = spans.len();
    for i in 0..n {
        if i == 0 {
            spans[i].start = (spans[i].start as f64 - pad).max(0.0) as usize;
        }
        if i + 1 < n {
            let silence = spans[i + 1].start - spans[i].end;
            if (silence as f64) < 2.0 * pad {
                spans[i].end += silence / 2;
                spans[i + 1].start = spans[i + 1].start.saturating_sub(silence / 2);
            } else {
                spans[i].end = ((spans[i].end as f64 + pad) as usize).min(len);
                spans[i + 1].start = (spans[i + 1].start as f64 - pad).max(0.0) as usize;
            }
        } else {
            spans[i].end = ((spans[i].end as f64 + pad) as usize).min(len);
        }
    }
    spans
}
