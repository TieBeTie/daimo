//! The Sec-MS-GEC token the speech service wants in every request: a port of edge-tts 7.3.1 (edge_tts/drm.py).
//!
//! It is SHA-256 of a hidden 57-byte prefix and the request time, with the prefix already folded into the starting
//! state, plus a second digest ("CS64") keyed by the first. All arithmetic is modulo 2^32, as Python's `& mask` is.

use crate::drm_consts::*;

pub const TRUSTED_CLIENT_TOKEN: &str = "6A5AA1D4EAFF4E9FB37E23D68491D6F4";
const WIN_EPOCH: f64 = 11_644_473_600.0;

/// The token for a moment given in Unix seconds. It changes every five minutes.
pub fn sec_ms_gec(unix: f64) -> String {
    let secs = unix + WIN_EPOCH;
    let ticks = (secs - secs % 300.0) as u64 * 10_000_000; // Windows file time, 100 ns
    let data = format!("{ticks}{TRUSTED_CLIENT_TOKEN}");
    let digest = sha256(data.as_bytes());
    let (a, b) = cs64(data.as_bytes(), &digest);
    let mut cs = [0u8; 8];
    cs[..4].copy_from_slice(&a.to_le_bytes());
    cs[4..].copy_from_slice(&b.to_le_bytes());
    format!("{}-{}", hex(&cs), hex(&digest))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

fn small_sigma0(x: u32) -> u32 {
    x.rotate_right(7) ^ x.rotate_right(18) ^ (x >> 3)
}

fn small_sigma1(x: u32) -> u32 {
    x.rotate_right(17) ^ x.rotate_right(19) ^ (x >> 10)
}

fn expand(words: &mut Vec<u32>, first: usize) {
    for i in first..64 {
        let w = small_sigma1(words[i - 2])
            .wrapping_add(words[i - 7])
            .wrapping_add(small_sigma0(words[i - 15]))
            .wrapping_add(words[i - 16]);
        words.push(w);
    }
}

fn rounds(state: [u32; 8], words: &[u32], first: usize, k: &[u32; 64]) -> [u32; 8] {
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
    for i in first..64 {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let t1 = h.wrapping_add(s1).wrapping_add(g ^ (e & (f ^ g))).wrapping_add(k[i]).wrapping_add(words[i]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let t2 = s0.wrapping_add((a & b) | (c & (a | b)));
        (h, g, f, e, d, c, b, a) = (g, f, e, d.wrapping_add(t1), c, b, a, t1.wrapping_add(t2));
    }
    [a, b, c, d, e, f, g, h]
}

fn add(x: [u32; 8], y: [u32; 8]) -> [u32; 8] {
    std::array::from_fn(|i| x[i].wrapping_add(y[i]))
}

/// The state after the first block: the hidden prefix and the first seven bytes of the data.
fn init(head: &[u8]) -> [u32; 8] {
    let mut w = vec![0u32; 14];
    w.push(u32::from_be_bytes([0, head[0], head[1], head[2]]));
    w.push(u32::from_be_bytes([head[3], head[4], head[5], head[6]]));
    for i in 16..30 {
        let mut v = SHA256_SCHEDULE[i - 16];
        if i - 2 >= 14 {
            let s = small_sigma1(w[i - 2]);
            v = v.wrapping_add(if i == 16 { s ^ SIGMA1_ADJUSTMENT } else { s });
        }
        if i - 7 >= 14 {
            v = v.wrapping_add(w[i - 7]);
        }
        if i - 15 >= 14 {
            let s = small_sigma0(w[i - 15]);
            v = v.wrapping_add(if i == 29 { s ^ SIGMA0_ADJUSTMENT } else { s });
        }
        w.push(v);
    }
    w.push(
        small_sigma1(w[28])
            .wrapping_add(w[23])
            .wrapping_add(small_sigma0(w[15]))
            .wrapping_add(w[14])
            .wrapping_add(SHA256_ADJUSTMENT)
            .wrapping_sub(K[14]),
    );
    expand(&mut w, 31);
    let mut k = K;
    k[14] = SHA256_ADJUSTMENT;
    add(SHA256_INITIAL, rounds(SHA256_STATE, &w, 14, &k))
}

fn sha256(data: &[u8]) -> [u8; 32] {
    assert!(data.len() >= 7, "the token data has at least seven bytes");
    let length = 57 + data.len();
    let mut padded = data[7..].to_vec();
    padded.push(0x80);
    padded.resize(padded.len() + (55 - length as i64).rem_euclid(64) as usize, 0);
    padded.extend_from_slice(&((length as u64) * 8).to_be_bytes());
    let mut state = init(&data[..7]);
    for block in padded.chunks_exact(64) {
        let mut w: Vec<u32> = block.chunks_exact(4).map(|c| u32::from_be_bytes([c[0], c[1], c[2], c[3]])).collect();
        expand(&mut w, 16);
        state = add(state, rounds(state, &w, 0, &K));
    }
    let mut out = [0u8; 32];
    for (i, s) in state.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&s.to_be_bytes());
    }
    out
}

fn rol16(x: u32) -> u32 {
    x.rotate_left(16)
}

fn cs64(data: &[u8], digest: &[u8; 32]) -> (u32, u32) {
    let key_a = u32::from_le_bytes(digest[0..4].try_into().unwrap()) | 1;
    let key_b = u32::from_le_bytes(digest[4..8].try_into().unwrap()) | 1;
    let factors = [key_a.wrapping_mul(CS64_FACTOR), key_b.wrapping_mul(CS64_FACTOR)];
    let mut terms: Vec<u32> =
        CS64_COEFFICIENTS.iter().enumerate().map(|(i, (c, _))| c.wrapping_mul(factors[i % 2])).collect();
    let mut offsets: Vec<u32> = CS64_COEFFICIENTS.iter().map(|(_, o)| *o).collect();

    let mut bytes = vec![0u8];
    bytes.extend_from_slice(data);
    bytes.resize(bytes.len().div_ceil(4) * 4, 0);
    let mut words: Vec<u32> = bytes.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
    if words.len() % 2 == 1 {
        words.push(0);
    }
    for (i, &word) in words.iter().enumerate() {
        let even = i % 2 == 0;
        let mut term = word.wrapping_mul(if even { key_a } else { key_b });
        let mut offset = rol16(word).wrapping_mul(if even { 0xEF05_69FB } else { 0xC317_13DB });
        if i == 0 {
            term = term.wrapping_add(CS64_ADJUSTMENT0.wrapping_mul(factors[0]));
            offset = offset.wrapping_add(CS64_ADJUSTMENT1);
        }
        terms.push(term);
        offsets.push(offset);
    }

    let (mut swap_acc, mut swap_last, mut state, mut acc) = (0u32, 0u32, 0u32, 0u32);
    for i in (0..terms.len()).step_by(2) {
        let (x, y) = (terms[i], terms[i + 1]);
        let q = rol16(offsets[i].wrapping_add(x)).wrapping_mul(0x76F5_0F34);
        swap_acc = swap_acc.wrapping_add(rol16(q).wrapping_mul(0xC3EF_EA97).wrapping_add(q));
        let q = rol16(offsets[i + 1].wrapping_add(y)).wrapping_mul(0x1881_CE3C);
        swap_last = rol16(q).wrapping_mul(0x35BD_1EC9).wrapping_add(q);
        swap_acc = swap_acc.wrapping_add(swap_last);

        state = state.wrapping_mul(key_a).wrapping_add(x);
        for m in [0xCF98_B111, 0x8708_5B9F, 0x12CE_B96D, 0x257E_1D83] {
            state = rol16(state).wrapping_mul(m);
        }
        acc = acc.wrapping_add(state);
        let mut t = state.wrapping_mul(key_b).wrapping_add(y);
        t = rol16(t).wrapping_mul(0xA274_16F5);
        t = rol16(t).wrapping_mul(0xD383_96FF);
        state = rol16(rol16(t).wrapping_mul(0x7C93_2B89)).wrapping_mul(0xBFA4_9F69);
        acc = acc.wrapping_add(state);
    }
    (swap_last ^ state, swap_acc ^ acc)
}

#[cfg(test)]
mod tests {
    use super::sec_ms_gec;

    /// Given by edge-tts 7.3.1 itself: `generate_sec_ms_gec_v2(t)`.
    #[test]
    fn the_same_token_as_edge_tts() {
        for (t, want) in [
            (0.0, "52BC7A17B50DFEC9-28C4394775C8751CD2F6859C030C06DB1489ACAB3B3A7651831FC26895177ED6"),
            (1700000000.0, "2CD23A2CA0B2595A-F3C846C370E05F9CC83ACC5F995C5F5D87A4D0F14CE8936A0F902E64099E38A2"),
            (1793040705.79, "123937061AC6C3E5-1A0AAA8A70A7F71A5C9FD47DEC0CB0E6B841C975C01A3D5F56158CA5515D9424"),
            (1800000123.5, "99E54519B490BE5C-E162DB0977FBDCB9B86DD8148BF1BCDC3C0303176CE39852A42B415935C20654"),
            (2000000000.0, "2D62557F1142BC5D-FD9C30C68FF194A5EE6B45FEFC5E2BA1D1239F88A90569AB55CFFFAA7799F40E"),
        ] {
            assert_eq!(sec_ms_gec(t), want, "at {t}");
        }
    }
}
