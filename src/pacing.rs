//! Stream diagnostics: detect repeated pictures and report the original game frame rate.
//! Sampling and arithmetic can be tested without a console or graphics card.

/// Every `SIG_STEP`th pixel in both directions goes into a frame's signature.
pub const SIG_STEP: usize = 8;

/// A sparse luma thumbnail of a frame, enough to tell "the same picture again" from "moved".
#[derive(Clone, Debug, PartialEq)]
pub struct Signature {
    w: usize,
    h: usize,
    data: Vec<u8>,
}

impl Signature {
    /// From a luma plane (the first `w`×`h` bytes of an NV12 frame).
    pub fn from_luma(y: &[u8], w: usize, h: usize) -> Self {
        let (sw, sh) = (w.div_ceil(SIG_STEP), h.div_ceil(SIG_STEP));
        let mut data = Vec::with_capacity(sw * sh);
        if y.len() >= w * h {
            for row in (0..h).step_by(SIG_STEP) {
                let line = &y[row * w..row * w + w];
                data.extend(line.iter().step_by(SIG_STEP));
            }
        }
        Self { w: sw, h: sh, data }
    }

    /// From RGBA pixels (the CPU colour path).
    pub fn from_rgba(px: &[egui::Color32], w: usize, h: usize) -> Self {
        let (sw, sh) = (w.div_ceil(SIG_STEP), h.div_ceil(SIG_STEP));
        let mut data = Vec::with_capacity(sw * sh);
        if px.len() >= w * h {
            for row in (0..h).step_by(SIG_STEP) {
                let line = &px[row * w..row * w + w];
                data.extend(line.iter().step_by(SIG_STEP).map(|c| {
                    ((c.r() as u32 + 2 * c.g() as u32 + c.b() as u32) / 4) as u8
                }));
            }
        }
        Self { w: sw, h: sh, data }
    }

    /// (mean absolute difference in 8-bit levels, share of samples that changed clearly).
    /// `None` when the two aren't the same size.
    pub fn diff(&self, other: &Signature) -> Option<(f32, f32)> {
        if self.w != other.w || self.h != other.h || self.data.len() != other.data.len() {
            return None;
        }
        if self.data.is_empty() {
            return Some((0.0, 0.0));
        }
        let (mut sum, mut changed) = (0u64, 0u64);
        for (a, b) in self.data.iter().zip(&other.data) {
            let d = a.abs_diff(*b) as u64;
            sum += d;
            changed += (d > CHANGED_LEVELS) as u64;
        }
        let n = self.data.len() as f32;
        Some((sum as f32 / n, changed as f32 / n))
    }
}

/// A sample that moved by more than this many levels really changed (a re-encoded repeat only
/// wobbles by a level or two).
const CHANGED_LEVELS: u64 = 8;
/// A repeat: almost no average difference and hardly any sample that really changed.
const DUP_MAD: f32 = 0.5;
const DUP_CHANGED: f32 = 0.003;
/// ...or clearly tiny next to what real frames of this game have been differing by.
const DUP_RELATIVE: f32 = 0.12;
const DUP_RELATIVE_MAD: f32 = 1.2;
const DUP_RELATIVE_CHANGED: f32 = 0.01;
/// A scene cut: most of the picture is different. Set high on purpose: a missed cut only gives
/// one cross-faded frame, a false one only skips one in-between frame.
const CUT_MAD: f32 = 45.0;
const CUT_CHANGED: f32 = 0.7;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Nothing to compare with (first frame, or the stream changed size).
    First,
    /// A new picture from the game.
    Unique,
    /// The picture before it, sent again (the game renders slower than the stream runs).
    Duplicate,
    /// A new picture that has nothing to do with the one before.
    Cut,
}

/// Tells repeated frames from new ones.
#[derive(Default)]
pub struct DupDetector {
    /// The last *new* frame. Repeats are compared with it, not with each other, so a slow
    /// fade can't hide as an endless run of "repeats": its difference adds up.
    last: Option<Signature>,
    /// Typical difference between new frames lately.
    unique_mad: f32,
}

impl DupDetector {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn classify(&mut self, sig: Signature) -> Kind {
        let Some((mad, changed)) = self.last.as_ref().and_then(|l| l.diff(&sig)) else {
            self.last = Some(sig);
            self.unique_mad = 0.0;
            return Kind::First;
        };
        let dup = (mad < DUP_MAD && changed < DUP_CHANGED)
            || (mad < DUP_RELATIVE * self.unique_mad
                && mad < DUP_RELATIVE_MAD
                && changed < DUP_RELATIVE_CHANGED);
        if dup {
            return Kind::Duplicate;
        }
        self.last = Some(sig);
        if mad > CUT_MAD && changed > CUT_CHANGED {
            return Kind::Cut;
        }
        self.unique_mad = if self.unique_mad == 0.0 {
            mad
        } else {
            self.unique_mad * 0.8 + mad * 0.2
        };
        Kind::Unique
    }
}

/// Counts for the periodic "stream rate vs game rate" log line.
#[derive(Default)]
pub struct StreamStats {
    since: Option<f64>,
    frames: u32,
    unique: u32,
}

impl StreamStats {
    pub fn on_frame(&mut self, t: f64, kind: Kind) {
        self.since.get_or_insert(t);
        self.frames += 1;
        self.unique += (kind != Kind::Duplicate) as u32;
    }

    /// Every `every` seconds report (stream fps, unique fps), then start a new window.
    pub fn report(&mut self, now: f64, every: f64) -> Option<(f64, f64)> {
        let since = self.since?;
        let secs = now - since;
        if secs < every {
            return None;
        }
        let out = (self.frames as f64 / secs, self.unique as f64 / secs);
        self.since = Some(now);
        self.frames = 0;
        self.unique = 0;
        Some(out)
    }


}

/// "30", "60"... for the log: the common frame rate nearest to a measured one.
pub fn nominal_fps(fps: f64) -> u32 {
    const COMMON: [u32; 8] = [20, 24, 30, 40, 45, 50, 60, 120];
    COMMON
        .into_iter()
        .min_by(|a, b| (*a as f64 - fps).abs().total_cmp(&(*b as f64 - fps).abs()))
        .unwrap_or(60)
}

#[cfg(test)]
mod tests {
    use super::*;

    const F60: f64 = 1.0 / 60.0;

    /// A 320x180 luma picture: a gradient with a bright bar at `shift`.
    fn picture(shift: usize) -> Vec<u8> {
        let (w, h) = (320usize, 180usize);
        let mut y = vec![0u8; w * h];
        for row in 0..h {
            for x in 0..w {
                let bar = ((x + w - shift % w) % w) < 60;
                y[row * w + x] = if bar { 200 } else { (40 + row / 3 + x / 8) as u8 };
            }
        }
        y
    }

    /// The picture again, as a re-encode would deliver it: a level of wobble here and there.
    fn wobble(y: &[u8], seed: u32) -> Vec<u8> {
        let mut s = seed.wrapping_mul(2654435761).max(1);
        y.iter()
            .map(|v| {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                match s % 16 {
                    0 => v.saturating_add(1),
                    1 => v.saturating_sub(1),
                    _ => *v,
                }
            })
            .collect()
    }

    fn sig(y: &[u8]) -> Signature {
        Signature::from_luma(y, 320, 180)
    }

    #[test]
    fn signature_samples_every_eighth_pixel() {
        let s = sig(&picture(0));
        assert_eq!((s.w, s.h, s.data.len()), (40, 23, 40 * 23));
        // A size the step doesn't divide: the last partial column/row still counts.
        let odd = Signature::from_luma(&vec![7u8; 13 * 9], 13, 9);
        assert_eq!((odd.w, odd.h, odd.data.len()), (2, 2, 4));
        // Too little data never panics.
        assert!(Signature::from_luma(&[1, 2, 3], 320, 180).data.is_empty());
    }

    #[test]
    fn rgba_and_luma_signatures_agree_on_grey() {
        let px = vec![egui::Color32::from_gray(90); 64 * 32];
        let a = Signature::from_rgba(&px, 64, 32);
        let b = Signature::from_luma(&vec![90u8; 64 * 32], 64, 32);
        assert_eq!(a, b);
    }

    #[test]
    fn repeated_frames_with_encoder_wobble_are_duplicates() {
        let mut d = DupDetector::default();
        let a = picture(0);
        assert_eq!(d.classify(sig(&a)), Kind::First);
        assert_eq!(d.classify(sig(&wobble(&a, 1))), Kind::Duplicate);
        assert_eq!(d.classify(sig(&wobble(&a, 2))), Kind::Duplicate);
        assert_eq!(d.classify(sig(&a)), Kind::Duplicate);
    }

    #[test]
    fn motion_is_a_new_frame_even_when_small() {
        let mut d = DupDetector::default();
        d.classify(sig(&picture(0)));
        // The bar moved 8 pixels: only two sample columns of forty change.
        assert_eq!(d.classify(sig(&picture(8))), Kind::Unique);
        assert_eq!(d.classify(sig(&wobble(&picture(8), 3))), Kind::Duplicate);
        assert_eq!(d.classify(sig(&picture(16))), Kind::Unique);
    }

    #[test]
    fn a_slow_fade_is_not_an_endless_run_of_duplicates() {
        let mut d = DupDetector::default();
        let base = picture(0);
        d.classify(sig(&base));
        // Brightness creeps up one level every other frame: each step alone looks like a
        // repeat, but the difference to the last new frame adds up.
        let mut uniques = 0;
        for i in 1..=20u8 {
            let f: Vec<u8> = base.iter().map(|v| v.saturating_add(i / 2)).collect();
            uniques += (d.classify(sig(&f)) == Kind::Unique) as u32;
        }
        assert!(uniques >= 5, "only {uniques} new frames seen in a fade");
    }

    #[test]
    fn a_different_picture_is_a_cut_and_a_new_size_starts_over() {
        let mut d = DupDetector::default();
        d.classify(sig(&vec![20u8; 320 * 180]));
        assert_eq!(d.classify(sig(&vec![220u8; 320 * 180])), Kind::Cut);
        // After the cut, the new scene's repeat is still a repeat.
        assert_eq!(d.classify(sig(&vec![220u8; 320 * 180])), Kind::Duplicate);
        assert_eq!(
            d.classify(Signature::from_luma(&vec![220u8; 160 * 90], 160, 90)),
            Kind::First
        );
    }

    #[test]
    fn stats_report_stream_and_unique_rates() {
        let mut s = StreamStats::default();
        for n in 0..300 {
            let kind = if n % 2 == 0 { Kind::Unique } else { Kind::Duplicate };
            s.on_frame(n as f64 * F60, kind);
            assert_eq!(s.report(n as f64 * F60, 5.0), None);
        }
        let (stream, unique) = s.report(5.0, 5.0).unwrap();
        assert!((stream - 60.0).abs() < 0.5 && (unique - 30.0).abs() < 0.5);
        assert_eq!(nominal_fps(unique), 30);
        assert_eq!(nominal_fps(59.6), 60);
        assert_eq!(nominal_fps(23.7), 24);
    }
}
