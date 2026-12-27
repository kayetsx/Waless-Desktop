//! Shared with build.rs, which puts it into the program file.

/// The Waless mark, a W on a rounded square, as RGBA.
pub fn logo(side: u32) -> Vec<u8> {
    const W: [(f32, f32); 5] = [(0.22, 0.30), (0.36, 0.70), (0.50, 0.38), (0.64, 0.70), (0.78, 0.30)];
    let s = side as f32;
    let mut out = Vec::with_capacity((side * side * 4) as usize);
    for y in 0..side {
        for x in 0..side {
            let (x, y) = ((x as f32 + 0.5) / s, (y as f32 + 0.5) / s);
            let past = |v: f32| (0.24 - v).max(v - 0.76).max(0.0);
            let square = ((0.24 - past(x).hypot(past(y))) * s + 0.5).clamp(0.0, 1.0);
            let line = W.windows(2).map(|p| {
                let ((ax, ay), (bx, by)) = (p[0], p[1]);
                let (dx, dy) = (bx - ax, by - ay);
                let t = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
                (x - ax - t * dx).hypot(y - ay - t * dy)
            });
            let ink = ((0.055 - line.fold(1.0, f32::min)) * s + 0.5).clamp(0.0, 1.0);
            let mix = |back: f32| (back + (255.0 - back) * ink) as u8;
            out.extend([mix(91.0), mix(63.0), mix(214.0), (square * 255.0) as u8]);
        }
    }
    out
}
