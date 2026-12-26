use super::*;

#[test]
fn four_cards_fit_default_expanded_row() {
    let values = crate::text_template::Values::from([("codex.remaining".into(), Some("72%".into()))]);
    let doc = crate::rich_text::render(
        "{card.codex.remaining}{card.claude.remaining}{card.gemini.remaining}{card.deepseek.remaining}",
        &values, "",
    );
    unsafe {
        let fg = Foreground::new(296, 80).unwrap();
        fg.widget_scale.set((1., true));
        let rows = fg.rich_rows(&doc.lines[0], 296, 20., 2);
        assert_eq!(rows.len(), 1);
        fg.rich_line(&rows[0], RECT { left: 0, top: 0, right: 296, bottom: 80 }, 20., 0xffffff, 0xffffff, None);
        let pixels = std::slice::from_raw_parts(fg.surface.pixels, 296 * 80);
        for x in [40, 112, 184, 256] {
            for band in [0..57, 57..80] {
                assert!(band.into_iter().any(|y| pixels[y * 296 + x - 28..y * 296 + x + 28].iter().any(|p| *p != 0)));
            }
        }
    }
}
impl Foreground {
    unsafe fn symbol(&self, name: &str, x: f64, y: f64, d: f64, color: u32) {
        // 96x96 alpha masks compiled from WebUI/src/island/icons with resvg.
        let mask = match name {
            "codex" => include_bytes!("../codex.alpha"),
            "claude" => include_bytes!("../claude.alpha"),
            "gemini" => include_bytes!("../gemini.alpha"),
            "deepseek" => include_bytes!("../deepseek.alpha"),
            _ => {
                self.shape(
                    x - d * 0.34,
                    y - d * 0.5,
                    x + d * 0.34,
                    y + d * 0.5,
                    color,
                    |a, b| {
                        let dx = (a - x).abs() - d * 0.21;
                        let dy = (b - y).abs() - d * 0.36;
                        let dist = dx.max(0.).hypot(dy.max(0.)) + dx.max(dy).min(0.) - d * 0.08;
                        0.5 + d * 0.05 - dist.abs()
                    },
                );
                self.disc(x, y + d * 0.26, d * 0.06, color, 1.);
                return;
            }
        };
        let (l, t) = (x - d / 2., y - d / 2.);
        self.shape(l, t, l + d, t + d, color, |px, py| {
            let mut sum = 0u32;
            for i in 0..4 {
                for j in 0..4 {
                    let a = ((px - l - 0.375 + i as f64 * 0.25) * 96. / d).floor() as i32;
                    let b = ((py - t - 0.375 + j as f64 * 0.25) * 96. / d).floor() as i32;
                    if (0..96).contains(&a) && (0..96).contains(&b) {
                        sum += mask[(b * 96 + a) as usize] as u32
                    }
                }
            }
            sum as f64 / 4080.
        });
    }
    pub(super) unsafe fn draw_widget(&self, w: &crate::rich_text::widget::Widget, r: RECT, ink: u32) {
        let (s, expanded) = self.widget_scale.get();
        let card = w.card(expanded);
        let d = (w.diameter(expanded) * s).min((r.bottom - r.top) as f64);
        let x = (r.left + r.right) as f64 / 2.;
        let y = (r.top + r.bottom) as f64 / 2. - if card { 11. * s } else { 0. };
        if w.mode == "icon" {
            self.symbol(&w.name, x, y, d, ink);
            return;
        }
        let stroke = if w.thickness == 0 {
            (d * 0.06).max(1.7 * s)
        } else {
            (w.thickness as f64 * s).min(d / 5.)
        };
        let radius = (d - stroke) / 2.;
        self.ring((x, y), radius, stroke, 1., ink, 0.21);
        if let Some(n) = w.percent {
            self.ring(
                (x, y),
                radius,
                stroke,
                n as f64 / 100.,
                colorref_to_rgb(w.color),
                if w.stale { 0.55 } else { 1. },
            );
        }
        if w.center == "percent" || (card && w.center == "auto") {
            let text = w
                .percent
                .map(|n| format!("{n}%"))
                .or_else(||w.amount.clone()).unwrap_or_else(|| "—".into());
            let font = d * (1.25 / text.chars().count().max(1) as f64).min(0.245);
            let width = self.measure(&text, 4096, font, false, DT_SINGLELINE).0;
            self.label(
                &text,
                RECT {
                    left: (x - width as f64 / 2.).round() as i32,
                    right: r.right,
                    top: (y - d / 2.).round() as i32,
                    bottom: (y + d / 2.).round() as i32,
                },
                font,
                false,
                ink,
            );
        } else {
            self.symbol(&w.name, x, y, d * 0.51, ink)
        }
        if w.stale {
            self.disc(
                x + radius * 0.71,
                y + radius * 0.71,
                2.1 * s,
                colorref_to_rgb(0xffb453),
                1.,
            )
        }
        if card {
            let cy = y + d / 2. + 11. * s;
            let width = self
                .measure(&w.label, 4096, 10. * s, false, DT_SINGLELINE)
                .0;
            let left = (x - (width as f64 + 15. * s) / 2.).max(r.left as f64 + 2. * s);
            self.symbol(&w.name, left + 6. * s, cy, 12. * s, ink);
            self.label(
                &w.label,
                RECT {
                    left: (left + 15. * s).round() as i32,
                    top: (cy - 9. * s).round() as i32,
                    bottom: (cy + 9. * s).round() as i32,
                    right: r.right,
                },
                10. * s,
                false,
                ink,
            );
        }
    }
}
