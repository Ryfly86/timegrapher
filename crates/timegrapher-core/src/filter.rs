//! Biquad filters (RBJ cookbook) applied forward and backward for zero phase.
//!
//! Offline analysis can afford zero-phase filtering, which keeps the
//! timing of each tick's sub-events where it really is.

use std::f64::consts::PI;

#[derive(Debug, Clone, Copy)]
pub struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

impl Biquad {
    fn normalized(b: [f64; 3], a: [f64; 3]) -> Self {
        Biquad {
            b0: b[0] / a[0],
            b1: b[1] / a[0],
            b2: b[2] / a[0],
            a1: a[1] / a[0],
            a2: a[2] / a[0],
        }
    }

    pub fn highpass(fs: f64, f0: f64, q: f64) -> Self {
        let w0 = 2.0 * PI * f0 / fs;
        let (s, c) = w0.sin_cos();
        let alpha = s / (2.0 * q);
        Self::normalized(
            [(1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0],
            [1.0 + alpha, -2.0 * c, 1.0 - alpha],
        )
    }

    pub fn notch(fs: f64, f0: f64, q: f64) -> Self {
        let w0 = 2.0 * PI * f0 / fs;
        let (s, c) = w0.sin_cos();
        let alpha = s / (2.0 * q);
        Self::normalized([1.0, -2.0 * c, 1.0], [1.0 + alpha, -2.0 * c, 1.0 - alpha])
    }

    /// One output of the recurrence. Every run of a section goes through
    /// it, so the same state and input give the same bits
    /// ([`Highpass4Reuse`] counts on that).
    #[inline(always)]
    fn step(&self, x0: f64, x1: f64, x2: f64, y1: f64, y2: f64) -> f64 {
        self.b0 * x0 + self.b1 * x1 + self.b2 * x2 - self.a1 * y1 - self.a2 * y2
    }

    fn run<'a>(&self, x: impl Iterator<Item = &'a mut f32>) {
        let (mut x1, mut x2, mut y1, mut y2) = (0.0f64, 0.0, 0.0, 0.0);
        for v in x {
            let x0 = *v as f64;
            let y0 = self.step(x0, x1, x2, y1, y2);
            x2 = x1;
            x1 = x0;
            y2 = y1;
            y1 = y0;
            *v = y0 as f32;
        }
    }

    /// Filter in place forward, then backward (zero phase, squared magnitude).
    pub fn filtfilt(&self, x: &mut [f32]) {
        self.run(x.iter_mut());
        self.run(x.iter_mut().rev());
    }
}

/// Q values of the two sections of a 4th-order Butterworth filter.
pub const BUTTERWORTH4_Q: [f64; 2] = [0.541_196_1, 1.306_563];

/// 4th-order Butterworth high-pass, zero phase.
pub fn highpass4(x: &mut [f32], fs: f64, f0: f64) {
    for q in BUTTERWORTH4_Q {
        Biquad::highpass(fs, f0, q).filtfilt(x);
    }
}

/// [`highpass4`] of a window that moves along a stream, working out
/// again only what can differ from the last window's run.
///
/// Each of the four passes (two sections, forward then backward) keeps
/// its outputs over the window as the `f64` its recurrence held, by
/// stream sample. Where a pass of the next window has the last two
/// inputs and outputs of the kept run, and the same input from there on,
/// its whole state is the kept run's, so [`Biquad::step`] would give the
/// same bits again: those outputs are kept as they are, and it runs the
/// recurrence only where the input changed or the state is not yet the
/// kept one's (near each end of the window, where starting the filter
/// afresh still shows, and over the new sound). So the result is always
/// exactly [`highpass4`]'s, bit for bit, and while the windows overlap
/// each sample is filtered about once.
#[derive(Debug, Clone, Default)]
pub struct Highpass4Reuse {
    /// The rate and corner the kept runs were for.
    key: Option<(u64, u64)>,
    /// Stream sample of the kept window's first sample.
    start: u64,
    /// The kept window's input.
    input: Slide<f32>,
    /// Each pass's outputs, in the order [`highpass4`] runs them.
    passes: [Slide<f64>; 4],
}

impl Highpass4Reuse {
    /// [`highpass4`] of `x`, whose first sample is sample `start` of the
    /// stream, with corner `f0` at rate `fs`. Keeps this window's runs
    /// for the next call.
    pub fn run(&mut self, x: &[f32], start: u64, fs: f64, f0: f64) -> Vec<f32> {
        let key = Some((fs.to_bits(), f0.to_bits()));
        let kept_end = self.start + self.input.len() as u64;
        // Nothing kept to reuse: a first window, another filter, or a
        // window starting before the kept one.
        if self.key != key || start < self.start || start >= kept_end {
            *self = Highpass4Reuse {
                key,
                start,
                ..Default::default()
            };
        }
        // Drop what this window no longer holds, and make room for the
        // new sound: samples 0..kept of the window were in the kept one.
        let cut = (start - self.start) as usize;
        let kept = (self.input.len() - cut).min(x.len());
        self.input.slide(cut, kept, x.len());
        for pass in &mut self.passes {
            pass.slide(cut, kept, x.len());
        }
        self.start = start;
        // Where the input differs from the kept window's.
        let mut changed = Changed::default();
        let held = &mut self.input;
        for (i, &u) in x.iter().enumerate() {
            if i >= kept || u.to_bits() != held[i].to_bits() {
                held[i] = u;
                if i < kept {
                    changed.add(i);
                }
            }
        }
        changed.add_range(kept, x.len());
        let sections = BUTTERWORTH4_Q.map(|q| Biquad::highpass(fs, f0, q));
        for k in 0..4 {
            let (before, rest) = self.passes.split_at_mut(k);
            let out = &mut rest[0];
            let section = &sections[k / 2];
            let back = k % 2 == 1;
            changed = match before.last() {
                None => section.run_kept(|i| x[i] as f64, &changed, out, kept, back),
                Some(prev) => {
                    section.run_kept(|i| prev[i] as f32 as f64, &changed, out, kept, back)
                }
            };
        }
        self.passes[3].iter().map(|&v| v as f32).collect()
    }
}

/// A window's worth of samples that slides along a stream, in a ring:
/// a slide drops samples off the front and makes room at the back
/// without moving the rest, and holds no more than the window.
#[derive(Debug, Clone, Default)]
struct Slide<T> {
    buf: Vec<T>,
    /// Where the window starts in `buf`.
    head: usize,
    len: usize,
}

impl<T: Copy + Default> Slide<T> {
    fn len(&self) -> usize {
        self.len
    }

    #[inline(always)]
    fn at(&self, i: usize) -> usize {
        let j = self.head + i;
        if j >= self.buf.len() {
            j - self.buf.len()
        } else {
            j
        }
    }

    /// Drop the first `cut` samples, keep the next `kept`, and make the
    /// window `n` long (the rest to be written before it is read).
    fn slide(&mut self, cut: usize, kept: usize, n: usize) {
        if cut > 0 {
            self.head = self.at(cut.min(self.len));
        }
        self.len = kept;
        if self.buf.len() < n {
            let mut grown: Vec<T> = (0..kept).map(|i| self[i]).collect();
            grown.resize(n, T::default());
            (self.buf, self.head) = (grown, 0);
        }
        self.len = n;
    }

    /// The window, in order.
    fn iter(&self) -> impl Iterator<Item = &T> {
        let (a, b) = self.buf.split_at(self.head);
        let first = b.len().min(self.len);
        b[..first].iter().chain(&a[..self.len - first])
    }
}

impl<T: Copy + Default> std::ops::Index<usize> for Slide<T> {
    type Output = T;
    #[inline(always)]
    fn index(&self, i: usize) -> &T {
        debug_assert!(i < self.len);
        &self.buf[self.at(i)]
    }
}

impl<T: Copy + Default> std::ops::IndexMut<usize> for Slide<T> {
    #[inline(always)]
    fn index_mut(&mut self, i: usize) -> &mut T {
        debug_assert!(i < self.len);
        let j = self.at(i);
        &mut self.buf[j]
    }
}

/// The samples of a window, in ranges, where a pass's input or output
/// differs from the kept window's.
#[derive(Debug, Default)]
struct Changed(Vec<(usize, usize)>);

impl Changed {
    fn add(&mut self, i: usize) {
        self.add_range(i, i + 1);
    }

    /// Add `a..b`, which starts at or after every range added before.
    fn add_range(&mut self, a: usize, b: usize) {
        if a >= b {
            return;
        }
        match self.0.last_mut() {
            Some(last) if last.1 >= a => last.1 = last.1.max(b),
            _ => self.0.push((a, b)),
        }
    }

    fn contains(&self, i: usize) -> bool {
        let r = self.0.partition_point(|&(_, b)| b <= i);
        self.0.get(r).is_some_and(|&(a, _)| a <= i)
    }

    /// The first changed sample at or after `i`.
    fn next_from(&self, i: usize) -> Option<usize> {
        let r = self.0.partition_point(|&(_, b)| b <= i);
        self.0.get(r).map(|&(a, _)| a.max(i))
    }

    /// The last changed sample at or before `i`.
    fn last_to(&self, i: usize) -> Option<usize> {
        let r = self.0.partition_point(|&(a, _)| a <= i);
        r.checked_sub(1).map(|r| (self.0[r].1 - 1).min(i))
    }
}

impl Biquad {
    /// One pass, backward if `back`, as [`Biquad::run`] gives it, over a
    /// window whose input sample i reads `input(i)` (the `f64` the
    /// recurrence takes it as). `out` holds the kept run's outputs for
    /// samples `0..kept` and gets this run's; `changed` holds where the
    /// input differs from the kept run's. Gives where the output does.
    fn run_kept(
        &self,
        input: impl Fn(usize) -> f64,
        changed: &Changed,
        out: &mut Slide<f64>,
        kept: usize,
        back: bool,
    ) -> Changed {
        let n = out.len();
        let (mut x1, mut x2, mut y1, mut y2) = (0.0f64, 0.0, 0.0, 0.0);
        let mut differs = Changed::default();
        // The new sound, which the kept run never heard. Backward, it
        // comes first.
        if back {
            for i in (kept..n).rev() {
                let x0 = input(i);
                let y0 = self.step(x0, x1, x2, y1, y2);
                (x2, x1, y2, y1) = (x1, x0, y1, y0);
                out[i] = y0;
            }
        }
        // How many samples in a row just before this one had the kept
        // run's input and output: two make the state the kept run's.
        let mut same = 0usize;
        // Where the run has reached among the kept samples, counted in
        // the order it runs.
        let mut p = 0;
        let mut found = Vec::new();
        while p < kept {
            let i = if back { kept - 1 - p } else { p };
            if same >= 2 && !changed.contains(i) {
                // The state and the input are the kept run's up to the
                // next changed input: its outputs stand.
                p = if back {
                    changed.last_to(i).map_or(kept, |c| kept - 1 - c)
                } else {
                    changed.next_from(i).unwrap_or(kept).min(kept)
                };
                if p == kept {
                    break;
                }
                let (i1, i2) = if back {
                    (kept - p, kept - p + 1)
                } else {
                    (p - 1, p - 2)
                };
                (x1, x2, y1, y2) = (input(i1), input(i2), out[i1], out[i2]);
                same = 0;
                continue;
            }
            let x0 = input(i);
            let y0 = self.step(x0, x1, x2, y1, y2);
            let new_bits = out[i].to_bits() != y0.to_bits();
            same = if new_bits || changed.contains(i) {
                0
            } else {
                same + 1
            };
            if new_bits {
                found.push(i);
            }
            (x2, x1, y2, y1) = (x1, x0, y1, y0);
            out[i] = y0;
            p += 1;
        }
        // The new sound, forward: on from the kept samples' state.
        if !back && kept < n {
            // After the kept samples' outputs were left standing, the
            // state is theirs.
            if kept >= 2 {
                (x1, x2, y1, y2) = (
                    input(kept - 1),
                    input(kept - 2),
                    out[kept - 1],
                    out[kept - 2],
                );
            }
            for i in kept..n {
                let x0 = input(i);
                let y0 = self.step(x0, x1, x2, y1, y2);
                (x2, x1, y2, y1) = (x1, x0, y1, y0);
                out[i] = y0;
            }
        }
        if back {
            found.reverse();
        }
        for i in found {
            differs.add(i);
        }
        differs.add_range(kept, n);
        differs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FS: f64 = 48_000.0;

    fn sine(f: f64, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| (2.0 * PI * f * i as f64 / FS).sin() as f32)
            .collect()
    }

    /// The rms of the middle half, away from the ends' start-up.
    fn rms_mid(x: &[f32]) -> f64 {
        let m = &x[x.len() / 4..3 * x.len() / 4];
        (m.iter().map(|&v| (v as f64).powi(2)).sum::<f64>() / m.len() as f64).sqrt()
    }

    /// The 4th-order Butterworth high-pass, run forward and back, is down
    /// 6 dB at its corner (twice the 3 dB of one pass), keeps what is well
    /// above it and takes out what is well below: 8th order in all.
    #[test]
    fn the_highpass_keeps_whats_above_its_corner_and_takes_out_whats_below() {
        let f0 = 1000.0;
        let gain = |f: f64| {
            let mut x = sine(f, 48_000);
            highpass4(&mut x, FS, f0);
            rms_mid(&x) / std::f64::consts::FRAC_1_SQRT_2
        };
        assert!((gain(f0) - 0.5).abs() < 0.01, "{}", gain(f0));
        assert!((gain(8.0 * f0) - 1.0).abs() < 0.001, "{}", gain(8.0 * f0));
        // An octave below, 8th order: 48 dB down, 1/256 in amplitude.
        assert!(gain(f0 / 2.0) < 1.0 / 200.0, "{}", gain(f0 / 2.0));
        assert!(gain(50.0) < 1e-6, "{}", gain(50.0));
    }

    /// Forward then back, nothing is moved in time: a click's peak stays
    /// on its sample, as a tick's sub-events must.
    #[test]
    fn the_filters_move_nothing_in_time() {
        let mut x = vec![0.0f32; 4801];
        x[2400] = 1.0;
        highpass4(&mut x, FS, 1000.0);
        let peak = (0..x.len())
            .max_by(|&a, &b| x[a].abs().total_cmp(&x[b].abs()))
            .unwrap();
        assert_eq!(peak, 2400);
        // Symmetric about it, as only a zero-phase filter leaves it.
        for k in 1..200 {
            assert!((x[2400 - k] - x[2400 + k]).abs() < 1e-6, "{k}");
        }
    }

    /// The notch takes out its frequency, mains hum, and leaves the rest.
    #[test]
    fn the_notch_takes_out_its_frequency_only() {
        let gain = |f: f64| {
            let mut x = sine(f, 8 * 48_000);
            Biquad::notch(FS, 50.0, 30.0).filtfilt(&mut x);
            rms_mid(&x) / std::f64::consts::FRAC_1_SQRT_2
        };
        assert!(gain(50.0) < 1e-3, "{}", gain(50.0));
        assert!((gain(5000.0) - 1.0).abs() < 1e-3, "{}", gain(5000.0));
        assert!((gain(25.0) - 1.0).abs() < 0.01, "{}", gain(25.0));
    }

    /// The bits of `highpass4` of `x`.
    fn plain(x: &[f32], fs: f64, f0: f64) -> Vec<u32> {
        let mut y = x.to_vec();
        highpass4(&mut y, fs, f0);
        y.iter().map(|v| v.to_bits()).collect()
    }

    /// Windows sliding along a stream as the live engine moves them, and
    /// every other way they can come: each run reusing the last gives
    /// `highpass4`'s bits exactly.
    #[test]
    fn a_sliding_window_reused_is_highpass4_bit_for_bit() {
        use crate::synth::{generate, SynthConfig};
        for (rate, snr_db) in [(44_100u32, 30.0), (48_000, 10.0), (96_000, 0.0)] {
            let synth = SynthConfig {
                duration_s: 14.0,
                sample_rate: rate,
                snr_db,
                ..Default::default()
            };
            let mut x = generate(&synth, |_| 280.0, |_| 0.0).samples;
            let fs = rate as f64;
            let s = |t: f64| (t * fs) as usize;
            // A knock, digital silence, and a sample that is no number.
            x[s(6.0)..s(6.01)].fill(0.9);
            x[s(8.0)..s(8.5)].fill(0.0);
            x[s(9.0)] = f32::NAN;
            // (window start, end, rate) in seconds, in the order asked.
            let mut asks = vec![(0.0, 1.0, fs), (0.0, 1.5, fs), (0.0, 3.0, fs)];
            let mut t = 0.0;
            while t + 4.0 <= 13.0 {
                asks.push((t, t + 4.0, fs));
                t += 0.5;
            }
            asks.extend([
                (9.2, 13.0, fs),       // a step of other than 0.5 s
                (9.2, 12.0, fs),       // a window ending earlier
                (9.3, 13.5, 2.0 * fs), // another rate
                (9.3, 13.5, fs),
                (2.0, 6.0, fs),   // a window starting before the kept one
                (13.0, 14.0, fs), // one not overlapping it
            ]);
            let mut reuse = Highpass4Reuse::default();
            for (a, b, fs_ask) in asks {
                let w = &x[s(a)..s(b)];
                let got: Vec<u32> = reuse
                    .run(w, s(a) as u64, fs_ask, 1500.0)
                    .iter()
                    .map(|v| v.to_bits())
                    .collect();
                assert!(got == plain(w, fs_ask, 1500.0), "{rate} Hz, {a}..{b} s");
            }
        }
    }

    /// A kept window whose sound is not the stream's any more (a feed
    /// started again at the same sample count) is not reused where it
    /// differs.
    #[test]
    fn a_reused_window_follows_a_changed_input() {
        let fs = FS;
        let x: Vec<f32> = (0..5 * 48_000)
            .map(|i| ((i as f64 * 0.37).sin() * (i as f64 * 0.0011).cos()) as f32)
            .collect();
        let mut reuse = Highpass4Reuse::default();
        reuse.run(&x[..192_000], 0, fs, 1500.0);
        let mut y = x[24_000..216_000].to_vec();
        for v in &mut y[50_000..50_100] {
            *v = -*v;
        }
        y[100_000] = 0.25;
        let got: Vec<u32> = reuse
            .run(&y, 24_000, fs, 1500.0)
            .iter()
            .map(|v| v.to_bits())
            .collect();
        assert!(got == plain(&y, fs, 1500.0));
    }
}
