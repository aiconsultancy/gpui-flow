use std::f32::consts::{PI, TAU};

const TARGET_SEGMENT_LEN: f32 = 16.0;
const MIN_SUBDIVIDED_SEG_LEN: f32 = 12.0;
const MAX_SEGMENT_SUBDIVISIONS: usize = 24;
const MAX_ADDED_SUBDIVISIONS: usize = 256;
const MIN_PATH_LEN: f32 = 1e-3;

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) / ((1u32 << 24) as f32)
    }
}

struct SampleVertex {
    pos: (f32, f32),
    arc: f32,
    seg_idx: usize,
    seg_t: f32,
}

struct WaveParams {
    k1: f32,
    phi1: f32,
    k2: f32,
    phi2: f32,
    k3: f32,
    phi3: f32,
    bias: f32,
}

impl WaveParams {
    fn eval(&self, arc: f32, scale: f32) -> f32 {
        scale
            * (0.56 * (arc * self.k1 + self.phi1).sin()
                + 0.18 * (arc * self.k2 + self.phi2).sin()
                + self.bias * (0.55 + 0.45 * (arc * self.k3 + self.phi3).sin()))
    }
}

/// Stroke widths for the primary and secondary passes of a double-stroke sketch path.
pub fn sketch_stroke_widths(stroke: f32) -> [f32; 2] {
    sketch_stroke_widths_scaled(stroke, 0.62)
}

/// Stroke widths for a double-stroke sketch path with a custom secondary-pass ratio.
pub fn sketch_stroke_widths_scaled(stroke: f32, second_ratio: f32) -> [f32; 2] {
    [stroke, (stroke * second_ratio).max(0.5)]
}

/// Generate two deterministic, smooth, rough hand-drawn strokes from a world-space polyline
/// or flattened shape contour.
///
/// Endpoints are kept exact, long segments are gently bowed with bounded subdivisions, and
/// the wobble is derived purely from world coordinates so it remains stable across pan/zoom.
pub fn sketch_strokes(points: &[(f32, f32)]) -> [Vec<(f32, f32)>; 2] {
    sketch_strokes_scaled(points, 1.0)
}

/// Generate sketch strokes with a scaled lateral bow and wave amplitude.
pub fn sketch_strokes_scaled(points: &[(f32, f32)], amplitude_scale: f32) -> [Vec<(f32, f32)>; 2] {
    let amplitude = amplitude_scale.clamp(0.15, 2.0);
    if points.is_empty() {
        return [Vec::new(), Vec::new()];
    }
    if points.len() == 1 || !points.iter().all(|(x, y)| x.is_finite() && y.is_finite()) {
        return [points.to_vec(), points.to_vec()];
    }

    let seg_lens: Vec<f32> = points
        .windows(2)
        .map(|seg| (seg[1].0 - seg[0].0).hypot(seg[1].1 - seg[0].1))
        .collect();
    let total_len: f32 = seg_lens.iter().sum();
    if !total_len.is_finite() || total_len < MIN_PATH_LEN {
        return [points.to_vec(), points.to_vec()];
    }

    let subdivs = compute_subdivisions(&seg_lens);
    let verts = subdivide_polyline(points, &seg_lens, &subdivs);
    if verts.len() < 3 {
        return [points.to_vec(), points.to_vec()];
    }

    let mut rng = Rng::new(seed_from_points(points));
    let mut bows = [
        Vec::with_capacity(seg_lens.len()),
        Vec::with_capacity(seg_lens.len()),
    ];
    for &seg_len in &seg_lens {
        let bow_weight = ((seg_len - 20.0) / 120.0).clamp(0.0, 1.0);
        let sign = if rng.next_u64() & 1 == 0 { 1.0 } else { -1.0 };
        let primary = sign * (2.1 + 0.8 * rng.next_f32()) * bow_weight;
        let secondary = -sign * (1.65 + 0.65 * rng.next_f32()) * bow_weight;
        bows[0].push(primary);
        bows[1].push(secondary);
    }

    let phi1_0 = TAU * rng.next_f32();
    let phi2_0 = TAU * rng.next_f32();
    let phi3_0 = TAU * rng.next_f32();
    let waves = [
        WaveParams {
            k1: TAU / (115.0 + 35.0 * rng.next_f32()),
            phi1: phi1_0,
            k2: TAU / (50.0 + 20.0 * rng.next_f32()),
            phi2: phi2_0,
            k3: TAU / (210.0 + 50.0 * rng.next_f32()),
            phi3: phi3_0,
            bias: 0.65,
        },
        WaveParams {
            k1: TAU / (110.0 + 40.0 * rng.next_f32()),
            phi1: phi1_0 + PI * (0.65 + 0.7 * rng.next_f32()),
            k2: TAU / (48.0 + 22.0 * rng.next_f32()),
            phi2: phi2_0 + PI * (0.65 + 0.7 * rng.next_f32()),
            k3: TAU / (200.0 + 60.0 * rng.next_f32()),
            phi3: phi3_0 + PI * (0.75 + 0.5 * rng.next_f32()),
            bias: -0.65,
        },
    ];

    let normals = compute_vertex_normals(&verts);
    let path_scale = (total_len / 60.0).clamp(0.2, 1.0);
    let taper_len = (total_len * 0.18).clamp(1.0, 24.0);
    let last_idx = verts.len() - 1;

    let build_stroke = |pass: usize| {
        let mut out = Vec::with_capacity(verts.len());
        out.push(points[0]);
        for i in 1..last_idx {
            let SampleVertex {
                pos: (x, y),
                arc,
                seg_idx,
                seg_t,
            } = verts[i];
            let (nx, ny) = normals[i];
            let env = smoothstep((arc / taper_len).clamp(0.0, 1.0))
                * smoothstep(((total_len - arc) / taper_len).clamp(0.0, 1.0));
            // A pen drifts most on the first pass, then corrects nearer the end.
            let skew = if pass == 0 { 0.38 } else { -0.29 };
            let bow = bows[pass][seg_idx]
                * 4.0
                * seg_t
                * (1.0 - seg_t)
                * (1.0 + skew * (1.0 - 2.0 * seg_t));
            let wave = waves[pass].eval(arc, path_scale);
            let offset = env * (bow + wave) * amplitude;
            out.push((x + nx * offset, y + ny * offset));
        }
        out.push(points[points.len() - 1]);
        out
    };

    [build_stroke(0), build_stroke(1)]
}

fn compute_subdivisions(seg_lens: &[f32]) -> Vec<usize> {
    let mut subdivs: Vec<usize> = seg_lens
        .iter()
        .map(|&len| {
            if len > MIN_SUBDIVIDED_SEG_LEN {
                let steps = (len / TARGET_SEGMENT_LEN)
                    .min(MAX_SEGMENT_SUBDIVISIONS as f32)
                    .ceil() as usize;
                steps.clamp(3, MAX_SEGMENT_SUBDIVISIONS)
            } else {
                1
            }
        })
        .collect();

    let extra: usize = subdivs.iter().map(|&s| s.saturating_sub(1)).sum();
    if extra > MAX_ADDED_SUBDIVISIONS {
        let scale = MAX_ADDED_SUBDIVISIONS as f32 / extra as f32;
        let mut budget = MAX_ADDED_SUBDIVISIONS;
        for steps in &mut subdivs {
            let want = steps.saturating_sub(1);
            let add = ((want as f32 * scale).floor() as usize).min(budget);
            budget -= add;
            *steps = 1 + add;
        }
    }
    subdivs
}

fn subdivide_polyline(
    points: &[(f32, f32)],
    seg_lens: &[f32],
    subdivs: &[usize],
) -> Vec<SampleVertex> {
    let total_verts: usize = subdivs.iter().sum::<usize>() + 1;
    let mut verts = Vec::with_capacity(total_verts);
    let mut arc = 0.0_f32;

    for (seg_idx, (&seg_len, &steps)) in seg_lens.iter().zip(subdivs.iter()).enumerate() {
        let p0 = points[seg_idx];
        let p1 = points[seg_idx + 1];
        let dx = p1.0 - p0.0;
        let dy = p1.1 - p0.1;
        for k in 0..steps {
            let seg_t = k as f32 / steps as f32;
            verts.push(SampleVertex {
                pos: (p0.0 + dx * seg_t, p0.1 + dy * seg_t),
                arc: arc + seg_len * seg_t,
                seg_idx,
                seg_t,
            });
        }
        arc += seg_len;
    }

    verts.push(SampleVertex {
        pos: points[points.len() - 1],
        arc,
        seg_idx: seg_lens.len() - 1,
        seg_t: 1.0,
    });
    verts
}

fn compute_vertex_normals(verts: &[SampleVertex]) -> Vec<(f32, f32)> {
    let n = verts.len();
    let mut normals = vec![(0.0_f32, 0.0_f32); n];
    for i in 1..n - 1 {
        let prev = unit_dir(verts[i - 1].pos, verts[i].pos);
        let next = unit_dir(verts[i].pos, verts[i + 1].pos);
        let tangent = match (prev, next) {
            (Some(a), Some(b)) => {
                let sum = (a.0 + b.0, a.1 + b.1);
                let len = sum.0.hypot(sum.1);
                if len > 1e-4 {
                    (sum.0 / len, sum.1 / len)
                } else {
                    a
                }
            }
            (Some(a), None) => a,
            (None, Some(b)) => b,
            (None, None) => (1.0, 0.0),
        };
        normals[i] = (-tangent.1, tangent.0);
    }
    normals
}

fn unit_dir(from: (f32, f32), to: (f32, f32)) -> Option<(f32, f32)> {
    let dx = to.0 - from.0;
    let dy = to.1 - from.1;
    let len = dx.hypot(dy);
    if len > 1e-5 {
        Some((dx / len, dy / len))
    } else {
        None
    }
}

fn smoothstep(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

fn quantize(value: f32) -> i64 {
    (value.clamp(-1e12, 1e12) * 4.0).round() as i64
}

fn seed_from_points(points: &[(f32, f32)]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mix = |h: &mut u64, value: u64| {
        *h ^= value;
        *h = h.wrapping_mul(0x0100_0000_01b3);
    };
    mix(&mut hash, points.len() as u64);
    let (x0, y0) = points[0];
    for &(x, y) in points {
        mix(&mut hash, quantize(x - x0) as u64);
        mix(&mut hash, quantize(y - y0) as u64);
    }
    hash ^= hash >> 33;
    hash = hash.wrapping_mul(0xff51_afd7_ed55_8ccd);
    hash ^= hash >> 33;
    hash = hash.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    hash ^ (hash >> 33)
}
