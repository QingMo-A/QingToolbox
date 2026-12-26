#[derive(Clone, Copy)]
struct Badge {
    count: usize,
    phase: f64,
    done: Option<f64>,
    brand: u32,
    alpha: u8,
}

impl Badge {
    unsafe fn paint(self, fg: &Foreground, scale: f64, width: i32, light: bool, primary: u32) {
        let mid = width as f64 / 2.0;
        let cy = fg.surface.height as f64 / 2.0;
        if let Some(t) = self.done {
            let c = colorref_to_rgb(if light { 0x047857 } else { 0x54efb6 });
            if t < 0.16 {
                fg.reveal.set(1.0 - t / 0.16);
                Badge {
                    done: None,
                    count: 1,
                    ..self
                }
                .paint(fg, scale, width, light, primary);
                fg.reveal.set(1.0);
            }
            let p = ((t - 0.09) / 0.45).clamp(0.0, 1.0);
            if p == 0.0 {
                return;
            }
            fg.glow(
                mid,
                cy,
                16.0 * scale,
                c,
                0.18 + 0.26 * (-((t - 0.45) * 6.0).powi(2)).exp(),
            );
            let a = (mid - 8.0 * scale, cy);
            let b = (mid - 2.4 * scale, cy + 5.6 * scale);
            let z = (mid + 8.0 * scale, cy - 5.6 * scale);
            let line = |a: (f64, f64), b: (f64, f64), u: f64| {
                fg.segment(
                    a,
                    (a.0 + (b.0 - a.0) * u, a.1 + (b.1 - a.1) * u),
                    2.6 * scale,
                    c,
                )
            };
            line(a, b, (p / 0.34).min(1.0));
            if p > 0.34 {
                line(b, z, (p - 0.34) / 0.66);
            }
            return;
        }
        // Opposite hue, biased toward the readable end of the luminance range.
        let opposite = self.brand ^ 0xffffff;
        let c = colorref_to_rgb(mix(
            opposite,
            if light { 0x080d19 } else { 0xffffff },
            if light { 0.56 } else { 0.53 },
        ));
        let cx = 18.0 * scale;
        let r = 7.3 * scale;
        let angle = self.phase * 4.9 - 1.57;
        let head = (cx + r * angle.cos(), cy + r * angle.sin());
        fg.ring((cx, cy), r, 1.6 * scale, 1.0, c, 0.18);
        fg.glow(head.0, head.1, 6.0 * scale, c, 0.55);
        fg.shape(
            cx - 11.0 * scale,
            cy - 11.0 * scale,
            cx + 11.0 * scale,
            cy + 11.0 * scale,
            c,
            |x, y| {
                let (x, y) = (x - cx, y - cy);
                let u = (angle - y.atan2(x)).rem_euclid(std::f64::consts::TAU);
                let power = (1.0 - u / 5.2).max(0.0);
                (0.5 + scale * (0.55 + 0.65 * power) - (x.hypot(y) - r).abs()).clamp(0.0, 1.0)
                    * power
            },
        );
        fg.disc(head.0, head.1, 1.55 * scale, c, 1.0);
        let label = self.count.to_string();
        let w = fg
            .measure(&label, width, 15.0 * scale, true, DT_SINGLELINE)
            .0;
        let left = ((width + (29.0 * scale) as i32 - w) / 2).max((29.0 * scale) as i32);
        fg.label(
            &label,
            RECT {
                left,
                top: 0,
                right: width - 2,
                bottom: (32.0 * scale).round() as i32,
            },
            15.0 * scale,
            true,
            primary,
        );
    }
}

#[derive(Default)]
pub struct Satellite {
    pub original: Bounds,
    last: Option<(Bounds, u64, Settings)>,
    window: Option<crate::win32::IslandWindow>,
    count: usize,
    completed: Option<Instant>,
    renderer: Renderer,
    start: Option<Instant>,
}
impl Satellite {
    pub fn change(&mut self, count: usize, done: bool) {
        self.completed = (done && count == 0 && self.count > 0).then(Instant::now);
        self.count = count;
        self.last = None;
        self.renderer.last_frame = None;
    }

    pub fn draw(
        &mut self,
        parent: &Renderer,
        main: Option<&crate::win32::IslandWindow>,
        monitor: Option<&crate::display::MonitorMetrics>,
        anchor: Bounds,
        settings: &Settings,
    ) -> Option<Duration> {
        let age = self.completed.map(|t| t.elapsed().as_secs_f64());
        if !settings.codex_satellite
            || !main.is_some_and(|w| w.is_visible())
            || (self.count == 0 && !age.is_some_and(|a| a < 1.75))
        {
            if self.window.is_some() {
                self.renderer.clear();
            }
            self.window = None;
            self.original = Bounds::default();
            self.start = None;
            self.last = None;
            self.renderer.last_frame = None;
            return None;
        }
        let m = monitor?;
        let scale = m.scale * settings.scale;
        let width = (if self.count > 99 {
            78.0
        } else if self.count > 9 {
            66.0
        } else {
            58.0
        } * scale)
            .round() as i32;
        let height = (32.0 * scale).round() as i32;
        let gap = (9.0 * scale).round() as i32;
        let right = anchor.x + anchor.width + gap;
        let left = anchor.x - gap - width;
        let edge = m.x + m.width as i32;
        let mut x = if right + width <= edge { right } else { left };
        let mut y = anchor.y;
        if x < m.x {
            x = anchor.x;
            y = if y >= m.y + height + gap {
                y - height - gap
            } else {
                y + anchor.height + gap
            };
        }
        let bounds = Bounds {
            x: x.clamp(m.x, (edge - width).max(m.x)),
            y: y.clamp(m.y, (m.y + m.height as i32 - height).max(m.y)),
            width,
            height,
        };
        self.original = bounds;
        self.renderer.fold = parent.fold;
        let mut bounds = crate::avoid::fold(bounds, m, settings, parent.fold, true);
        // Keep both light strips together even when the full capsule is very wide.
        let folded_main = crate::avoid::fold(anchor, m, settings, 1.0, false);
        let folded_width = crate::avoid::fold(self.original, m, settings, 1.0, true).width;
        let target = if x < anchor.x {
            folded_main.x - gap - folded_width
        } else {
            folded_main.x + folded_main.width + gap
        };
        bounds.x = (x as f64 + (target - x) as f64 * parent.fold).round() as i32;
        bounds.x = bounds.x.clamp(m.x, (edge - bounds.width).max(m.x));
        let time = self
            .start
            .get_or_insert_with(Instant::now)
            .elapsed()
            .as_secs_f64();

        let reduced = settings.reduced_motion;
        let opacity = if reduced {
            1.0
        } else {
            let u = (time / 0.22).min(1.0);
            (1.0 - (1.0 - u).powi(3)) * age.map_or(1.0, |a| ((1.75 - a) / 0.25).clamp(0.0, 1.0))
        };
        let alpha = (opacity * 255.0).round() as u8;
        let style = main?.material();
        if self
            .window
            .as_ref()
            .is_some_and(|w| w.requested_style() != style)
        {
            self.renderer.clear();
            self.window = None;
        }
        let delay = Some(Duration::from_millis(33));
        let frame = (time * 30.0) as u64;
        if parent.fold == 1.0
            && age.is_none()
            && self
                .last
                .as_ref()
                .is_some_and(|(b, _, s)| *b == bounds && s == settings)
        {
            if let Some(window) = &self.window {
                self.renderer.update_halo(window, bounds, scale, settings);
                return None;
            }
        }
        if self.window.is_some()
            && self
                .last
                .as_ref()
                .is_some_and(|(b, f, s)| *b == bounds && *f == frame && s == settings)
        {
            return delay;
        }
        if self.window.is_none() {
            self.window = crate::win32::IslandWindow::create(style).ok();
        }
        let window = self.window.as_ref()?;
        window.set_click_through(true);
        window.apply(bounds, false, scale).ok()?;
        if style.samples_backdrop() {
            let source = parent.gpu.as_ref()?;
            if !self
                .renderer
                .gpu
                .as_mut()
                .is_some_and(|gpu| gpu.follow(source))
            {
                self.renderer.gpu = unsafe { source.companion(window.handle(), bounds) };
                if !self
                    .renderer
                    .gpu
                    .as_mut()
                    .is_some_and(|gpu| gpu.follow(source))
                {
                    return delay;
                }
            }
            self.renderer.gpu.as_mut()?.alpha = alpha as f32 / 255.0;
        }
        self.renderer.badge = Some(Badge {
            count: self.count,
            phase: if reduced { 0.0 } else { time },
            done: age.map(|a| if reduced { 1.0 } else { a }),
            brand: settings.brand.unwrap_or(0x2563eb),
            alpha,
        });
        self.renderer.last_frame = None;
        if draw(
            &mut self.renderer,
            window,
            Placement {
                bounds,
                cover: bounds,
                scale,
            },
            &IslandModel::new(),
            settings,
            1.0,
        )
        .is_ok()
        {
            window.set_visible(true);
            self.renderer.update_halo(window, bounds, scale, settings);
            if let Some((b, f, s)) = &mut self.last {
                *b = bounds;
                *f = frame;
                if s != settings {
                    s.clone_from(settings);
                }
            } else {
                self.last = Some((bounds, frame, settings.clone()));
            }
        }
        if reduced && !style.samples_backdrop() {
            age.map(|a| Duration::from_secs_f64((1.76 - a).max(0.01)))
        } else {
            delay
        }
    }
}

#[cfg(test)]
#[test]
#[ignore = "creates a temporary native overlay on the Windows desktop"]
fn satellite_draws_and_retires_after_success() {
    let m = crate::win32::primary_monitor().unwrap();
    let main = crate::win32::IslandWindow::create(SurfaceStyle::Translucent).unwrap();
    let bounds = Bounds {
        x: m.x + 100,
        y: m.y + 200,
        width: 230,
        height: 32,
    };
    main.set_click_through(true);
    main.apply(bounds, false, 1.0).unwrap();
    main.set_visible(true);
    let mut sat = Satellite::default();
    let settings = Settings::default();
    sat.change(2, false);
    sat.draw(
        &Renderer::default(),
        Some(&main),
        Some(&m),
        bounds,
        &settings,
    );
    assert!(sat.window.as_ref().unwrap().is_visible());
    sat.change(0, false);
    sat.draw(
        &Renderer::default(),
        Some(&main),
        Some(&m),
        bounds,
        &settings,
    );
    assert!(sat.window.is_none());
    sat.change(1, false);
    sat.change(0, true);
    for _ in 0..18 {
        sat.draw(
            &Renderer::default(),
            Some(&main),
            Some(&m),
            bounds,
            &settings,
        );
        assert!(sat.window.as_ref().unwrap().is_visible());
        std::thread::sleep(Duration::from_millis(33));
    }
    sat.completed = Some(Instant::now() - Duration::from_secs(2));
    sat.draw(
        &Renderer::default(),
        Some(&main),
        Some(&m),
        bounds,
        &settings,
    );
    assert!(sat.window.is_none());
}
