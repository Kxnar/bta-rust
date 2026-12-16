//! Binaural rendering at the measurement rate, after pitch conversion.
//! default.mhr is the unmodified OpenAL Soft 1.23.1 Default HRTF dataset.
//! https://github.com/kcat/openal-soft/blob/1.23.1/hrtf/Default%20HRTF.mhr
//! KEMAR measurements by Bill Gardner and Keith Martin, MIT Media Laboratory,
//! copyright 1994. https://sound.media.mit.edu/resources/KEMAR.html

use super::Pan;
use rodio::{Source, source::UniformSourceIterator};
use std::time::Duration;

const DATA: &[u8; 159841] = include_bytes!("default.mhr");
// Outside atan2's range so a source straight ahead remains distinct from a local one.
pub(super) const LOCAL: [f32; 2] = [std::f32::consts::TAU, 0.];
pub(super) const RATE: u32 = 48_000;
const TAPS: usize = 64;
const RING: usize = 128;
// Fixed MinPHR03 header, one distance field, 19 elevation rows, 828 responses.
const COUNTS: &[u8] = DATA.split_at(18).1.split_at(19).0;
const DELAYS: usize = 37 + 828 * TAPS * 3;

struct Ear {
    taps: [f32; TAPS],
    delay: usize,
}

impl Ear {
    // MinPHR03 stores a single ear. Mirror the azimuth for the other ear.
    // Interpolate across the two nearest elevations and their azimuth grids.
    fn new(azimuth: f32, elevation: f32) -> Self {
        let row = ((elevation / std::f32::consts::PI + 0.5) * 18.).clamp(0., 18.);
        let turn = (azimuth / std::f32::consts::TAU).rem_euclid(1.);
        let mut taps = [0.; TAPS];
        let mut delay = 0.;
        let lo = row as usize;
        let mut base = COUNTS[..lo].iter().map(|&n| n as usize).sum::<usize>();
        for (i, &count) in COUNTS[lo..].iter().take(2).enumerate() {
            let weight = if i == 0 {
                1. - row.fract()
            } else {
                row.fract()
            };
            let col = turn * f32::from(count);
            for (j, factor) in [1. - col.fract(), col.fract()].into_iter().enumerate() {
                let w = weight * factor;
                if w == 0. {
                    continue;
                }
                let index = base + (col as usize + j) % count as usize;
                delay += w * f32::from(DATA[DELAYS + index]);
                let offset = 37 + index * TAPS * 3;
                for (tap, bytes) in taps.iter_mut().zip(DATA[offset..].as_chunks::<3>().0) {
                    let value = i32::from_le_bytes([0, bytes[0], bytes[1], bytes[2]]);
                    *tap += w * (value as f32 / 2147483648.);
                }
            }
            base += count as usize;
        }
        Self {
            taps,
            delay: (delay * 0.25).round_ties_even() as usize,
        }
    }

    fn add(&self, buffer: &mut [f32; RING], cursor: usize, sample: f32) {
        let start = (cursor + self.delay) % RING;
        let (before, after) = buffer.split_at_mut(start);
        let n = after.len().min(TAPS);
        for (out, tap) in after[..n].iter_mut().zip(&self.taps[..n]) {
            *out += sample * tap;
        }
        for (out, tap) in before.iter_mut().zip(&self.taps[n..]) {
            *out += sample * tap;
        }
    }
}

pub(super) struct Headphones<S: Source> {
    input: UniformSourceIterator<S>,
    pan: Option<Pan>,
    angles: [f32; 2],
    ears: [Ear; 2],
    pending: [[f32; RING]; 2],
    cursor: usize,
    right: Option<f32>,
    tail: usize,
}

impl<S: Source> Headphones<S> {
    pub(super) fn new(source: S, pan: Option<Pan>) -> Self {
        let channels = source.channels();
        let angles = pan.as_ref().map_or(LOCAL, Pan::get);
        // A stereo recording plays through virtual speakers at +/-30 degrees.
        let [az, el] = if channels == 2 {
            [-std::f32::consts::FRAC_PI_6, 0.]
        } else {
            angles
        };
        Self {
            input: UniformSourceIterator::new(source, channels, RATE),
            pan,
            angles,
            ears: [Ear::new(az, el), Ear::new(-az, el)],
            pending: [[0.; RING]; 2],
            cursor: 0,
            right: None,
            tail: 0,
        }
    }
}

impl<S: Source> Iterator for Headphones<S> {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if let Some(right) = self.right.take() {
            return Some(right);
        }
        let i = self.cursor;
        if let Some(left) = self.input.next() {
            let stereo = self.input.channels() == 2;
            let right = if stereo {
                self.input.next().unwrap_or(0.)
            } else {
                0.
            };
            if left != 0. || right != 0. {
                self.tail = RING;
                if let Some(pan) = &self.pan {
                    let [az, el] = pan.get();
                    if self.angles != [az, el] {
                        self.angles = [az, el];
                        self.ears = [Ear::new(az, el), Ear::new(-az, el)];
                    }
                }
                for (ear, buffer) in self.pending.iter_mut().enumerate() {
                    self.ears[ear].add(buffer, i, left);
                    if stereo {
                        self.ears[1 - ear].add(buffer, i, right);
                    }
                }
            }
        } else if self.tail == 0 {
            return None;
        }
        self.tail = self.tail.saturating_sub(1);
        self.cursor = (i + 1) % RING;
        self.right = Some(std::mem::take(&mut self.pending[1][i]));
        Some(std::mem::take(&mut self.pending[0][i]))
    }
}

impl<S: Source> Source for Headphones<S> {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> u16 {
        2
    }
    fn sample_rate(&self) -> u32 {
        RATE
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}
