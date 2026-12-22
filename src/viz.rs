//! Audio visualizer for the player's visualizer panel (and its fullscreen
//! mode). Everything is computed from the real decoded samples at the playback
//! position, so the visuals follow exactly what is heard.
//!
//! Styles (cycled with `w` / `W`):
//!   Waveform, Spectrum, Mirror, Spectrogram, Oscilloscope, Radar,
//!   VU meters, Fire, Starfield, Tunnel

use std::collections::VecDeque;
use std::f32::consts::PI;
use std::time::{Duration, Instant};

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};

use crate::dsp::{Analyzer, Rng, log_bands};
use crate::theme::pal;

pub const STYLES: [&str; 10] = [
    "Waveform",
    "Spectrum",
    "Mirror",
    "Spectrogram",
    "Oscilloscope",
    "Radar",
    "VU meters",
    "Fire",
    "Starfield",
    "Tunnel",
];

/// Whole-track data for the Waveform style.
pub struct TrackView<'a> {
    pub peaks: &'a [(i16, i16)],
    /// Number of peak blocks the whole track will have once decoded.
    pub total_blocks: usize,
    /// Playback position 0..1.
    pub pos: f64,
}

pub struct Viz {
    pub style: usize,
    pub fullscreen: bool,
    /// Last key press in fullscreen mode (shows the status line for a while).
    pub last_key: Instant,
    analyzer: Analyzer,
    rate: f32,
    mags: Vec<f32>,
    scope: Vec<f32>,
    /// RMS level of the mono signal 0..1 (smoothed) and its bass part.
    level: f32,
    bass: f32,
    bass_avg: f32,
    beat: f32,
    last_beat: Instant,
    /// VU: current level (dB) and peak hold (dB, since) per channel.
    vu: [f32; 2],
    vu_peak: [(f32, Instant); 2],
    bars: Vec<f32>,
    bar_peaks: Vec<(f32, Instant)>,
    history: VecDeque<Vec<f32>>,
    fire: Vec<f32>,
    fire_dims: (usize, usize),
    fire_acc: f32,
    stars: Vec<[f32; 3]>,
    phase: f32,
    rng: Rng,
    last_frame: Instant,
    active: bool,
    fresh_column: bool,
    tmp: Vec<f32>,
}

impl Viz {
    pub fn new(style: usize) -> Viz {
        Viz {
            style: style % STYLES.len(),
            fullscreen: false,
            last_key: Instant::now(),
            analyzer: Analyzer::new(2048),
            rate: crate::vlc::PCM_RATE as f32,
            mags: vec![],
            scope: vec![],
            level: 0.0,
            bass: 0.0,
            bass_avg: 0.0,
            beat: 0.0,
            last_beat: Instant::now(),
            vu: [-60.0; 2],
            vu_peak: [(-60.0, Instant::now()); 2],
            bars: vec![],
            bar_peaks: vec![],
            history: VecDeque::new(),
            fire: vec![],
            fire_dims: (0, 0),
            fire_acc: 0.0,
            stars: vec![],
            phase: 0.0,
            rng: Rng::new(),
            last_frame: Instant::now(),
            active: false,
            fresh_column: false,
            tmp: vec![],
        }
    }

    pub fn name(&self) -> &'static str {
        STYLES[self.style]
    }

    pub fn cycle(&mut self, forward: bool) {
        let n = STYLES.len();
        self.style = if forward { (self.style + 1) % n } else { (self.style + n - 1) % n };
        self.history.clear();
        self.fire.clear();
    }

    /// Feed one analysis frame: `mono` is 2048 samples centred on the playback
    /// position, `l`/`r` the matching stereo samples.
    pub fn analyze(&mut self, mono: &[f32], l: &[f32], r: &[f32], eq: Option<(f32, &[f32; 10])>) {
        self.active = true;
        self.analyzer.spectrum(mono, self.rate, eq, &mut self.mags);
        let n = mono.len();
        let c = n.saturating_sub(1024) / 2;
        self.scope.clear();
        self.scope.extend_from_slice(&mono[c..(c + 1024).min(n)]);

        let rms = |s: &[f32]| (s.iter().map(|v| v * v).sum::<f32>() / s.len().max(1) as f32).sqrt();
        let lvl = (rms(&self.scope) * 2.2).min(1.0);
        self.level = if lvl > self.level { lvl } else { self.level * 0.85 + lvl * 0.15 };

        // Bass energy (40-160 Hz) against its running average = beat.
        log_bands(&self.mags, self.rate, 1, 40.0, 160.0, &mut self.tmp);
        let bass = self.tmp[0];
        self.bass = bass;
        self.bass_avg = self.bass_avg * 0.96 + bass * 0.04;
        if bass > self.bass_avg * 1.12 + 0.03 && self.last_beat.elapsed() > Duration::from_millis(240) {
            self.beat = 1.0;
            self.last_beat = Instant::now();
        }

        // VU meters: RMS dB over the last ~32 ms of each channel.
        let m = l.len().min(r.len());
        let w0 = m.saturating_sub(1024) / 2;
        for (ch, s) in [&l[w0..(w0 + 1024).min(m)], &r[w0..(w0 + 1024).min(m)]].into_iter().enumerate() {
            let db = 20.0 * (rms(s) * std::f32::consts::SQRT_2 + 1e-6).log10();
            self.vu[ch] = if db > self.vu[ch] { db } else { self.vu[ch] * 0.8 + db * 0.2 };
            if self.vu[ch] >= self.vu_peak[ch].0 || self.vu_peak[ch].1.elapsed() > Duration::from_millis(1500) {
                self.vu_peak[ch] = (self.vu[ch], Instant::now());
            }
        }
        self.fresh_column = true;
    }

    /// Nothing playing: let everything fall back to rest.
    pub fn silence(&mut self) {
        self.active = false;
        for v in self.mags.iter_mut() {
            *v *= 0.85;
        }
        for v in self.scope.iter_mut() {
            *v *= 0.8;
        }
        self.level *= 0.9;
        for v in self.vu.iter_mut() {
            *v = (*v - 3.0).max(-60.0);
        }
    }

    /// Draw the current style into `area`.
    pub fn render(&mut self, buf: &mut Buffer, area: Rect, track: &TrackView) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32().min(0.1);
        self.last_frame = now;
        self.beat = (self.beat - dt * 3.0).max(0.0);
        if area.width < 4 || area.height < 1 {
            return;
        }
        buf.set_style(area, Style::new().bg(pal().bg));
        match self.style {
            0 => self.draw_waveform(buf, area, track),
            1 => self.draw_spectrum(buf, area, dt),
            2 => self.draw_mirror(buf, area, dt),
            3 => self.draw_spectrogram(buf, area),
            4 => self.draw_scope(buf, area),
            5 => self.draw_radar(buf, area, dt),
            6 => self.draw_vu(buf, area),
            7 => self.draw_fire(buf, area, dt),
            8 => self.draw_stars(buf, area, dt),
            _ => self.draw_tunnel(buf, area, dt),
        }
        self.fresh_column = false;
    }

    /// Smoothed log-spaced bands with falling peaks.
    fn update_bars(&mut self, count: usize, dt: f32) {
        log_bands(&self.mags, self.rate, count, 35.0, 16000.0, &mut self.tmp);
        if self.bars.len() != count {
            self.bars = vec![0.0; count];
            self.bar_peaks = vec![(0.0, Instant::now()); count];
        }
        for i in 0..count {
            let f = self.tmp[i];
            self.bars[i] = if f > self.bars[i] { f } else { (self.bars[i] - dt * 1.5).max(f) };
            let (pk, t) = self.bar_peaks[i];
            if self.bars[i] >= pk {
                self.bar_peaks[i] = (self.bars[i], Instant::now());
            } else if t.elapsed() > Duration::from_millis(500) {
                self.bar_peaks[i] = ((pk - dt * 0.7).max(self.bars[i]), t);
            }
        }
    }

    // ------------------------------------------------------------ styles

    fn draw_waveform(&mut self, buf: &mut Buffer, area: Rect, t: &TrackView) {
        let over_h = area.height.div_ceil(2).max(1);
        let over = Rect { height: over_h, ..area };
        let scope = Rect { y: area.y + over_h, height: area.height - over_h, ..area };

        // Whole-track overview from the decoded min/max blocks.
        let mut br = Braille::new(over);
        let (dw, dh) = (br.dots_w(), br.dots_h());
        let total = t.total_blocks.max(t.peaks.len()).max(1);
        let gmax = t.peaks.iter().map(|(mn, mx)| (*mn as i32).abs().max(*mx as i32)).max().unwrap_or(1).max(1) as f32;
        let head = (t.pos * dw as f64) as usize;
        for x in 0..dw {
            let b0 = x * total / dw;
            let b1 = ((x + 1) * total / dw).max(b0 + 1);
            let color = if x / 2 == head / 2 {
                pal().hot
            } else if x < head {
                pal().bright
            } else {
                pal().mid
            };
            if b0 >= t.peaks.len() {
                if x % 4 == 0 {
                    br.set(x, dh / 2, pal().bar);
                }
                continue;
            }
            let (mut mn, mut mx) = (0i32, 0i32);
            for &(lo, hi) in &t.peaks[b0..b1.min(t.peaks.len())] {
                mn = mn.min(lo as i32);
                mx = mx.max(hi as i32);
            }
            let to_y = |v: i32| (((1.0 - v as f32 / gmax) / 2.0) * (dh - 1) as f32).round() as usize;
            br.vline(x, to_y(mx), to_y(mn), color);
        }
        br.render(buf, over);
        if scope.height > 0 {
            self.scope_line(buf, scope);
            put(buf, area.x, scope.y, "scope", Style::new().fg(pal().muted).bg(pal().bg), area.right());
        }
        put(buf, area.x, over.y, "track", Style::new().fg(pal().muted).bg(pal().bg), area.right());
    }

    fn scope_line(&self, buf: &mut Buffer, area: Rect) {
        let mut br = Braille::new(area);
        let (dw, dh) = (br.dots_w(), br.dots_h());
        if self.scope.is_empty() {
            for x in (0..dw).step_by(2) {
                br.set(x, dh / 2, pal().bar);
            }
        } else {
            // Mild auto-gain so quiet passages stay readable (max 4x).
            let peak = self.scope.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            let gain = (0.9 / peak.max(0.2)).min(4.0);
            let mut prev: Option<usize> = None;
            for x in 0..dw {
                let raw = self.scope[x * self.scope.len() / dw];
                let v = (raw * gain).clamp(-1.0, 1.0);
                let y = (((1.0 - v) / 2.0) * (dh - 1) as f32).round() as usize;
                let c = if raw.abs() > 0.6 { pal().hot } else { pal().bright };
                match prev {
                    Some(p) => br.vline(x, p, y, c),
                    None => br.set(x, y, c),
                }
                prev = Some(y);
            }
        }
        br.render(buf, area);
    }

    fn draw_spectrum(&mut self, buf: &mut Buffer, area: Rect, dt: f32) {
        const EIGHTHS: [char; 9] = [' ', '▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
        // Bars of width 1 or 2 with a 1-column gap.
        let bw: u16 = if area.width >= 120 { 2 } else { 1 };
        let count = ((area.width + 1) / (bw + 1)).max(4) as usize;
        self.update_bars(count, dt);
        let h = area.height as usize;
        for i in 0..count {
            let x = area.x + i as u16 * (bw + 1);
            if x + bw > area.right() {
                break;
            }
            let level = (self.bars[i] * (h * 8) as f32).round() as usize;
            let pk = (self.bar_peaks[i].0 * (h * 8) as f32).round() as usize;
            for row in 0..h {
                let y = area.bottom() - 1 - row as u16;
                let fill = level.saturating_sub(row * 8).min(8);
                let (mut ch, mut fg) = (EIGHTHS[fill], gradient(row as f32 / h.max(1) as f32));
                if fill < 8 && pk > level && pk / 8 == row {
                    ch = if pk % 8 < 4 { '▁' } else { '▔' };
                    fg = pal().hot;
                }
                for dx in 0..bw {
                    if let Some(c) = buf.cell_mut((x + dx, y)) {
                        c.set_char(ch).set_fg(fg).set_bg(pal().bg);
                    }
                }
            }
        }
    }

    fn draw_mirror(&mut self, buf: &mut Buffer, area: Rect, dt: f32) {
        let mut px = Pixels::new(area);
        let count = px.w;
        self.update_bars(count, dt);
        let mid = px.h as f32 / 2.0;
        for x in 0..px.w {
            // Bass in the middle, highs to both sides.
            let band = (x as f32 - px.w as f32 / 2.0).abs() / (px.w as f32 / 2.0);
            let i = ((band * (count - 1) as f32) as usize).min(count - 1);
            let v = self.bars[i];
            let half = v * mid;
            for y in 0..px.h {
                let d = (y as f32 + 0.5 - mid).abs();
                if d <= half {
                    let heat = (0.35 + 0.65 * v) * (1.0 - 0.55 * d / mid.max(1.0)) + self.beat * 0.15;
                    px.set(x, y, heat_color(heat));
                }
            }
        }
        px.render(buf, area);
    }

    fn draw_spectrogram(&mut self, buf: &mut Buffer, area: Rect) {
        let mut px = Pixels::new(area);
        if self.history.front().is_some_and(|c| c.len() != px.h) {
            self.history.clear();
        }
        if self.fresh_column || (!self.active && self.history.len() < px.w) {
            let mut col = Vec::new();
            log_bands(&self.mags, self.rate, px.h, 40.0, 16000.0, &mut col);
            self.history.push_back(col);
        }
        while self.history.len() > px.w {
            self.history.pop_front();
        }
        let off = px.w - self.history.len();
        for (i, col) in self.history.iter().enumerate() {
            for (b, v) in col.iter().enumerate() {
                // low frequencies at the bottom
                px.set(off + i, px.h - 1 - b, heat_color(v.powf(1.4)));
            }
        }
        px.render(buf, area);
    }

    fn draw_scope(&mut self, buf: &mut Buffer, area: Rect) {
        let mut br = Braille::new(area);
        let (dw, dh) = (br.dots_w(), br.dots_h());
        for x in (0..dw).step_by(3) {
            br.set(x, dh / 2, pal().bar);
        }
        br.render(buf, area);
        self.scope_line(buf, area);
    }

    fn draw_radar(&mut self, buf: &mut Buffer, area: Rect, dt: f32) {
        self.phase += dt * (0.4 + self.level * 1.5);
        let mut br = Braille::new(area);
        let (dw, dh) = (br.dots_w() as f32, br.dots_h() as f32);
        let (cx, cy) = (dw / 2.0, dh / 2.0);
        let rmax = cx.min(cy) * 0.95;
        let r0 = rmax * (0.42 + self.beat * 0.08);
        // faint reference ring
        for i in 0..90 {
            let a = i as f32 / 90.0 * 2.0 * PI;
            br.set((cx + a.cos() * r0) as usize, (cy + a.sin() * r0) as usize, pal().bar);
        }
        if !self.scope.is_empty() {
            let peak = self.scope.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            let gain = (0.9 / peak.max(0.2)).min(4.0);
            let n = self.scope.len();
            let color = if self.beat > 0.5 { pal().hot } else { pal().bright };
            let point = |i: usize| {
                let a = i as f32 / n as f32 * 2.0 * PI + self.phase;
                let r = r0 + (self.scope[i % n] * gain).clamp(-1.0, 1.0) * (rmax - r0);
                (cx + a.cos() * r, cy + a.sin() * r)
            };
            let mut prev = point(0);
            for i in (4..=n).step_by(4) {
                let p = point(i);
                br.line(prev.0, prev.1, p.0, p.1, color);
                prev = p;
            }
        }
        br.render(buf, area);
    }

    fn draw_vu(&mut self, buf: &mut Buffer, area: Rect) {
        const MIN_DB: f32 = -48.0;
        let label_w = 3u16;
        let num_w = 8u16;
        let mw = area.width.saturating_sub(label_w + num_w + 1);
        if mw < 8 {
            return;
        }
        let mh = ((area.height.saturating_sub(1)) / 2).clamp(1, 6);
        let total_h = mh * 2 + 1;
        let y0 = area.y + area.height.saturating_sub(total_h) / 2;
        let x0 = area.x + label_w;
        let col_db = |i: u16| MIN_DB * (1.0 - (i as f32 + 0.5) / mw as f32);
        for (ch, name) in ["L", "R"].iter().enumerate() {
            let y = if ch == 0 { y0 } else { y0 + mh + 1 };
            let level = self.vu[ch];
            let peak = self.vu_peak[ch].0;
            let peak_col = (((peak - MIN_DB) / -MIN_DB).clamp(0.0, 1.0) * mw as f32) as u16;
            for row in 0..mh {
                put(
                    buf,
                    area.x,
                    y + row,
                    if row == mh / 2 { name } else { " " },
                    Style::new().fg(pal().bright).bg(pal().bg),
                    area.right(),
                );
                for i in 0..mw {
                    let db = col_db(i);
                    let lit = db <= level;
                    let color = if db > -3.0 {
                        pal().hot
                    } else if db > -9.0 {
                        pal().bright
                    } else if db > -20.0 {
                        pal().accent
                    } else {
                        pal().mid
                    };
                    let (ch, fg) = if lit {
                        ('█', color)
                    } else if i + 1 == peak_col.max(1) && peak > MIN_DB {
                        ('▌', pal().hot)
                    } else {
                        ('·', pal().bar)
                    };
                    if let Some(c) = buf.cell_mut((x0 + i, y + row)) {
                        c.set_char(ch).set_fg(fg).set_bg(pal().bg);
                    }
                }
            }
            let txt = if level <= MIN_DB { "  -inf".to_string() } else { format!("{level:>+5.1}") };
            put(
                buf,
                x0 + mw + 1,
                y + mh / 2,
                &format!("{txt} dB"),
                Style::new().fg(pal().accent).bg(pal().bg),
                area.right(),
            );
        }
        // dB scale between the two meters
        let sy = y0 + mh;
        put(buf, x0, sy, &"─".repeat(mw as usize), Style::new().fg(pal().bar).bg(pal().bg), area.right());
        for db in [-48.0f32, -36.0, -24.0, -18.0, -12.0, -6.0, -3.0, 0.0] {
            let x = x0 + (((db - MIN_DB) / -MIN_DB) * (mw - 1) as f32) as u16;
            let label = format!("{}", db as i32);
            let lx = x.saturating_sub(label.len() as u16 / 2).max(x0);
            put(buf, lx, sy, &label, Style::new().fg(pal().muted).bg(pal().bg), x0 + mw);
        }
    }

    fn draw_fire(&mut self, buf: &mut Buffer, area: Rect, dt: f32) {
        let mut px = Pixels::new(area);
        let (w, h) = (px.w, px.h);
        if self.fire_dims != (w, h) || self.fire.len() != w * h {
            self.fire = vec![0.0; w * h];
            self.fire_dims = (w, h);
        }
        log_bands(&self.mags, self.rate, w, 40.0, 12000.0, &mut self.tmp);
        // Fixed 60 Hz simulation steps, whatever the frame rate.
        self.fire_acc += dt;
        while self.fire_acc > 1.0 / 60.0 {
            self.fire_acc -= 1.0 / 60.0;
            for x in 0..w {
                // Bass on the left feeds the whole base a little; each column
                // burns with its own frequency band.
                let band = self.tmp.get(x).copied().unwrap_or(0.0);
                let fuel = band * 0.9 + self.level * 0.5 + self.beat * 0.45;
                let flicker = 0.6 + 0.4 * self.rng.unit();
                self.fire[(h - 1) * w + x] = (fuel * flicker).min(1.2);
            }
            for y in 0..h - 1 {
                for x in 0..w {
                    let below = |dx: i32, dy: usize| {
                        let xx = (x as i32 + dx).clamp(0, w as i32 - 1) as usize;
                        self.fire[((y + dy).min(h - 1)) * w + xx]
                    };
                    let avg = (below(-1, 1) + below(0, 1) + below(1, 1) + below(0, 2)) / 4.0;
                    let decay = 0.035 + 0.04 * self.rng.unit() + 2.4 / h as f32;
                    self.fire[y * w + x] = (avg - decay * 0.25).max(0.0);
                }
            }
        }
        for y in 0..h {
            for x in 0..w {
                px.set(x, y, heat_color(self.fire[y * w + x]));
            }
        }
        px.render(buf, area);
    }

    fn draw_stars(&mut self, buf: &mut Buffer, area: Rect, dt: f32) {
        let mut br = Braille::new(area);
        let (dw, dh) = (br.dots_w() as f32, br.dots_h() as f32);
        let want = ((dw * dh) / 40.0).clamp(40.0, 700.0) as usize;
        while self.stars.len() < want {
            let s = [self.rng.unit() * 2.0 - 1.0, self.rng.unit() * 2.0 - 1.0, self.rng.unit()];
            self.stars.push(s);
        }
        self.stars.truncate(want);
        let speed = 0.12 + self.level * 1.1 + self.beat * 1.6;
        let (cx, cy) = (dw / 2.0, dh / 2.0);
        let scale = cx.max(cy);
        for i in 0..self.stars.len() {
            let [x, y, z] = self.stars[i];
            let nz = z - speed * dt;
            if nz <= 0.03 {
                self.stars[i] = [self.rng.unit() * 2.0 - 1.0, self.rng.unit() * 2.0 - 1.0, 1.0];
                continue;
            }
            self.stars[i][2] = nz;
            let proj = |z: f32| (cx + x / z * scale * 0.5, cy + y / z * scale * 0.5);
            let (sx, sy) = proj(nz);
            if sx < 0.0 || sy < 0.0 || sx >= dw || sy >= dh {
                self.stars[i] = [self.rng.unit() * 2.0 - 1.0, self.rng.unit() * 2.0 - 1.0, 1.0];
                continue;
            }
            let color = if nz < 0.25 {
                pal().hot
            } else if nz < 0.5 {
                pal().bright
            } else if nz < 0.75 {
                pal().accent
            } else {
                pal().mid
            };
            if nz < 0.5 {
                // streaks for near stars, longer when the music is loud
                let (tx, ty) = proj((nz + speed * 0.05).min(1.0));
                br.line(tx, ty, sx, sy, color);
            } else {
                br.set(sx as usize, sy as usize, color);
            }
        }
        br.render(buf, area);
    }

    fn draw_tunnel(&mut self, buf: &mut Buffer, area: Rect, dt: f32) {
        self.phase += dt * (1.5 + self.level * 5.0 + self.beat * 4.0);
        let mut px = Pixels::new(area);
        let (cx, cy) = (px.w as f32 / 2.0, px.h as f32 / 2.0);
        let maxd = (cx * cx + cy * cy).sqrt();
        let glow = 0.35 + self.level * 0.8 + self.beat * 0.5;
        for y in 0..px.h {
            for x in 0..px.w {
                let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                let d = (dx * dx + dy * dy).sqrt() / maxd;
                let a = dy.atan2(dx);
                let depth = 1.0 / (d + 0.12);
                let rings = 0.5 + 0.5 * (depth * 2.2 - self.phase * 2.0).sin();
                let spokes = 0.5 + 0.5 * (a * 6.0 + depth * 0.8 + self.phase * 0.4).sin();
                // fade the far end of the tunnel (rings get too dense there)
                let fade = (d / 0.18).min(1.0);
                let v = (rings * 0.7 + spokes * 0.3) * glow * (0.25 + d.min(1.0) * 1.1) * fade;
                px.set(x, y, heat_color(v));
            }
        }
        px.render(buf, area);
    }
}

// --------------------------------------------------------------------- drawing helpers

fn put(buf: &mut Buffer, x: u16, y: u16, s: &str, style: Style, max_x: u16) {
    for (cx, ch) in (x..).zip(s.chars()) {
        if cx >= max_x {
            break;
        }
        if let Some(c) = buf.cell_mut((cx, y)) {
            c.set_char(ch).set_style(style);
        }
    }
}

/// Bar color by height (bottom dark red → top near white).
fn gradient(frac: f32) -> Color {
    if frac < 0.35 {
        pal().mid
    } else if frac < 0.7 {
        pal().accent
    } else if frac < 0.9 {
        pal().bright
    } else {
        pal().hot
    }
}

/// Heat ramp for fire, spectrogram and tunnel: void → bar → accent → bright → hot → near white,
/// in the theme's colours.
pub fn heat_color(v: f32) -> Color {
    let p = pal();
    let stops = [
        (0.0, p.void),
        (0.2, p.bar),
        (0.45, p.accent),
        (0.7, p.bright),
        (0.88, p.hot),
        (1.0, Color::Rgb(255, 244, 236)),
    ];
    let v = v.clamp(0.0, 1.0);
    for w in stops.windows(2) {
        let ((a, ca), (b, cb)) = (w[0], w[1]);
        if v <= b {
            return crate::theme::mix(ca, cb, (v - a) / (b - a));
        }
    }
    stops[5].1
}

/// Pixel canvas made of half-block characters: 2 square-ish pixels per cell.
struct Pixels {
    w: usize,
    h: usize,
    px: Vec<Color>,
}

impl Pixels {
    fn new(r: Rect) -> Self {
        let (w, h) = (r.width as usize, r.height as usize * 2);
        Pixels { w, h, px: vec![pal().bg; w * h] }
    }
    fn set(&mut self, x: usize, y: usize, c: Color) {
        if x < self.w && y < self.h {
            self.px[y * self.w + x] = c;
        }
    }
    fn render(&self, buf: &mut Buffer, r: Rect) {
        for cy in 0..r.height as usize {
            for x in 0..self.w {
                let top = self.px[(cy * 2) * self.w + x];
                let bot = self.px[(cy * 2 + 1) * self.w + x];
                if let Some(c) = buf.cell_mut((r.x + x as u16, r.y + cy as u16)) {
                    c.set_char('▀').set_fg(top).set_bg(bot);
                }
            }
        }
    }
}

/// A grid of braille dots (2x4 per cell) with one colour per cell.
pub struct Braille {
    w: usize,
    h: usize,
    bits: Vec<u8>,
    color: Vec<Color>,
}

impl Braille {
    pub fn new(r: Rect) -> Self {
        let n = r.width as usize * r.height as usize;
        Braille { w: r.width as usize, h: r.height as usize, bits: vec![0; n], color: vec![pal().accent; n] }
    }
    pub fn dots_w(&self) -> usize {
        self.w * 2
    }
    pub fn dots_h(&self) -> usize {
        self.h * 4
    }
    pub fn set(&mut self, x: usize, y: usize, color: Color) {
        if x >= self.dots_w() || y >= self.dots_h() {
            return;
        }
        const MAP: [[u8; 4]; 2] = [[0x01, 0x02, 0x04, 0x40], [0x08, 0x10, 0x20, 0x80]];
        let i = (y / 4) * self.w + x / 2;
        self.bits[i] |= MAP[x % 2][y % 4];
        self.color[i] = color;
    }
    pub fn vline(&mut self, x: usize, y0: usize, y1: usize, color: Color) {
        let (a, b) = if y0 <= y1 { (y0, y1) } else { (y1, y0) };
        for y in a..=b {
            self.set(x, y, color);
        }
    }
    /// Straight line between two dot positions (clipped).
    pub fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, color: Color) {
        let steps = (x1 - x0).abs().max((y1 - y0).abs()).ceil().max(1.0) as usize;
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let (x, y) = (x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
            if x >= 0.0 && y >= 0.0 {
                self.set(x as usize, y as usize, color);
            }
        }
    }
    pub fn render(&self, buf: &mut Buffer, r: Rect) {
        for cy in 0..self.h {
            for cx in 0..self.w {
                let i = cy * self.w + cx;
                if self.bits[i] == 0 {
                    continue;
                }
                let ch = char::from_u32(0x2800 + self.bits[i] as u32).unwrap_or(' ');
                if let Some(c) = buf.cell_mut((r.x + cx as u16, r.y + cy as u16)) {
                    c.set_char(ch).set_fg(self.color[i]).set_bg(pal().bg);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(f: f32, n: usize) -> Vec<f32> {
        (0..n).map(|i| (2.0 * PI * f * i as f32 / 32000.0).sin() * 0.8).collect()
    }

    #[test]
    fn every_style_renders_at_many_sizes() {
        let mut v = Viz::new(0);
        let mono = sine(440.0, 2048);
        let peaks = vec![(-20000i16, 20000i16); 300];
        let track = TrackView { peaks: &peaks, total_blocks: 600, pos: 0.3 };
        for style in 0..STYLES.len() {
            v.style = style;
            for (w, h) in [(4u16, 1u16), (20, 3), (98, 8), (240, 70)] {
                let area = Rect::new(0, 0, w, h);
                let mut buf = Buffer::empty(area);
                for _ in 0..3 {
                    v.analyze(&mono, &mono, &mono, None);
                    v.render(&mut buf, area, &track);
                }
                v.silence();
                v.render(&mut buf, area, &track);
            }
        }
    }

    #[test]
    fn vu_reads_full_scale_sine_near_zero_db() {
        let mut v = Viz::new(6);
        let s: Vec<f32> = (0..2048).map(|i| (2.0 * PI * 1000.0 * i as f32 / 32000.0).sin()).collect();
        for _ in 0..5 {
            v.analyze(&s, &s, &s, None);
        }
        assert!(v.vu[0] > -1.0 && v.vu[0] < 1.0, "{}", v.vu[0]);
    }

    #[test]
    fn heat_palette_ends() {
        assert_eq!(heat_color(0.0), Color::Rgb(0, 0, 0));
        assert_eq!(heat_color(1.0), Color::Rgb(255, 244, 236));
    }
}
