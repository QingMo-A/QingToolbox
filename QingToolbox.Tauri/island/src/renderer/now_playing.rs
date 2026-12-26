use super::*;
fn stamp(t: f64) -> String {
    let seconds = t.max(0.) as u64;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}
impl Foreground {
    pub(super) unsafe fn now_playing(
        &self,
        t: &crate::music::Track,
        s: f64,
        w: f64,
        h: f64,
        ink: u32,
        muted: u32,
        light: bool,
        step: u64,
        elapsed: f64,
    ) {
        let ease = |k: f64| {
            let k = k.clamp(0., 1.);
            k * k * (3. - 2. * k)
        };
        let growth = ease((h - 42.) / 78.);
        let position = (t.position + elapsed*t.rate).min(t.duration);
        let brand = colorref_to_rgb(if light {
            mix(t.tint, 0x102039, 0.46)
        } else {
            t.tint
        });
        let left = 6. + growth * 12.;
        let top = 5. + growth * 9.;
        let d = 22. + growth * 28.;
        let rect = |x: f64, y: f64, width: f64, height: f64| RECT {
            left: (x * s).round() as i32,
            top: (y * s).round() as i32,
            right: ((x + width) * s).round() as i32,
            bottom: ((y + height) * s).round() as i32,
        };
        self.glow(
            (left + d * 0.5) * s,
            (top + d * 0.5) * s,
            d * 1.7 * s,
            brand,
            0.36,
        );
        self.glow((w - 20.) * s, 16. * s, 62. * s, brand, 0.15);
        let size = (d * s).round() as i32;
        let x0 = (left * s).round() as i32;
        let y0 = (top * s).round() as i32;
        if t.art.len() == 96 * 96 * 4 {
            for y in 0..size.min(self.surface.height - y0) {
                for x in 0..size.min(self.surface.width - x0) {
                    let r = size as f64 * 0.24;
                    let edge = |a: i32| (r - a.min(size - 1 - a) as f64 - 0.5).max(0.);
                    let coverage = (r + 0.5 - edge(x).hypot(edge(y))).clamp(0., 1.);
                    let i = ((y * 96 / size) * 96 + x * 96 / size) as usize * 4;
                    let p = &t.art[i..i + 4];
                    let dst = self
                        .surface
                        .pixels
                        .add(((y0 + y) * self.surface.width + x0 + x) as usize);
                    *dst = ink_over(
                        *dst,
                        u32::from_be_bytes([0, p[0], p[1], p[2]]),
                        (coverage * p[3] as f64) as u32,
                    );
                }
            }
        } else {
            self.disc(
                (left + d / 2.) * s,
                (top + d / 2.) * s,
                d * 0.48 * s,
                brand,
                0.85,
            );
            self.disc(
                (left + d / 2.) * s,
                (top + d / 2.) * s,
                d * 0.15 * s,
                ink,
                1.,
            );
        }
        let text_x = left + d + 10.;
        let len = (w - text_x - 48.).max(1.);
        if w > 122. {
        self.reveal.set(ease((w-122.)/116.));
        self.label(
            &t.title,
            rect(text_x, 3. + growth * 13., len, 19. + 4. * growth),
            (12. + 4. * growth) * s,
            true,
            ink,
        );
        self.label(
            if t.artist.trim().is_empty() { t.app_label } else { &t.artist },
            rect(text_x, 20. + growth * 20., len, 16. + 3. * growth),
            (10. + 2. * growth) * s,
            false,
            muted,
        );
        self.reveal.set(1.);
        }
        if t.video {
            let x = (w - 24.) * s;
            let y = (16. + growth * 22.) * s;
            if !t.playing {
                for dx in [-2.5,2.5] {
                    self.segment((x+dx*s,y-4.*s),(x+dx*s,y+4.*s),2.5*s,brand);
                }
            } else { self.shape(x-4.*s,y-6.*s,x+6.*s,y+6.*s,brand,|px,py| {
                ((px-x+4.*s).min(x+6.*s-px-1.75*(py-y).abs())+0.5).clamp(0.,1.)
            }); }
            if t.duration > 0. {
                let bar = y + 9.*s;
                self.segment((x-11.*s,bar),(x+11.*s,bar),1.5*s,colorref_to_rgb(muted));
                self.segment((x-11.*s,bar),(x+(22.*(position/t.duration).clamp(0.,1.)-11.)*s,bar),2.*s,brand);
            }
        } else { for i in 0..5 {
            let wave = if t.playing {
                (step as f64 * 0.24 + i as f64 * 1.83).sin() * 2.3 + 4.0
            } else {
                0.5
            };
            let x = (w - 32. + i as f64 * 4.6) * s;
            let y = (16. + growth * 22.) * s;
            self.segment((x, y - wave * s), (x, y + wave * s), 2.55 * s, brand);
        }
        }
        if h < 73. {
            return;
        }
        self.reveal.set(ease((h - 73.) / 36.));
        let end = (w - 59.).max(60.);
        if t.duration > 0. {
            let f = (position / t.duration).clamp(0., 1.);
            self.label(
                &stamp(position),
                rect(19., 68., 40., 18.),
                10. * s,
                false,
                muted,
            );
            self.label_right(
                &stamp(t.duration),
                rect(w - 59., 68., 40., 18.),
                10. * s,
                false,
                muted,
            );
            self.segment(
                (59. * s, 77. * s),
                (end * s, 77. * s),
                2.5 * s,
                mix(ink, if light { 0xffffff } else { 0x101010 }, 0.68),
            );
            let dot = (59. + (end - 59.) * f) * s;
            self.segment((59. * s, 77. * s), (dot, 77. * s), 3.2 * s, brand);
            self.disc(dot, 77. * s, 3.5 * s, brand, 1.);
        } else {
            self.hairline(18. * s, (w - 18.) * s, 77. * s, ink, 0.24)
        }
        for i in 0..3 {
            let cx = (w / 2. + (i as f64 - 1.) * 54.) * s;
            let cy = 107. * s;
            let fg = if i == 1 { 0x0022160b } else { ink };
            let alpha = if t.controls[i] { 1. } else { 0.25 };
            self.reveal.set(ease((h - 88.) / 32.) * alpha);
            if i == 1 {
                self.disc(cx, cy, 16. * s, colorref_to_rgb(t.tint), 1.);
            }
            if i == 1 && t.playing {
                for dx in [-3., 3.] {
                    self.segment(
                        (cx + dx * s, cy - 4.3 * s),
                        (cx + dx * s, cy + 4.3 * s),
                        3. * s,
                        fg,
                    );
                }
            } else {
                let dir = if i == 0 { -1. } else { 1. };
                self.shape(
                    cx - 7. * s,
                    cy - 7. * s,
                    cx + 7. * s,
                    cy + 7. * s,
                    fg,
                    |x, y| {
                        let x = (x - cx) * dir / s + if i == 1 { 3.6 } else { 5. };
                        (x.min(9. - x - (y - cy).abs() / s * 1.45) * s + 0.5).clamp(0., 1.)
                    },
                );
                if i != 1 {
                    self.segment(
                        (cx + dir * 5.5 * s, cy - 5. * s),
                        (cx + dir * 5.5 * s, cy + 5. * s),
                        2. * s,
                        fg,
                    );
                }
            }
        }
        if h > 140. {
            self.reveal.set(ease((h - 140.) / 32.));
            self.hairline(18. * s, (w - 18.) * s, 133. * s, ink, 0.16);
            self.disc(23. * s, 153. * s, 3. * s, brand, 1.);
            let app = t.app_label;
            self.label(app, rect(33., 142., 120., 22.), 11. * s, true, ink);
            self.label_right(
                if t.seekable {
                    "点按进度条跳转"
                } else if t.playing {
                    "正在播放"
                } else {
                    "已暂停"
                },
                rect(w - 145., 142., 124., 22.),
                11. * s,
                false,
                muted,
            );
        }
    }
}
