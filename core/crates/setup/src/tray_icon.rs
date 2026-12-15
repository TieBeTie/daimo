//! The tutor's own icon while the installer works: the same ring and core the tutor draws by the clock (app/tray.rs:
//! a ring of width 8 and a core of radius 14 on a 64 canvas), with the core flowing from blue to blue as the files
//! come, and green when the installation is done. Pure: the phase of the flow in, RGBA out.

/// The size of the icon by the clock.
pub const SIZE: usize = 32;

// on the 64 canvas of app/tray.rs
const CANVAS: f32 = 64.0;
const OUTER: f32 = 30.0;
const RING_W: f32 = 8.0;
const CORE_R: f32 = 14.0;

const RING: [u8; 3] = [0x94, 0xA3, 0xB8]; // the ring of the tutor while something loads
const BLUE_DEEP: [u8; 3] = [0x25, 0x63, 0xEB];
const BLUE_LIGHT: [u8; 3] = [0x7D, 0xB8, 0xFF];
const GREEN: [u8; 3] = [0x22, 0xC5, 0x5E]; // the green of the tutor's icon

fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t.clamp(0.0, 1.0)).round() as u8;
    [m(a[0], b[0]), m(a[1], b[1]), m(a[2], b[2])]
}

/// The coverage of a pixel by a shape whose edge is at distance `edge` (positive inside): a soft edge of one pixel.
fn cover(edge: f32) -> f32 {
    (edge + 0.5).clamp(0.0, 1.0)
}

/// RGBA of `size`×`size`, row by row from the top. `phase` (in turns) moves the flow of blue across the core, so a
/// timer that advances it makes the core shimmer; `done` paints the core green.
pub fn draw(size: usize, phase: f32, done: bool) -> Vec<u8> {
    let mut px = vec![0u8; size * size * 4];
    let k = size as f32 / CANVAS; // canvas units to pixels
    let c = size as f32 / 2.0;
    let (ring_mid, ring_half, core) = ((OUTER - RING_W / 2.0) * k, RING_W / 2.0 * k, CORE_R * k);
    for y in 0..size {
        for x in 0..size {
            let (dx, dy) = (x as f32 + 0.5 - c, y as f32 + 0.5 - c);
            let d = (dx * dx + dy * dy).sqrt();
            let ring = cover(ring_half - (d - ring_mid).abs());
            let inner = cover(core - d);
            // the flow: a wave of light blue that travels across the core along its diagonal
            let along = (dx + dy) / (2.0 * core.max(1.0));
            let wave = 0.5 + 0.5 * (std::f32::consts::TAU * (along * 0.5 - phase)).sin();
            let core_rgb = if done { GREEN } else { mix(BLUE_DEEP, BLUE_LIGHT, wave) };
            let (rgb, a) = if inner > 0.0 { (core_rgb, inner) } else { (RING, ring) };
            if a <= 0.0 {
                continue;
            }
            let i = (y * size + x) * 4;
            px[i..i + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], (a * 255.0) as u8]);
        }
    }
    px
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(px: &[u8], size: usize, x: usize, y: usize) -> [u8; 4] {
        let i = (y * size + x) * 4;
        [px[i], px[i + 1], px[i + 2], px[i + 3]]
    }

    #[test]
    fn the_ring_of_the_tutor_stays_and_the_core_is_blue_while_loading() {
        let px = draw(SIZE, 0.0, false);
        let core = at(&px, SIZE, SIZE / 2, SIZE / 2);
        assert!(core[2] > 0xC0 && core[0] < 0x90 && core[3] == 255, "a blue core: {core:?}");
        let ring = at(&px, SIZE, SIZE / 2, 2);
        assert_eq!(&ring[..3], &RING, "the ring at the top");
        assert_eq!(at(&px, SIZE, 0, 0)[3], 0, "the corners stay clear");
    }

    #[test]
    fn the_blue_flows_as_the_phase_moves_and_turns_green_when_done() {
        let (a, b) = (draw(SIZE, 0.0, false), draw(SIZE, 0.25, false));
        assert_ne!(at(&a, SIZE, SIZE / 2, SIZE / 2), at(&b, SIZE, SIZE / 2, SIZE / 2), "the same pixel, another blue");
        assert_eq!(&at(&draw(SIZE, 0.0, true), SIZE, SIZE / 2, SIZE / 2)[..3], &GREEN);
    }
}
