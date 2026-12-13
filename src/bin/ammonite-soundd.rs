//! ammonite-soundd: tiny 3-channel (FL, FR, FC) event-sound mixer and mouse
//! air-whoosh synthesizer for the Ammonite desktop.
//!
//! Screen triangle: FL = top-left, FR = top-right, FC = bottom-center.
//! Sounds are placed with equal-power barycentric weights
//! (FL^2 + FR^2 + FC^2 = 1), a small inter-channel delay (ITD feel) and a
//! vertical tone tilt (airier up top, warmer at the bottom) so the vertical
//! axis still reads when PipeWire downmixes FC into a stereo pair.
//!
//! Input: datagrams on $XDG_RUNTIME_DIR/ammonite-soundd.sock, one command per line:
//!   play <event-name> <x -1..1> <y 0..1>
//!   ptr <px> <py> <mon-x> <mon-y> <mon-w> <mon-h>
//!   cfg key=value ...   (enabled theme vol spatial whoosh intensity tone invlr invud)
//! Output: one long-lived pw-cat stream (48 kHz f32, FL,FR,FC), closed after
//! 3 s of silence so the sink can suspend.
//! SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::HashMap;
use std::io::Write;
use std::os::unix::io::AsRawFd;
use std::os::unix::net::UnixDatagram;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

const SR: f32 = 48000.0;
const CH: usize = 3;
const BLOCK: usize = 128;
const MAX_ITD_S: f32 = 0.00045;
/// Whoosh tone 0..1 -> cutoff multiplier: 0.5 at 0 (deep velvet), 1.0 at
/// the 0.35 default (smooth neutral air), 1.6 at 1 (brighter breeze).
pub fn tone_mult(tone: f32) -> f32 {
    let t = tone.clamp(0.0, 1.0);
    if t < 0.35 {
        0.5 + (t / 0.35) * 0.5
    } else {
        1.0 + ((t - 0.35) / 0.65) * 0.6
    }
}
const RING: usize = 64;
/// One-pole high-pass coefficient for 120 Hz at 48 kHz.
const HP_A: f32 = 0.01558;
const PI: f32 = std::f32::consts::PI;

#[derive(Clone, Copy, Debug)]
pub struct Gains {
    pub fl: f32,
    pub fr: f32,
    pub fc: f32,
    pub dl: usize,
    pub dr: usize,
    pub dc: usize,
    /// 1.0 at the top edge, 0.0 at the bottom.
    pub top: f32,
}

/// x: -1 (left) .. +1 (right); y: 0 (top) .. 1 (bottom), already inverted as configured.
pub fn tri_gains(x: f32, y: f32) -> Gains {
    let x = x.clamp(-1.0, 1.0);
    let y = y.clamp(0.0, 1.0);
    let theta = (x + 1.0) * std::f32::consts::FRAC_PI_4;
    let top = (1.0 - y).sqrt();
    let itd = MAX_ITD_S * SR;
    let base_top = itd * 0.5 * y;
    Gains {
        fl: top * theta.cos(),
        fr: top * theta.sin(),
        fc: y.sqrt(),
        dl: (base_top + itd * x.max(0.0)).round() as usize,
        dr: (base_top + itd * (-x).max(0.0)).round() as usize,
        dc: (itd * 0.5 * (1.0 - y)).round() as usize,
        top: 1.0 - y,
    }
}

/// Vertical tone tilt: brighter near the top, warmer near the bottom.
pub fn tilt(pcm: &[f32], top: f32) -> Vec<f32> {
    let a = 1.0 - (-2.0 * PI * 1200.0 / SR).exp();
    let lo_g = 0.8 + 0.3 * (1.0 - top);
    let hi_g = 0.85 + 0.35 * top;
    let mut lp = 0.0f32;
    pcm.iter()
        .map(|&x| {
            lp += (x - lp) * a;
            lp * lo_g + (x - lp) * hi_g
        })
        .collect()
}

pub fn soft(x: f32) -> f32 {
    let a = x.abs();
    if a <= 0.8 {
        x
    } else {
        x.signum() * (0.8 + 0.18 * ((a - 0.8) / 0.18).tanh())
    }
}

#[derive(Clone, Debug)]
pub struct Cfg {
    pub enabled: bool,
    pub theme: String,
    pub vol: f32,
    pub spatial: bool,
    pub whoosh: bool,
    pub intensity: f32,
    pub tone: f32,
    pub style: MotionStyle,
    pub inv_lr: bool,
    pub inv_ud: bool,
}

impl Default for Cfg {
    fn default() -> Self {
        Cfg { enabled: true, theme: "cherokee".into(), vol: 0.7, spatial: true, whoosh: true, intensity: 0.5, tone: 0.35, style: MotionStyle::Birds, inv_lr: false, inv_ud: false }
    }
}

impl Cfg {
    pub fn set(&mut self, k: &str, v: &str) {
        let v = v.trim().trim_matches('\'');
        let b = v == "1" || v == "true";
        let f = v.parse::<f32>().ok();
        match k {
            "enabled" => self.enabled = b,
            "theme" => self.theme = v.to_string(),
            "vol" | "volume" => {
                if let Some(f) = f {
                    self.vol = f.clamp(0.0, 1.0)
                }
            }
            "spatial" | "spatial-panning" => self.spatial = b,
            "whoosh" | "mouse-whoosh-enabled" => self.whoosh = b,
            "intensity" | "mouse-whoosh-intensity" => {
                if let Some(f) = f {
                    self.intensity = f.clamp(0.0, 1.0)
                }
            }
            "tone" | "mouse-whoosh-tone" => {
                if let Some(f) = f {
                    self.tone = f.clamp(0.0, 1.0)
                }
            }
            "style" | "mouse-sound-style" => self.style = MotionStyle::parse(v),
            "invlr" | "invert-lr" => self.inv_lr = b,
            "invud" | "invert-ud" => self.inv_ud = b,
            _ => {}
        }
    }
    /// Apply the spatial switch and the L/R, U/D inversions.
    pub fn place(&self, x: f32, y: f32) -> (f32, f32) {
        if !self.spatial {
            return (0.0, 0.0);
        }
        (if self.inv_lr { -x } else { x }, if self.inv_ud { 1.0 - y } else { y })
    }
    pub fn whoosh_scale(&self) -> f32 {
        if self.enabled && self.whoosh {
            self.intensity * self.vol
        } else {
            0.0
        }
    }
    pub fn theme_dir(&self) -> &str {
        match self.theme.as_str() {
            "cherokee" => "ammonite-cherokee",
            "platinum" => "ammonite-platinum",
            "yaru" => "Yaru",
            "freedesktop" => "freedesktop",
            t => t,
        }
    }
}

pub struct Voice {
    pcm: Arc<Vec<f32>>,
    pos: usize,
    g: Gains,
    gain: f32,
}

impl Voice {
    #[inline]
    fn at(&self, i: usize, d: usize) -> f32 {
        if i < d {
            0.0
        } else {
            *self.pcm.get(i - d).unwrap_or(&0.0)
        }
    }
}

pub enum Msg {
    Voice(Voice),
    Ptr { x: f32, y: f32, speed: f32 },
    Whoosh(f32, f32),
    Style(MotionStyle),
    Reload,
}

/// Mouse motion sound styles. Add new styles here (and to the schema choices
/// and the Sounds panel list) to extend the themeable motion sound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MotionStyle {
    Birds,
    Harmonic,
    Wind,
}

impl MotionStyle {
    pub fn parse(s: &str) -> MotionStyle {
        match s.trim().trim_matches('\'') {
            "wind" => MotionStyle::Wind,
            "harmonic" => MotionStyle::Harmonic,
            _ => MotionStyle::Birds,
        }
    }
}

/// Soft air: brown/pink noise through a gentle, non-resonant filter (two
/// cascaded one-pole low-passes at 12 dB/oct plus a one-pole high-pass at
/// 120 Hz), whose gain and cutoff follow cursor speed (fast attack, ~120 ms
/// release), placed on the screen triangle at the cursor position. The tone
/// control (0 = deep velvet air .. 1 = brighter breeze) scales the cutoff.
/// 0.2.0 used a resonant band-pass on pink/white noise, which sounded like
/// chalk on a board.
/// One songbird syllable (Birds style).
#[derive(Clone, Copy)]
struct Chirp {
    wait: u32,
    t: u32,
    len: u32,
    att: f32,
    rel: f32,
    f0: f32,
    f1: f32,
    amp: f32,
    vib: f32,
    phase: f32,
    vphase: f32,
    g: Gains,
}

/// One of the twelve flock members.
#[derive(Clone, Copy)]
struct BirdKind {
    pitch: f32,
    /// 0 up "question", 1 down "sigh", 2 "dee-do" two notes, 3 warble/trill, 4 short "tsip"
    shape: u8,
    vib: f32,
    dur: f32,
}

const FLOCK: [BirdKind; 13] = [
    BirdKind { pitch: 0.72, shape: 1, vib: 18.0, dur: 0.085 },
    BirdKind { pitch: 0.78, shape: 2, vib: 20.0, dur: 0.070 },
    BirdKind { pitch: 0.84, shape: 0, vib: 22.0, dur: 0.075 },
    BirdKind { pitch: 0.90, shape: 3, vib: 30.0, dur: 0.080 },
    BirdKind { pitch: 0.96, shape: 4, vib: 24.0, dur: 0.040 },
    BirdKind { pitch: 1.02, shape: 0, vib: 26.0, dur: 0.065 },
    BirdKind { pitch: 1.08, shape: 2, vib: 21.0, dur: 0.060 },
    BirdKind { pitch: 1.14, shape: 1, vib: 19.0, dur: 0.075 },
    BirdKind { pitch: 1.20, shape: 3, vib: 34.0, dur: 0.070 },
    BirdKind { pitch: 1.26, shape: 4, vib: 28.0, dur: 0.038 },
    BirdKind { pitch: 1.32, shape: 0, vib: 32.0, dur: 0.055 },
    BirdKind { pitch: 1.38, shape: 3, vib: 36.0, dur: 0.065 },
    BirdKind { pitch: 1.00, shape: 2, vib: 23.0, dur: 0.068 },
];

/// Birds style state: a lively 13-bird flock chattering across the screen
/// triangle, driven by pointer travel.
pub struct Birds {
    chirps: Vec<Chirp>,
    travel: f32,
    lx: f32,
    ly: f32,
    since_lead: u32,
    rng: u32,
    next_bird: usize,
    speed: f32,
    /// Syllables started (for tests).
    pub started: u32,
}

impl Default for Birds {
    fn default() -> Self {
        Birds { chirps: vec![], travel: 0.0, lx: 0.0, ly: 0.5, since_lead: SR as u32, rng: 0x2545_F491, next_bird: 0, speed: 0.0, started: 0 }
    }
}

impl Birds {
    fn rnd(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        self.rng as f32 / u32::MAX as f32
    }
    fn active(&self) -> bool {
        !self.chirps.is_empty()
    }
    /// Tone -> base register: 0.0 ~1.0-1.7 kHz, 0.35 ~1.5-2.6 kHz, 1.0 ~2.2-3.6 kHz.
    fn base(tone: f32) -> f32 {
        let t = tone.clamp(0.0, 1.0);
        if t < 0.35 { 1000.0 * (1500.0f32 / 1000.0).powf(t / 0.35) } else { 1500.0 * (2200.0f32 / 1500.0).powf((t - 0.35) / 0.65) }
    }
    #[allow(clippy::too_many_arguments)]
    fn note(&mut self, wait_s: f32, dur_s: f32, f0: f32, f1: f32, amp: f32, x: f32, y: f32, vib: f32, depth: f32, r: f32) {
        if self.chirps.len() >= 24 {
            return;
        }
        self.chirps.push(Chirp {
            wait: (wait_s.max(0.0) * SR) as u32,
            t: 0,
            len: (dur_s * SR) as u32,
            att: (0.006 + 0.006 * r) * SR,
            rel: (0.014 + 0.018 * r) * SR,
            f0,
            f1,
            amp,
            vib,
            phase: 0.0,
            vphase: depth, // reused: vibrato/warble depth for this syllable
            g: tri_gains(x, y),
        });
    }
    /// Schedule one flock member's call at (x, y), starting after wait_s.
    fn call(&mut self, bird: usize, wait_s: f32, base: f32, amp: f32, x: f32, y: f32) {
        let k = FLOCK[bird % 13];
        let r: Vec<f32> = (0..4).map(|_| self.rnd()).collect();
        let f = base * k.pitch * (0.97 + 0.06 * r[0]);
        let dur = (k.dur * (0.92 + 0.16 * r[1])).clamp(0.038, 0.085);
        match k.shape {
            0 => self.note(wait_s, dur, f, f * (1.18 + 0.1 * r[2]), amp, x, y, k.vib, 0.012, r[3]),
            1 => self.note(wait_s, dur, f * 1.12, f * 0.86, amp, x, y, k.vib, 0.012, r[3]),
            2 => {
                self.note(wait_s, dur * 0.55, f * 1.12, f * 1.1, amp, x, y, k.vib, 0.01, r[3]);
                self.note(wait_s + dur * 0.55 + 0.025, dur * 0.6, f * 0.9, f * 0.86, amp * 0.85, x, y, k.vib, 0.01, r[2]);
            }
            3 => self.note(wait_s, dur, f, f * 1.04, amp * 0.9, x, y, k.vib, 0.05, r[3]),
            _ => self.note(wait_s, dur, f * 0.95, f * 1.25, amp * 0.8, x, y, k.vib, 0.008, r[3]),
        }
    }
    /// Pointer moved: accumulate travel; after a little travel (and a short gap
    /// that tightens with speed) a lead bird calls near the cursor and 2-4
    /// flockmates answer from around it and across the triangle.
    fn moved(&mut self, x: f32, y: f32, speed: f32, level: f32, tone: f32) {
        let d = ((x - self.lx) * 0.5).hypot(y - self.ly);
        self.lx = x;
        self.ly = y;
        self.speed = speed;
        if speed < 0.08 || level <= 0.0 {
            return;
        }
        self.travel += d;
        let sn = (speed / 3.0).clamp(0.0, 1.0);
        let need = 0.035 - 0.015 * sn;
        let cooldown = 0.24 - 0.09 * sn;
        if self.travel < need || (self.since_lead as f32) < cooldown * SR {
            return;
        }
        self.travel = 0.0;
        self.since_lead = 0;
        let base = Self::base(tone);
        let amp = (level * 2.0).min(1.0) * 0.26;
        let lead = self.next_bird;
        self.next_bird = (self.next_bird + 1) % 13;
        let jx = x + (self.rnd() - 0.5) * 0.1;
        let jy = y + (self.rnd() - 0.5) * 0.1;
        self.call(lead, 0.0, base, amp, jx.clamp(-1.0, 1.0), jy.clamp(0.0, 1.0));
        let n = 2 + (self.rnd() * 2.0) as usize;
        for i in 0..n.min(4) {
            let bird = self.next_bird;
            self.next_bird = (self.next_bird + 1) % 13;
            let delay = 0.035 + 0.205 * self.rnd();
            let (bx, by) = if i % 2 == 0 {
                // near the cursor
                (x + (self.rnd() - 0.5) * 0.7, y + (self.rnd() - 0.5) * 0.5)
            } else {
                // anywhere across the triangle
                (self.rnd() * 2.0 - 1.0, self.rnd())
            };
            let a = amp * (0.55 + 0.25 * self.rnd());
            self.call(bird, delay, base, a, bx.clamp(-1.0, 1.0), by.clamp(0.0, 1.0));
        }
    }
    fn render(&mut self, out: &mut [f32]) {
        self.since_lead = self.since_lead.saturating_add(BLOCK as u32);
        for c in self.chirps.iter_mut() {
            for i in 0..BLOCK {
                if c.wait > 0 {
                    c.wait -= 1;
                    continue;
                }
                if c.t == 0 {
                    self.started += 1;
                }
                if c.t >= c.len {
                    break;
                }
                let t = c.t as f32;
                let u = t / c.len as f32;
                let depth = c.vphase;
                // vphase holds depth; vibrato phase derived from sample index
                let vib = (2.0 * PI * c.vib * t / SR).sin();
                let f = c.f0 * (c.f1 / c.f0).powf(u) * (1.0 + depth * vib);
                c.phase += 2.0 * PI * f / SR;
                if c.phase > 2.0 * PI {
                    c.phase -= 2.0 * PI;
                }
                let left = (c.len - c.t) as f32;
                let ea = if t < c.att { 0.5 - 0.5 * (PI * t / c.att).cos() } else { 1.0 };
                let er = if left < c.rel { 0.5 - 0.5 * (PI * left / c.rel).cos() } else { 1.0 };
                let e = ea * er * c.amp;
                let s = (c.phase.sin() + 0.12 * (2.0 * c.phase).sin()) * e;
                out[i * CH] += s * c.g.fl;
                out[i * CH + 1] += s * c.g.fr;
                out[i * CH + 2] += s * c.g.fc;
                c.t += 1;
            }
        }
        self.chirps.retain(|c| c.wait > 0 || c.t < c.len);
    }
}

pub struct Whoosh {
    seed: u32,
    brown: f32,
    lp1: f32,
    lp2: f32,
    hp: f32,
    pub tone: f32,
    gain: f32,
    target: f32,
    fc: f32,
    fct: f32,
    x: f32,
    y: f32,
    tx: f32,
    ty: f32,
    pub scale: f32,
    pub style: MotionStyle,
    // Harmonic style: continuous phases, smoothed speed and style crossfade.
    ph: [f32; 3],
    spd: f32,
    spd_t: f32,
    mix_h: f32,
    birds: Birds,
    cont: f32,
    last_ptr: u64,
    ring: [f32; RING],
    wp: usize,
}

impl Default for Whoosh {
    fn default() -> Self {
        Whoosh { seed: 0x9E37_79B9, brown: 0.0, lp1: 0.0, lp2: 0.0, hp: 0.0, tone: 0.35, style: MotionStyle::Birds, ph: [0.0; 3], spd: 0.0, spd_t: 0.0, mix_h: 1.0, birds: Birds::default(), cont: 0.0, gain: 0.0, target: 0.0, fc: 300.0, fct: 300.0, x: 0.0, y: 0.0, tx: 0.0, ty: 0.0, scale: 0.0, last_ptr: 0, ring: [0.0; RING], wp: 0 }
    }
}

impl Whoosh {
    pub fn active(&self) -> bool {
        // In Birds mode the continuous envelope is muted, so only chirps (or a
        // short crossfade from another style) keep the motion sound active.
        if self.style == MotionStyle::Birds {
            return self.birds.active() || (self.cont > 1e-3 && (self.gain > 1e-4 || self.target > 0.0));
        }
        self.gain > 1e-4 || self.target > 0.0 || self.birds.active()
    }
    pub fn set_ptr(&mut self, x: f32, y: f32, speed: f32, now: u64) {
        if self.style == MotionStyle::Birds {
            self.birds.moved(x, y, speed, self.scale, self.tone);
        }
        if !self.active() {
            self.x = x;
            self.y = y;
        }
        self.tx = x;
        self.ty = y;
        let s = ((speed - 0.08) / 2.5).clamp(0.0, 1.0);
        self.target = self.scale * 0.5 * s.powf(0.7);
        self.fct = 250.0 + 3200.0 * (speed / 3.0).clamp(0.0, 1.0);
        self.spd_t = (speed / 3.0).clamp(0.0, 1.0);
        self.last_ptr = now;
    }
    fn noise(&mut self) -> f32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        let w = (self.seed as f32 / u32::MAX as f32) * 2.0 - 1.0;
        // Leaky integrator: brown noise (-6 dB/oct), naturally soft, no hiss.
        self.brown = 0.996 * self.brown + w * 0.09;
        self.brown
    }
    /// Harmonic style: noise-free glass-harp / singing-bowl tone. Fundamental
    /// sine + gentle 2nd harmonic + very faint 3rd and 5th, with continuous
    /// phase. The tone control sets the base register (~220 Hz at 0.0, ~330 Hz
    /// at 0.35, ~580 Hz at 1.0); pitch lifts smoothly up to a fifth as speed
    /// rises. Loudness comes from the shared kinematics envelope (self.gain).
    fn harmonic(&mut self) -> f32 {
        self.spd += (self.spd_t - self.spd) * (1.0 - (-1.0 / (0.08 * SR)).exp());
        let t = self.tone.clamp(0.0, 1.0);
        let base = if t < 0.35 { 220.0 * (330.0f32 / 220.0).powf(t / 0.35) } else { 330.0 * (580.0f32 / 330.0).powf((t - 0.35) / 0.65) };
        let f0 = base * (1.0 + 0.5 * self.spd);
        let warmth = 1.0 - t;
        let (a2, a3, a5) = (0.18 + 0.22 * warmth, 0.05 + 0.05 * warmth, 0.02 + 0.04 * t);
        let ratios = [1.0f32, 2.0, 3.0];
        for k in 0..3 {
            self.ph[k] += 2.0 * PI * f0 * ratios[k] / SR;
            if self.ph[k] > 2.0 * PI {
                self.ph[k] -= 2.0 * PI;
            }
        }
        let ph5 = 5.0 * self.ph[0];
        let s = self.ph[0].sin() + a2 * self.ph[1].sin() + a3 * self.ph[2].sin() + a5 * ph5.sin();
        let shimmer = 1.0 + 0.08 * (2.0 * PI * 4.5 * self.ph[0] / (2.0 * PI * f0)).sin();
        s / (1.0 + a2 + a3 + a5) * shimmer * self.gain * 0.9
    }
    pub fn render(&mut self, out: &mut [f32], clock: u64) {
        if clock.saturating_sub(self.last_ptr) > (0.06 * SR) as u64 {
            self.target = 0.0;
        }
        if !self.active() {
            if self.gain != 0.0 {
                self.gain = 0.0;
                self.lp1 = 0.0;
                self.lp2 = 0.0;
                self.hp = 0.0;
                self.ring = [0.0; RING];
                self.spd = 0.0;
                self.spd_t = 0.0;
            }
            // Pending or sounding chirps still play out (and the lead timer runs).
            self.birds.render(out);
            return;
        }
        let k = 1.0 - (-(BLOCK as f32) / (0.03 * SR)).exp();
        self.x += (self.tx - self.x) * k;
        self.y += (self.ty - self.y) * k;
        let g = tri_gains(self.x, self.y);
        let att = 1.0 - (-1.0 / (0.012 * SR)).exp();
        let rel = 1.0 - (-1.0 / (0.12 * SR)).exp();
        let fck = 1.0 - (-1.0 / (0.02 * SR)).exp();
        let tone = 1.25 - 0.45 * self.y;
        for i in 0..BLOCK {
            let c = if self.target > self.gain { att } else { rel };
            self.gain += (self.target - self.gain) * c;
            self.fc += (self.fct * tone - self.fc) * fck;
            // Same cutoff curve as before (kinematics untouched), scaled by tone.
            let fc = (self.fc * tone_mult(self.tone)).clamp(80.0, 9000.0);
            let a = 1.0 - (-2.0 * PI * fc / SR).exp();
            let w = self.noise() * 6.0;
            self.lp1 += (w - self.lp1) * a;
            self.lp2 += (self.lp1 - self.lp2) * a;
            self.hp += (self.lp2 - self.hp) * HP_A;
            let y = (self.lp2 - self.hp) * (fc / 900.0).sqrt();
            let wind = y.tanh() * self.gain;
            let harm = self.harmonic();
            let mt = if self.style == MotionStyle::Harmonic { 1.0 } else { 0.0 };
            let ct = if self.style == MotionStyle::Birds { 0.0 } else { 1.0 };
            self.cont += (ct - self.cont) * 0.004;
            self.mix_h += (mt - self.mix_h) * 0.004;
            self.ring[self.wp] = (harm * self.mix_h + wind * (1.0 - self.mix_h)) * self.cont;
            let rd = |d: usize| self.ring[(self.wp + RING - d) % RING];
            out[i * CH] += rd(g.dl) * g.fl;
            out[i * CH + 1] += rd(g.dr) * g.fr;
            out[i * CH + 2] += rd(g.dc) * g.fc;
            self.wp = (self.wp + 1) % RING;
        }
        self.birds.render(out);
    }
}

#[derive(Default)]
pub struct Mixer {
    voices: Vec<Voice>,
    pub wh: Whoosh,
    clock: u64,
}

impl Mixer {
    pub fn handle(&mut self, m: Msg) {
        match m {
            Msg::Voice(v) => {
                if self.voices.len() >= 16 {
                    self.voices.remove(0);
                }
                self.voices.push(v)
            }
            Msg::Ptr { x, y, speed } => self.wh.set_ptr(x, y, speed, self.clock),
            Msg::Style(st) => self.wh.style = st,
            Msg::Reload => {}
            Msg::Whoosh(s, t) => {
                self.wh.scale = s;
                self.wh.tone = t;
            }
        }
    }
    pub fn active(&self) -> bool {
        !self.voices.is_empty() || self.wh.active()
    }
    /// Render one BLOCK of interleaved FL, FR, FC.
    pub fn render(&mut self, out: &mut [f32]) {
        out.iter_mut().for_each(|s| *s = 0.0);
        for v in &mut self.voices {
            for i in 0..BLOCK {
                let p = v.pos + i;
                out[i * CH] += v.at(p, v.g.dl) * v.g.fl * v.gain;
                out[i * CH + 1] += v.at(p, v.g.dr) * v.g.fr * v.gain;
                out[i * CH + 2] += v.at(p, v.g.dc) * v.g.fc * v.gain;
            }
            v.pos += BLOCK;
        }
        self.voices.retain(|v| v.pos < v.pcm.len() + RING);
        self.wh.render(out, self.clock);
        self.clock += BLOCK as u64;
        for s in out.iter_mut() {
            *s = soft(*s);
        }
    }
}

extern "C" {
    fn fcntl(fd: i32, cmd: i32, ...) -> i32;
}
const F_SETPIPE_SZ: i32 = 1031;

fn spawn_out() -> Option<(Child, ChildStdin)> {
    let mut child = Command::new("pw-cat")
        .args(["--playback", "--raw", "--rate", "48000", "--channels", "3", "--channel-map", "FL,FR,FC", "--format", "f32", "--latency", "15ms", "--media-role", "Event", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .map_err(|e| eprintln!("ammonite-soundd: cannot start pw-cat: {e}"))
        .ok()?;
    let stdin = child.stdin.take()?;
    // Keep the pipe small (4 KiB, about 2.7 blocks) so latency stays low.
    unsafe {
        fcntl(stdin.as_raw_fd(), F_SETPIPE_SZ, 4096i32);
    }
    Some((child, stdin))
}

fn audio_thread(rx: Receiver<Msg>) {
    let mut mx = Mixer::default();
    let mut out: Option<(Child, ChildStdin)> = None;
    let mut buf = vec![0f32; BLOCK * CH];
    let mut bytes = Vec::with_capacity(BLOCK * CH * 4);
    let mut idle = 0usize;
    let idle_limit = (3.0 * SR) as usize / BLOCK;
    loop {
        if out.is_none() && !mx.active() {
            match rx.recv() {
                Ok(m) => mx.handle(m),
                Err(_) => return,
            }
        }
        while let Ok(m) = rx.try_recv() {
            mx.handle(m);
        }
        if out.is_none() {
            if !mx.active() {
                continue;
            }
            out = spawn_out();
            if out.is_none() {
                mx.voices.clear();
                mx.wh.target = 0.0;
                mx.wh.gain = 0.0;
                std::thread::sleep(Duration::from_secs(1));
                continue;
            }
        }
        mx.render(&mut buf);
        bytes.clear();
        for s in &buf {
            bytes.extend_from_slice(&s.to_le_bytes());
        }
        let ok = out.as_mut().map(|(_, w)| w.write_all(&bytes).is_ok()).unwrap_or(false);
        idle = if mx.active() { 0 } else { idle + 1 };
        if !ok || idle > idle_limit {
            if let Some((mut c, w)) = out.take() {
                drop(w);
                std::thread::spawn(move || {
                    let _ = c.wait();
                });
            }
            idle = 0;
        }
    }
}

fn candidates(name: &str) -> Vec<String> {
    let extra: &[&str] = match name {
        "window-new" => &["service-login"],
        "window-close" => &["service-logout"],
        "bell" => &["bell-window-system", "dialog-warning"],
        "desktop-logout" => &["desktop-logoff"],
        _ => &[],
    };
    std::iter::once(name).chain(extra.iter().copied()).map(String::from).collect()
}

fn sound_roots() -> Vec<PathBuf> {
    let mut v = vec![];
    if let Ok(d) = std::env::var("XDG_DATA_HOME") {
        v.push(PathBuf::from(d).join("sounds"));
    } else if let Ok(h) = std::env::var("HOME") {
        v.push(PathBuf::from(h).join(".local/share/sounds"));
    }
    v.push("/usr/local/share/sounds".into());
    v.push("/usr/share/sounds".into());
    v
}

pub fn find_sound(theme: &str, name: &str) -> Option<PathBuf> {
    for t in [theme, "freedesktop"] {
        for root in sound_roots() {
            for sub in ["stereo", "."] {
                for ext in ["wav", "oga", "ogg"] {
                    let p = root.join(t).join(sub).join(format!("{name}.{ext}"));
                    if p.is_file() {
                        return Some(p);
                    }
                }
            }
        }
    }
    None
}

fn u16le(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}
fn u32le(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

/// Minimal WAV reader (PCM 8/16/24/32, float 32), downmixed to mono at 48 kHz.
pub fn parse_wav(b: &[u8]) -> Option<Vec<f32>> {
    if b.len() < 12 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return None;
    }
    let (mut fmt, mut ch, mut sr, mut bits) = (0u16, 0u16, 0u32, 0u16);
    let mut data: Option<&[u8]> = None;
    let mut i = 12;
    while i + 8 <= b.len() {
        let len = u32le(b, i + 4) as usize;
        let body = &b[i + 8..(i + 8 + len).min(b.len())];
        match &b[i..i + 4] {
            b"fmt " if body.len() >= 16 => {
                fmt = u16le(body, 0);
                ch = u16le(body, 2);
                sr = u32le(body, 4);
                bits = u16le(body, 14);
                if fmt == 0xFFFE && body.len() >= 26 {
                    fmt = u16le(body, 24);
                }
            }
            b"data" => data = Some(body),
            _ => {}
        }
        i += 8 + len + (len & 1);
    }
    let d = data?;
    let bps = (bits / 8) as usize;
    let frame = bps * ch as usize;
    if frame == 0 {
        return None;
    }
    let mut out = Vec::with_capacity(d.len() / frame);
    for f in d.chunks_exact(frame) {
        let mut acc = 0.0;
        for c in 0..ch as usize {
            let s = &f[c * bps..(c + 1) * bps];
            acc += match (fmt, bits) {
                (1, 8) => (s[0] as f32 - 128.0) / 128.0,
                (1, 16) => i16::from_le_bytes([s[0], s[1]]) as f32 / 32768.0,
                (1, 24) => (i32::from_le_bytes([0, s[0], s[1], s[2]]) >> 8) as f32 / 8388608.0,
                (1, 32) => i32::from_le_bytes([s[0], s[1], s[2], s[3]]) as f32 / 2147483648.0,
                (3, 32) => f32::from_le_bytes([s[0], s[1], s[2], s[3]]),
                _ => return None,
            };
        }
        out.push(acc / ch as f32);
    }
    if sr == 0 || sr == SR as u32 {
        return Some(out);
    }
    let ratio = sr as f32 / SR;
    let n = (out.len() as f32 / ratio) as usize;
    Some((0..n)
        .map(|j| {
            let p = j as f32 * ratio;
            let k = p as usize;
            let fr = p - k as f32;
            let a = out[k.min(out.len() - 1)];
            let b2 = out[(k + 1).min(out.len() - 1)];
            a + (b2 - a) * fr
        })
        .collect())
}

fn decode(p: &Path) -> Option<Vec<f32>> {
    if p.extension().map(|e| e == "wav").unwrap_or(false) {
        return parse_wav(&std::fs::read(p).ok()?);
    }
    let o = Command::new("ffmpeg")
        .args(["-v", "quiet", "-i"])
        .arg(p)
        .args(["-f", "f32le", "-ac", "1", "-ar", "48000", "-"])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !o.status.success() {
        return None;
    }
    Some(o.stdout.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect())
}

struct Server {
    tx: Sender<Msg>,
    cfg: Cfg,
    cache: HashMap<String, Option<Arc<Vec<f32>>>>,
    last: Option<(f32, f32, Instant)>,
}

impl Server {
    fn handle(&mut self, line: &str) {
        let mut it = line.split_whitespace();
        let num = |s: Option<&str>| s.and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
        match it.next() {
            Some("play") => {
                if let Some(name) = it.next() {
                    let x = num(it.next());
                    let y = num(it.next());
                    self.play(name, x, y);
                }
            }
            Some("ptr") => {
                let v: Vec<f32> = it.map(|s| s.parse().unwrap_or(0.0)).collect();
                if v.len() >= 6 && v[4] > 0.0 && v[5] > 0.0 {
                    self.ptr(v[0], v[1], v[2], v[3], v[4], v[5]);
                }
            }
            Some("reload") => {
                let old = self.cfg.theme.clone();
                read_gsettings(&mut self.cfg);
                if old != self.cfg.theme {
                    self.cache.clear();
                }
                let _ = self.tx.send(Msg::Whoosh(self.cfg.whoosh_scale(), self.cfg.tone));
                let _ = self.tx.send(Msg::Style(self.cfg.style));
            }
            Some("cfg") => {
                let old = self.cfg.theme.clone();
                for kv in it {
                    if let Some((k, v)) = kv.split_once('=') {
                        self.cfg.set(k, v);
                    }
                }
                if old != self.cfg.theme {
                    self.cache.clear();
                }
                let _ = self.tx.send(Msg::Whoosh(self.cfg.whoosh_scale(), self.cfg.tone));
                let _ = self.tx.send(Msg::Style(self.cfg.style));
            }
            _ => {}
        }
    }

    fn load(&mut self, name: &str) -> Option<Arc<Vec<f32>>> {
        if let Some(c) = self.cache.get(name) {
            return c.clone();
        }
        let theme = self.cfg.theme_dir().to_string();
        let r = candidates(name).iter().find_map(|n| find_sound(&theme, n)).and_then(|p| decode(&p)).map(Arc::new);
        self.cache.insert(name.to_string(), r.clone());
        r
    }

    fn play(&mut self, name: &str, x: f32, y: f32) {
        let Some(pcm) = self.load(name) else { return };
        let (x, y) = self.cfg.place(x, y);
        let g = tri_gains(x, y);
        let pcm = if self.cfg.spatial { Arc::new(tilt(&pcm, g.top)) } else { pcm };
        let _ = self.tx.send(Msg::Voice(Voice { pcm, pos: 0, g, gain: self.cfg.vol }));
    }

    #[allow(clippy::too_many_arguments)]
    fn ptr(&mut self, px: f32, py: f32, mx: f32, my: f32, mw: f32, mh: f32) {
        let now = Instant::now();
        let xn = (((px - mx) / mw) * 2.0 - 1.0).clamp(-1.0, 1.0);
        let yn = ((py - my) / mh).clamp(0.0, 1.0);
        let speed = match self.last {
            Some((lx, ly, t)) => {
                let dt = now.duration_since(t).as_secs_f32();
                if dt < 0.25 {
                    ((px - lx).hypot(py - ly) / mw) / dt.max(0.008)
                } else {
                    0.0
                }
            }
            None => 0.0,
        };
        self.last = Some((px, py, now));
        let (x, y) = self.cfg.place(xn, yn);
        let _ = self.tx.send(Msg::Ptr { x, y, speed });
    }
}

fn read_gsettings(cfg: &mut Cfg) {
    if let Ok(o) = Command::new("gsettings").args(["list-recursively", "com.webaugur.ammonite.sounds"]).output() {
        for line in String::from_utf8_lossy(&o.stdout).lines() {
            let mut p = line.splitn(3, ' ');
            let _ = p.next();
            if let (Some(k), Some(v)) = (p.next(), p.next()) {
                cfg.set(k, v);
            }
        }
    }
}

fn main() {
    if std::env::args().any(|a| a == "--version") {
        println!("ammonite-soundd {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    let dir = std::env::var("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
    let path = dir.join("ammonite-soundd.sock");
    let _ = std::fs::remove_file(&path);
    let sock = match UnixDatagram::bind(&path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("ammonite-soundd: cannot bind {}: {e}", path.display());
            std::process::exit(1);
        }
    };
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || audio_thread(rx));
    let mut cfg = Cfg::default();
    read_gsettings(&mut cfg);
    let _ = tx.send(Msg::Whoosh(cfg.whoosh_scale(), cfg.tone));
    let _ = tx.send(Msg::Style(cfg.style));
    // Watch GSettings directly so changes (style, tone, ...) apply even when
    // the running GNOME Shell extension is an older version.
    {
        let p = path.clone();
        std::thread::spawn(move || loop {
            let child = Command::new("gsettings").args(["monitor", "com.webaugur.ammonite.sounds"]).stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
            if let Ok(mut c) = child {
                if let Some(o) = c.stdout.take() {
                    use std::io::BufRead;
                    for line in std::io::BufReader::new(o).lines() {
                        if line.is_err() {
                            break;
                        }
                        if let Ok(s) = UnixDatagram::unbound() {
                            let _ = s.send_to(b"reload", &p);
                        }
                    }
                }
                let _ = c.wait();
            }
            std::thread::sleep(Duration::from_secs(5));
        });
    }
    let mut srv = Server { tx, cfg, cache: HashMap::new(), last: None };
    let mut buf = [0u8; 1024];
    loop {
        match sock.recv(&mut buf) {
            Ok(n) => {
                let s = String::from_utf8_lossy(&buf[..n]).into_owned();
                for line in s.lines() {
                    srv.handle(line);
                }
            }
            Err(e) => {
                eprintln!("ammonite-soundd: recv: {e}");
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triangle_is_equal_power_everywhere() {
        for xi in 0..=20 {
            for yi in 0..=20 {
                let g = tri_gains(xi as f32 / 10.0 - 1.0, yi as f32 / 20.0);
                let e = g.fl * g.fl + g.fr * g.fr + g.fc * g.fc;
                assert!((e - 1.0).abs() < 1e-4, "energy {e}");
                assert!(g.dl.max(g.dr).max(g.dc) < RING);
            }
        }
    }

    #[test]
    fn triangle_corners() {
        let tl = tri_gains(-1.0, 0.0);
        assert!(tl.fl > 0.999 && tl.fr < 1e-3 && tl.fc < 1e-3);
        let tr = tri_gains(1.0, 0.0);
        assert!(tr.fr > 0.999 && tr.fl < 1e-3);
        let bc = tri_gains(0.0, 1.0);
        assert!(bc.fc > 0.999 && bc.fl < 1e-3 && bc.fr < 1e-3);
    }

    #[test]
    fn inversions() {
        let mut c = Cfg::default();
        assert_eq!(c.place(-0.5, 0.2), (-0.5, 0.2));
        c.set("invlr", "1");
        assert_eq!(c.place(-0.5, 0.2), (0.5, 0.2));
        c.set("invert-ud", "true");
        let (x, y) = c.place(-0.5, 0.2);
        assert_eq!(x, 0.5);
        assert!((y - 0.8).abs() < 1e-6);
        c.set("spatial", "0");
        assert_eq!(c.place(-0.5, 0.2), (0.0, 0.0));
    }

    fn run(mx: &mut Mixer, blocks: usize) -> (f32, f32) {
        let mut buf = vec![0f32; BLOCK * CH];
        let (mut peak, mut energy) = (0f32, 0f32);
        for _ in 0..blocks {
            mx.render(&mut buf);
            for s in &buf {
                peak = peak.max(s.abs());
                energy += s * s;
            }
        }
        (peak, energy)
    }

    #[test]
    fn whoosh_tracks_motion_and_goes_silent() {
        let mut mx = Mixer::default();
        mx.handle(Msg::Whoosh(1.0, 0.35));
        assert_eq!(run(&mut mx, 40).1, 0.0, "hiss with no motion");
        for _ in 0..20 {
            mx.handle(Msg::Ptr { x: -0.8, y: 0.1, speed: 3.0 });
            run(&mut mx, 3);
        }
        let (peak, e) = run(&mut mx, 2);
        assert!(e > 0.0 && peak < 1.0, "moving: peak {peak} energy {e}");
        run(&mut mx, (1.5 * SR) as usize / BLOCK);
        assert!(!mx.active());
        assert_eq!(run(&mut mx, 10).1, 0.0, "not silent after stop");
    }

    #[test]
    fn whoosh_follows_position() {
        let mut mx = Mixer::default();
        mx.handle(Msg::Whoosh(1.0, 0.35));
        let mut buf = vec![0f32; BLOCK * CH];
        let mut ch = [0f32; 3];
        for _ in 0..60 {
            mx.handle(Msg::Ptr { x: 0.0, y: 1.0, speed: 2.0 });
            mx.render(&mut buf);
            for i in 0..BLOCK {
                for c in 0..3 {
                    ch[c] += buf[i * CH + c].powi(2);
                }
            }
        }
        assert!(ch[2] > 10.0 * (ch[0] + ch[1]), "bottom should be FC: {ch:?}");
    }

    fn whoosh_spectrum(tone: f32) -> (f32, f32, f32) {
        // (rms, high-frequency ratio, peak) of the whoosh mono sum at speed 2.
        let mut mx = Mixer::default();
        mx.handle(Msg::Whoosh(1.0, tone));
        let mut buf = vec![0f32; BLOCK * CH];
        let mut mono = vec![];
        for b in 0..400 {
            mx.handle(Msg::Ptr { x: 0.0, y: 1.0, speed: 2.0 });
            mx.render(&mut buf);
            if b >= 40 {
                for i in 0..BLOCK {
                    mono.push(buf[i * CH] + buf[i * CH + 1] + buf[i * CH + 2]);
                }
            }
        }
        let rms = (mono.iter().map(|s| s * s).sum::<f32>() / mono.len() as f32).sqrt();
        let peak = mono.iter().fold(0f32, |m, s| m.max(s.abs()));
        // first difference emphasises highs: its RMS relative to the signal RMS
        let d = (mono.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum::<f32>() / mono.len() as f32).sqrt();
        (rms, d / rms.max(1e-9), peak)
    }

    #[test]
    fn whoosh_tone_mapping() {
        assert!((tone_mult(0.0) - 0.5).abs() < 1e-6);
        assert!((tone_mult(0.35) - 1.0).abs() < 1e-6);
        assert!((tone_mult(1.0) - 1.6).abs() < 1e-6);
        assert!(tone_mult(-3.0) == 0.5 && tone_mult(9.0) == 1.6);
        let mut c = Cfg::default();
        assert_eq!(c.tone, 0.35);
        c.set("mouse-whoosh-tone", "0.8");
        assert!((c.tone - 0.8).abs() < 1e-6);
        c.set("tone", "4");
        assert_eq!(c.tone, 1.0);
    }

    #[test]
    fn whoosh_is_soft_and_tone_brightens() {
        let (r0, h0, p0) = whoosh_spectrum(0.0);
        let (r1, h1, p1) = whoosh_spectrum(0.35);
        let (r2, h2, p2) = whoosh_spectrum(1.0);
        assert!(r0 > 0.001 && r1 > 0.001 && r2 > 0.001, "audible: {r0} {r1} {r2}");
        assert!(h0 < h1 && h1 < h2, "tone brightens smoothly: {h0} {h1} {h2}");
        assert!(h2 < 0.6, "never harsh: high ratio {h2}");
        assert!(p0.max(p1).max(p2) < 1.0);
        let ratio = [r0, r1, r2];
        assert!(ratio.iter().cloned().fold(0f32, f32::max) / ratio.iter().cloned().fold(9.0, f32::min) < 2.5, "level stays even: {ratio:?}");
    }

    fn motion_capture(style: MotionStyle, tone: f32) -> Vec<f32> {
        let mut mx = Mixer::default();
        mx.handle(Msg::Whoosh(1.0, tone));
        mx.handle(Msg::Style(style));
        let mut buf = vec![0f32; BLOCK * CH];
        let mut mono = vec![];
        for b in 0..500 {
            mx.handle(Msg::Ptr { x: 0.0, y: 1.0, speed: 2.0 });
            mx.render(&mut buf);
            if b >= 150 {
                for i in 0..BLOCK {
                    mono.push(buf[i * CH] + buf[i * CH + 1] + buf[i * CH + 2]);
                }
            }
        }
        mono
    }

    #[test]
    fn harmonic_is_tonal_smooth_and_follows_tone() {
        let mut zcr = vec![];
        for tone in [0.0f32, 0.35, 1.0] {
            let m = motion_capture(MotionStyle::Harmonic, tone);
            let rms = (m.iter().map(|s| s * s).sum::<f32>() / m.len() as f32).sqrt();
            let peak = m.iter().fold(0f32, |a, s| a.max(s.abs()));
            assert!(rms > 0.005 && peak < 1.0, "tone {tone}: rms {rms} peak {peak}");
            let step = m.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0f32, f32::max) / rms;
            assert!(step < 0.5, "tone {tone}: step/rms {step}");
            let z = m.windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0)).count() as f32 / (m.len() as f32 / SR) / 2.0;
            println!("harmonic tone {tone}: rms {rms:.4} peak {peak:.4} step/rms {step:.3} freq~{z:.0} Hz");
            zcr.push(z);
        }
        assert!(zcr[0] < zcr[1] && zcr[1] < zcr[2], "tone raises pitch: {zcr:?}");
        assert!(zcr[0] > 150.0 && zcr[2] < 1200.0, "register stays pleasant: {zcr:?}");
    }

    #[test]
    fn harmonic_silent_when_still_and_wind_still_works() {
        let mut mx = Mixer::default();
        mx.handle(Msg::Whoosh(1.0, 0.35));
        mx.handle(Msg::Style(MotionStyle::Harmonic));
        assert_eq!(run(&mut mx, 40).1, 0.0);
        for _ in 0..20 {
            mx.handle(Msg::Ptr { x: 0.3, y: 0.4, speed: 3.0 });
            run(&mut mx, 3);
        }
        assert!(run(&mut mx, 2).1 > 0.0);
        run(&mut mx, (1.5 * SR) as usize / BLOCK);
        assert!(!mx.active());
        assert_eq!(run(&mut mx, 10).1, 0.0);
        let w = motion_capture(MotionStyle::Wind, 0.35);
        assert!(w.iter().map(|s| s * s).sum::<f32>() > 0.0);
        assert_eq!(MotionStyle::parse("'wind'"), MotionStyle::Wind);
        assert_eq!(MotionStyle::parse("harmonic"), MotionStyle::Harmonic);
        assert_eq!(Cfg::default().style, MotionStyle::Birds);
    }

    fn birds_run(tone: f32, xa: f32) -> (Vec<f32>, Vec<[f32; 3]>, Mixer) {
        let mut mx = Mixer::default();
        mx.handle(Msg::Whoosh(1.0, tone));
        mx.handle(Msg::Style(MotionStyle::Birds));
        let mut buf = vec![0f32; BLOCK * CH];
        let (mut mono, mut ch) = (vec![], vec![]);
        let mut x = xa;
        for _ in 0..1100 {
            x = if x > 0.9 { xa } else { x + 0.01 };
            mx.handle(Msg::Ptr { x, y: 0.3, speed: 2.0 });
            mx.render(&mut buf);
            for i in 0..BLOCK {
                mono.push(buf[i * CH] + buf[i * CH + 1] + buf[i * CH + 2]);
                ch.push([buf[i * CH], buf[i * CH + 1], buf[i * CH + 2]]);
            }
        }
        (mono, ch, mx)
    }

    #[test]
    fn birds_chirp_gently_and_follow_tone() {
        let mut freqs = vec![];
        for tone in [0.0f32, 0.35, 1.0] {
            let (m, _, _) = birds_run(tone, -0.9);
            let peak = m.iter().fold(0f32, |a, s| a.max(s.abs()));
            let voiced = m.iter().filter(|s| s.abs() > 1e-4).count() as f32 / m.len() as f32;
            assert!(peak > 0.01 && peak < 1.8, "tone {tone}: summed-channel peak {peak}");
            assert!(voiced > 0.05 && voiced < 0.85, "tone {tone}: discrete syllables, voiced {voiced}");
            // count syllable onsets (silence -> sound)
            let mut onsets = 0;
            let mut quiet = 0;
            for s in &m {
                if s.abs() < 1e-5 { quiet += 1; } else { if quiet > 480 { onsets += 1; } quiet = 0; }
            }
            let secs = m.len() as f32 / SR;
            let syl = 0; let _ = syl;
            assert!(onsets as f32 / secs <= 30.0, "rate: {onsets} in {secs}s");
            let act: Vec<f32> = m.iter().copied().filter(|s| s.abs() > 1e-4).collect();
            let z = act.windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0)).count() as f32 / (act.len() as f32 / SR) / 2.0;
            println!("birds tone {tone}: peak {peak:.3} voiced {voiced:.2} onsets {onsets} in {secs:.2}s freq~{z:.0} Hz");
            freqs.push(z);
        }
        assert!(freqs[0] < freqs[1] && freqs[1] < freqs[2], "tone raises pitch: {freqs:?}");
        assert!(freqs[0] > 800.0 && freqs[2] < 4500.0, "register: {freqs:?}");
    }

    #[test]
    fn birds_answer_from_another_spot_and_fall_silent() {
        let (_, ch, mut mx) = birds_run(0.35, -0.95);
        // Bird A near left edge -> FL; Bird B offset toward the right -> more FR energy.
        let e_fl: f32 = ch.iter().map(|c| c[0] * c[0]).sum();
        let e_fr: f32 = ch.iter().map(|c| c[1] * c[1]).sum();
        assert!(e_fl > 0.0 && e_fr > 0.02 * e_fl, "answer comes from elsewhere: FL {e_fl} FR {e_fr}");
        let mut buf = vec![0f32; BLOCK * CH];
        for _ in 0..(1.0 * SR) as usize / BLOCK {
            mx.render(&mut buf);
        }
        assert!(!mx.active());
        mx.render(&mut buf);
        assert!(buf.iter().all(|s| *s == 0.0), "silent after movement stops");
        assert_eq!(MotionStyle::parse("'birds'"), MotionStyle::Birds);
        assert_eq!(MotionStyle::parse("harmonic"), MotionStyle::Harmonic);
        assert_eq!(MotionStyle::parse("'wind'"), MotionStyle::Wind);
        assert_eq!(Cfg::default().style, MotionStyle::Birds);
    }

    #[test]
    fn flock_is_lively_spread_and_clean() {
        let (_, ch, mut mx) = birds_run(0.35, -0.9);
        let secs = ch.len() as f32 / SR;
        let started = mx.wh.birds.started;
        let rate = started as f32 / secs;
        let e: [f32; 3] = [0, 1, 2].map(|c| ch.iter().map(|v| v[c] * v[c]).sum());
        let peak = ch.iter().flat_map(|v| v.iter()).fold(0f32, |m, s| m.max(s.abs()));
        println!("flock: {started} syllables in {secs:.2}s = {rate:.1}/s, channel energy FL {:.3} FR {:.3} FC {:.3}, peak {peak:.3}", e[0], e[1], e[2]);
        assert!(rate >= 8.0, "lively flock: {rate}/s");
        let mn = e.iter().cloned().fold(f32::INFINITY, f32::min); println!("mn {mn}");
        let mx_e = e.iter().cloned().fold(0.0, f32::max);
        assert!(mn > 0.08 * mx_e, "spread across FL/FR/FC: {e:?}");
        assert!(peak < 1.0, "no clipping {peak}");
        let mut buf = vec![0f32; BLOCK * CH];
        for _ in 0..(1.0 * SR) as usize / BLOCK {
            mx.render(&mut buf);
        }
        assert!(!mx.active());
        mx.render(&mut buf);
        assert!(buf.iter().all(|s| *s == 0.0));
    }

    #[test]
    fn mixer_never_clips() {
        let mut mx = Mixer::default();
        let loud = Arc::new(vec![1.0f32; 4800]);
        for k in 0..16 {
            mx.handle(Msg::Voice(Voice { pcm: loud.clone(), pos: 0, g: tri_gains(k as f32 / 8.0 - 1.0, 0.3), gain: 1.0 }));
        }
        let (peak, _) = run(&mut mx, 50);
        assert!(peak < 1.0);
        run(&mut mx, 10);
        assert!(mx.voices.is_empty());
    }

    #[test]
    fn wav_roundtrip_stereo_downmix() {
        let mut b = Vec::new();
        let data: Vec<i16> = vec![16384, 0, -16384, 0];
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36u32 + 8).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&2u16.to_le_bytes());
        b.extend_from_slice(&48000u32.to_le_bytes());
        b.extend_from_slice(&(48000u32 * 4).to_le_bytes());
        b.extend_from_slice(&4u16.to_le_bytes());
        b.extend_from_slice(&16u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&8u32.to_le_bytes());
        for s in data {
            b.extend_from_slice(&s.to_le_bytes());
        }
        let v = parse_wav(&b).unwrap();
        assert_eq!(v.len(), 2);
        assert!((v[0] - 0.25).abs() < 1e-4 && (v[1] + 0.25).abs() < 1e-4);
    }

    #[test]
    fn shipped_themes_decode() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/sounds/themes");
        for t in ["ammonite-cherokee", "ammonite-platinum"] {
            for n in ["window-new", "bell", "window-switch", "trash-empty"] {
                let p = dir.join(t).join("stereo").join(format!("{n}.wav"));
                let v = parse_wav(&std::fs::read(&p).unwrap()).unwrap();
                let peak = v.iter().fold(0f32, |m, s| m.max(s.abs()));
                assert!(peak > 0.01 && peak < 0.9, "{} peak {peak}", p.display());
                assert!(v.len() as f32 / SR <= 0.7);
            }
        }
    }
}
