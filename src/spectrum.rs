//! What the visualizer shows, as cava computes it: the sound just played,
//! tapped from the songs as they are decoded, its spectrum in bars spaced
//! as ears hear pitch (from 50 Hz to 10 kHz; the bass from a longer window,
//! to tell its notes apart), scaled to fit by an automatic sensitivity,
//! rising at once and falling with gravity.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rodio::source::SeekError;
use rodio::{ChannelCount, Sample, SampleRate, Source};

/// Samples the visualizer looks at, at most: those of the bass.
pub const WINDOW: usize = 8192;
/// Samples of the window of the other bands (they change faster).
const SHORT: usize = 2048;
/// Bands centred below this many Hz are taken from the long window.
const BASS: f32 = 300.0;
/// Sound older than this is not there any more (playback paused, stopped).
const STALE: Duration = Duration::from_millis(150);

/// The last samples decoded, mixed down to one channel.
#[derive(Default)]
pub struct Scope(Mutex<Buf>);

#[derive(Default)]
struct Buf {
    samples: VecDeque<f32>,
    rate: u32,
    at: Option<Instant>,
}

impl Scope {
    pub fn push(&self, mono: &[f32], rate: u32) {
        let mut b = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if b.rate != rate {
            b.samples.clear();
            b.rate = rate;
        }
        b.samples.extend(mono);
        let extra = b.samples.len().saturating_sub(WINDOW);
        b.samples.drain(..extra);
        b.at = Some(Instant::now());
    }

    /// The last [`WINDOW`] samples and their rate, unless none came lately.
    pub fn latest(&self) -> Option<(Vec<f32>, u32)> {
        let b = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if b.at.is_none_or(|t| t.elapsed() > STALE) || b.samples.is_empty() {
            return None;
        }
        let from = b.samples.len().saturating_sub(WINDOW);
        Some((b.samples.range(from..).copied().collect(), b.rate))
    }
}

/// A source that copies what it gives to a [`Scope`] on the way.
pub struct Tap<S> {
    inner: S,
    scope: Arc<Scope>,
    chunk: Vec<f32>,
    sum: f32,
    /// Samples of the frame being summed so far.
    n: u16,
}

impl<S: Source> Tap<S> {
    pub fn new(inner: S, scope: Arc<Scope>) -> Tap<S> {
        Tap { inner, scope, chunk: Vec::with_capacity(512), sum: 0.0, n: 0 }
    }
}

impl<S: Source> Iterator for Tap<S> {
    type Item = Sample;

    fn next(&mut self) -> Option<Sample> {
        let s = self.inner.next()?;
        self.sum += s;
        self.n += 1;
        let channels = self.inner.channels().get();
        if self.n >= channels {
            self.chunk.push(self.sum / channels as f32);
            self.sum = 0.0;
            self.n = 0;
            if self.chunk.len() >= 256 {
                self.scope.push(&self.chunk, self.inner.sample_rate().get());
                self.chunk.clear();
            }
        }
        Some(s)
    }
}

impl<S: Source> Source for Tap<S> {
    fn current_span_len(&self) -> Option<usize> {
        self.inner.current_span_len()
    }
    fn channels(&self) -> ChannelCount {
        self.inner.channels()
    }
    fn sample_rate(&self) -> SampleRate {
        self.inner.sample_rate()
    }
    fn total_duration(&self) -> Option<Duration> {
        self.inner.total_duration()
    }
    fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
        self.inner.try_seek(pos)
    }
}

/// An FFT of `re` + i`im` in place (their length a power of two).
fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -std::f32::consts::TAU / len as f32;
        let (wr, wi) = (ang.cos(), ang.sin());
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0f32, 0.0f32);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let tr = re[b] * cr - im[b] * ci;
                let ti = re[b] * ci + im[b] * cr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                (cr, ci) = (cr * wr - ci * wi, cr * wi + ci * wr);
            }
        }
        len <<= 1;
    }
}

/// The lowest and highest frequencies shown, as cava's defaults.
const LOW: f32 = 50.0;
const HIGH: f32 = 10_000.0;

/// The power spectrum of the last `n` of `samples` (Hann windowed),
/// scaled so a tone of amplitude 1 has a power of 1 whatever `n` is.
fn power(samples: &[f32], n: usize) -> Vec<f32> {
    let mut re = vec![0.0f32; n];
    let mut im = vec![0.0f32; n];
    let offset = n.saturating_sub(samples.len());
    for (i, s) in samples.iter().rev().take(n).rev().enumerate() {
        let k = offset + i;
        let hann = 0.5 - 0.5 * (std::f32::consts::TAU * k as f32 / (n - 1) as f32).cos();
        re[k] = s * hann;
    }
    fft(&mut re, &mut im);
    let scale = 16.0 / (n as f32 * n as f32);
    (0..n / 2).map(|k| (re[k] * re[k] + im[k] * im[k]) * scale).collect()
}

/// The loudness of `bars` bands of `samples` (at `rate` per second),
/// spaced logarithmically from [`LOW`] to [`HIGH`], unscaled: the root of
/// the energy in each.
pub fn bands(samples: &[f32], rate: u32, bars: usize) -> Vec<f32> {
    let long = power(samples, WINDOW);
    let short = power(samples, SHORT);
    let edge = |i: usize| LOW * (HIGH / LOW).powf(i as f32 / bars as f32);
    (0..bars)
        .map(|i| {
            let centre = (edge(i) * edge(i + 1)).sqrt();
            let spectrum = if centre < BASS { &long } else { &short };
            let n = spectrum.len() * 2;
            let bin = |f: f32| ((f * n as f32 / rate.max(1) as f32).round() as usize).clamp(1, n / 2 - 1);
            let (a, b) = (bin(edge(i)), bin(edge(i + 1)).max(bin(edge(i)) + 1));
            let energy: f32 = spectrum[a..b].iter().sum();
            // Higher bands hold less energy for the same loudness heard: lift them.
            energy.sqrt() * (centre / LOW).powf(0.25)
        })
        .collect()
}

/// The bars as they move, frame after frame.
pub struct Cava {
    pub bars: Vec<f32>,
    speed: Vec<f32>,
    /// What scales the bands to bars of at most 1 (cava's autosens).
    sensitivity: f32,
}

impl Default for Cava {
    fn default() -> Cava {
        Cava { bars: vec![], speed: vec![], sensitivity: 1.0 }
    }
}

/// How fast bars fall, in bar heights per second per second.
const GRAVITY: f32 = 9.0;

impl Cava {
    /// The bars after `dt` seconds of the sound `latest` (none: silence).
    pub fn update(&mut self, latest: Option<(Vec<f32>, u32)>, count: usize, dt: f32) {
        if self.bars.len() != count {
            self.bars = vec![0.0; count];
            self.speed = vec![0.0; count];
        }
        let target: Vec<f32> = match &latest {
            Some((samples, rate)) => {
                let mut t: Vec<f32> = bands(samples, *rate, count).into_iter().map(|b| b * self.sensitivity).collect();
                // Monstercat-like: each bar lifts its neighbours a little,
                // so the spectrum reads as a landscape, not as spikes.
                for i in 0..t.len() {
                    for j in 0..t.len() {
                        let d = i.abs_diff(j) as i32;
                        if d > 0 {
                            let lifted = t[i] / 1.6f32.powi(d);
                            if lifted > t[j] {
                                t[j] = lifted;
                            }
                        }
                    }
                }
                let top = t.iter().copied().fold(0.0, f32::max);
                if top > 1.0 {
                    self.sensitivity *= 0.97f32.powf(top.min(4.0));
                } else if top > 0.05 {
                    self.sensitivity *= 1.0 + 0.4 * dt;
                }
                t.into_iter().map(|v| v.min(1.0)).collect()
            }
            None => vec![0.0; count],
        };
        for i in 0..count {
            if target[i] >= self.bars[i] {
                self.bars[i] = target[i];
                self.speed[i] = 0.0;
            } else {
                self.speed[i] += GRAVITY * dt;
                self.bars[i] = (self.bars[i] - self.speed[i] * dt).max(target[i]).max(0.0);
            }
        }
    }

    /// Whether any bar still shows (falling, after the sound stopped).
    pub fn moving(&self) -> bool {
        self.bars.iter().any(|b| *b > 0.001)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f32, rate: u32) -> Vec<f32> {
        (0..WINDOW).map(|i| (std::f32::consts::TAU * freq * i as f32 / rate as f32).sin()).collect()
    }

    #[test]
    fn a_tone_lights_the_band_of_its_pitch() {
        for (freq, rate) in [(60.0, 44_100), (100.0, 44_100), (440.0, 44_100), (1000.0, 48_000), (5000.0, 44_100)] {
            let b = bands(&sine(freq, rate), rate, 30);
            let loudest = b.iter().enumerate().max_by(|x, y| x.1.total_cmp(y.1)).unwrap().0;
            let expected = ((freq / LOW).ln() / (HIGH / LOW).ln() * 30.0) as usize;
            assert!(loudest.abs_diff(expected) <= 1, "{freq} Hz lit band {loudest}, not {expected}: {b:?}");
        }
    }

    #[test]
    fn bars_rise_at_once_fall_slowly_and_fit() {
        let mut c = Cava::default();
        let loud: Vec<f32> = sine(440.0, 44_100).iter().map(|s| s * 0.8).collect();
        for _ in 0..200 {
            c.update(Some((loud.clone(), 44_100)), 20, 1.0 / 60.0);
        }
        let top = c.bars.iter().copied().fold(0.0, f32::max);
        assert!(top > 0.5 && top <= 1.0, "{:?}", c.bars);
        c.update(None, 20, 1.0 / 60.0);
        let after = c.bars.iter().copied().fold(0.0, f32::max);
        assert!(after > 0.8 * top && after < top, "falls slowly: {top} then {after}");
        for _ in 0..60 {
            c.update(None, 20, 1.0 / 60.0);
        }
        assert!(!c.moving());
    }
}

#[cfg(test)]
mod tuning {
    use super::*;

    /// `APPLE_SONG=/path/to.mp3 cargo test tuning -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn print_bars_of_a_song() {
        let path = std::env::var("APPLE_SONG").unwrap();
        let dec = rodio::Decoder::try_from(std::fs::File::open(path).unwrap()).unwrap();
        let ch = dec.channels().get() as usize;
        let rate = dec.sample_rate().get();
        let all: Vec<f32> = dec.collect();
        let mono: Vec<f32> = all.chunks(ch).map(|c| c.iter().sum::<f32>() / ch as f32).collect();
        let mut c = Cava::default();
        let step = rate as usize / 60;
        let mut t = 0;
        let mut frame = 0;
        while t + WINDOW < mono.len() && frame < 60 * 70 {
            c.update(Some((mono[t..t + WINDOW].to_vec(), rate)), 36, 1.0 / 60.0);
            if frame % 300 == 299 {
                let line: String = c.bars.iter().map(|b| [' ', '▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'][(b * 8.0).round() as usize]).collect();
                println!("{:>3}s |{line}| sens {:.3}", frame / 60, c.sensitivity);
            }
            t += step;
            frame += 1;
        }
    }
}
