use std::collections::{BTreeMap, BTreeSet};
pub const RATE: i64 = 48000;
pub const TICKS: i64 = 10_000_000;
pub fn bitrate(w: u32, h: u32, fps: u32, level: usize) -> u32 {
    ((w as u64 * h as u64 * fps as u64 * [9, 17, 28][level] / 100).clamp(2_000_000, 150_000_000))
        as u32
}
pub fn even_rect(a: (i32, i32), b: (i32, i32)) -> (i32, i32, u32, u32) {
    (
        a.0.min(b.0),
        a.1.min(b.1),
        a.0.abs_diff(b.0) & !1,
        a.1.abs_diff(b.1) & !1,
    )
}
pub fn frame_time(frame: i64, fps: u32) -> i64 {
    frame * TICKS / fps as i64
}
pub fn sample_time(frame: i64) -> i64 {
    frame * TICKS / RATE
}
pub fn roots(pids: &BTreeSet<u32>, parents: &BTreeMap<u32, u32>) -> Vec<u32> {
    pids.iter()
        .copied()
        .filter(|&pid| {
            let mut p = pid;
            for _ in 0..64 {
                let Some(&next) = parents.get(&p) else { break };
                if next == 0 || next == pid {
                    break;
                }
                if pids.contains(&next) {
                    return false;
                }
                p = next;
            }
            true
        })
        .collect()
}
// Stereo mix indexed by audio frame. Draining a slot also clears it for reuse.
pub struct Mix {
    pub head: i64,
    samples: Vec<[i32; 2]>,
}
impl Mix {
    pub fn new() -> Self {
        Self {
            head: 0,
            samples: vec![[0; 2]; RATE as usize / 2],
        }
    }
    pub fn add(&mut self, start: i64, data: &[i16]) {
        let n = self.samples.len() as i64;
        for (i, s) in data.chunks_exact(2).enumerate() {
            let t = start + i as i64;
            if t >= self.head && t < self.head + n {
                let slot = &mut self.samples[(t % n) as usize];
                slot[0] += s[0] as i32;
                slot[1] += s[1] as i32;
            }
        }
    }
    pub fn take(&mut self, n: usize) -> Vec<u8> {
        let len = self.samples.len() as i64;
        let mut out = Vec::with_capacity(n * 4);
        for _ in 0..n {
            for v in std::mem::take(&mut self.samples[(self.head % len) as usize]) {
                out.extend((v.clamp(-32768, 32767) as i16).to_le_bytes());
            }
            self.head += 1;
        }
        out
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reverse_drag() {
        assert_eq!(even_rect((401, 50), (-120, 881)), (-120, 50, 520, 830));
    }
    #[test]
    fn encoder_limits() {
        assert_eq!(bitrate(1920, 1080, 60, 1), 21150720);
        assert_eq!(bitrate(7680, 4320, 120, 2), 150000000);
    }
    #[test]
    fn timing() {
        for fps in 1..=120 {
            assert_eq!(frame_time(3600 * fps as i64, fps), sample_time(3600 * RATE));
        }
    }
    #[test]
    fn no_echo() {
        assert_eq!(
            roots(&[1, 3, 4].into(), &[(3, 2), (2, 1)].into()),
            vec![1, 4]
        );
    }
    #[test]
    fn channels() {
        let mut m = Mix::new();
        m.add(-1, &[2, 2, 100, -100]);
        m.add(0, &[32700, -32700]);
        assert_eq!(m.take(2), [255, 127, 0, 128, 0, 0, 0, 0]);
    }
    #[test]
    fn bounded() {
        let mut m = Mix::new();
        for _ in 0..1000 {
            m.add(m.head + 1, &[1, 2]);
            let d = m.take(960);
            assert_eq!(&d[4..8], &[1, 0, 2, 0]);
            assert_eq!(d.iter().map(|&b| b as u32).sum::<u32>(), 3);
        }
        assert_eq!(m.samples.len(), 24000);
    }
}
// Keep the encoded size constant as the user moves and resizes the window.
pub fn fit(iw: usize, ih: usize, w: usize, h: usize) -> (usize, usize, usize, usize) {
    let (dw, dh) = if iw * h > ih * w {
        (w, (w * ih / iw).max(2) & !1)
    } else {
        ((h * iw / ih).max(2) & !1, h)
    };
    ((w - dw) / 2 & !1, (h - dh) / 2 & !1, dw, dh)
}
// BT.709 limited range, used when the video processor lacks NV12 support.
pub fn nv12(src: &[u8], pitch: usize, iw: usize, ih: usize, w: usize, h: usize, out: &mut [u8]) {
    let (left, top, dw, dh) = fit(iw, ih, w, h);
    if dw != w || dh != h {
        out[..w * h].fill(16);
        out[w * h..].fill(128);
    }
    for y in (top..top + dh).step_by(2) {
        for x in (left..left + dw).step_by(2) {
            let (mut r, mut g, mut b) = (0, 0, 0);
            for dy in 0..2 {
                for dx in 0..2 {
                    let sx = if iw == dw {
                        x + dx - left
                    } else {
                        (x + dx - left) * iw / dw
                    };
                    let sy = if ih == dh {
                        y + dy - top
                    } else {
                        (y + dy - top) * ih / dh
                    };
                    let p = sy * pitch + sx * 4;
                    let (bb, gg, rr) = (src[p] as i32, src[p + 1] as i32, src[p + 2] as i32);
                    out[(y + dy) * w + x + dx] =
                        (16 + ((47 * rr + 157 * gg + 16 * bb + 128) >> 8)).min(235) as u8;
                    r += rr;
                    g += gg;
                    b += bb;
                }
            }
            let uv = w * h + y / 2 * w + x;
            out[uv] = (128 + ((-26 * r - 86 * g + 112 * b + 512) >> 10)) as u8;
            out[uv + 1] = (128 + ((112 * r - 102 * g - 10 * b + 512) >> 10)) as u8;
        }
    }
}
#[test]
fn conversion() {
    let mut out = [0; 6];
    nv12(&[255; 20], 12, 2, 2, 2, 2, &mut out);
    assert_eq!(out, [235, 235, 235, 235, 128, 128]);
    nv12(&[0; 16], 8, 2, 2, 2, 2, &mut out);
    assert_eq!(out, [16, 16, 16, 16, 128, 128]);
}

#[test]
fn resize() {
    assert_eq!(fit(1920, 1080, 1280, 720), (0, 0, 1280, 720));
    assert_eq!(fit(640, 480, 1920, 1080), (240, 0, 1440, 1080));
    let mut out = [0; 96];
    nv12(&[255; 128], 8, 2, 16, 8, 8, &mut out);
    assert_eq!(&out[..8], &[16, 16, 235, 235, 16, 16, 16, 16]);
    assert!(out[64..].iter().all(|&v| v == 128));
}

// Keep the v0.1.0 numeric line intact. The second line is one complete path.
pub fn read_settings(text: &str) -> (Vec<u32>, Option<&str>) {
    let mut lines = text.lines();
    let numbers = lines
        .next()
        .unwrap_or_default()
        .split_whitespace()
        .map_while(|n| n.parse().ok())
        .take(4)
        .collect();
    (
        numbers,
        lines.next().filter(|s| !s.is_empty() && !s.contains('\0')),
    )
}
pub fn settings_text(fps: u32, level: usize, key: (u32, u32), folder: &str) -> String {
    format!("{fps} {level} {} {}\n{folder}\n", key.0, key.1)
}
#[cfg(test)]
mod settings_tests {
    use super::*;
    #[test]
    fn upgrade_keeps_legacy_values() {
        assert_eq!(read_settings("75 2 6 82"), (vec![75, 2, 6, 82], None));
    }
    #[test]
    fn folder_round_trip() {
        for path in [r"D:\我的录像 2026\项目 01", r"\\NAS\video projects", r"E:\"] {
            let text = settings_text(60, 1, (0, 120), path);
            assert_eq!(
                read_settings(&text.replace('\n', "\r\n")),
                (vec![60, 1, 0, 120], Some(path))
            );
        }
    }
    #[test]
    fn incomplete_settings_keep_path_separate() {
        assert_eq!(
            read_settings("30 2\nD:\\temp 42 77"),
            (vec![30, 2], Some("D:\\temp 42 77"))
        );
        assert_eq!(read_settings("30 2 0 120\n\n").1, None);
    }
}
