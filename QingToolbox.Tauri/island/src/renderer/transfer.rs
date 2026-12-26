use super::*;
#[test]
fn success_mark_centers_on_actual_height() {
    for s in [1., 1.25, 2.] {
        let width = (188. * s) as i32;
        let height = (36. * s) as i32;
        unsafe {
            let fg = Foreground::new(width, height).unwrap();
            fg.transfer(&Face::Sending("success".into(), 24, None), s, 188., 36., 0xffffff, 0xcccccc, 0x2563eb, false);
            let pixels = std::slice::from_raw_parts(fg.surface.pixels, (width * height) as usize);
            let rows: Vec<_> = pixels.chunks(width as usize).enumerate()
                .filter(|(_, row)| row[..(36. * s) as usize].iter().any(|p| *p >> 24 > 160))
                .map(|(i, _)| i as i32).collect();
            assert!((rows[0] + rows.last().unwrap() + 1 - height).abs() <= 1);
        }
    }
}

#[test]
fn transfer_faces_have_visible_ink() {
    for face in [
        Face::Devices(
            vec![crate::file_drop::Target {
                id: "test".into(),
                name: "主力机".into(),
                platform: "android".into(),
                intimate: true,
            }],
            0,
            1,
            Some(0),
        ),
        Face::Sending("sending".into(), 14, Some((1, 2, Some(48)))),
        Face::Sending("success".into(), 21, None),
    ] {
        let (w, h) = face.size();
        unsafe {
            let fg = Foreground::new(w as i32, h as i32).unwrap();
            fg.transfer(&face, 1., w, h, 0xffffff, 0xcccccc, 0x2563eb, false);
            let pixels = std::slice::from_raw_parts(fg.surface.pixels, (w * h) as usize);
            assert!(pixels.iter().filter(|p| **p != 0).count() > 100);
        }
    }
}
use crate::file_drop::{Face, PAGE};
impl Foreground {
    unsafe fn transfer_label(
        &self,
        text: &str,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        size: f64,
        s: f64,
        color: u32,
    ) {
        let px = |v: f64| (v * s).round() as i32;
        let rect = RECT {
            left: px(x - w / 2.).max(0),
            right: px(x + w / 2.).min(self.surface.width),
            top: px(y).max(0),
            bottom: px(y + h).min(self.surface.height),
        };
        if rect.left >= rect.right || rect.top >= rect.bottom {
            return;
        }
        self.coverage.bar(rect, 0);
        self.coverage.text(
            text,
            rect,
            size * s,
            true,
            0xffffff,
            DT_SINGLELINE | DT_VCENTER | DT_CENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
        self.paint(rect, color);
    }
    pub(super) unsafe fn transfer(
        &self,
        face: &Face,
        s: f64,
        w: f64,
        h: f64,
        ink: u32,
        muted: u32,
        brand: u32,
        light: bool,
    ) {
        let accent = colorref_to_rgb(mix(
            brand,
            if light { 0x081935 } else { 0xffffff },
            if light { 0.24 } else { 0.49 },
        ));
        let mid = w / 2.;
        match face {
            Face::Devices(items, start, total, hover) => {
                let title = if items.is_empty() {
                    "文件快传".to_string()
                } else if *total > PAGE {
                    format!(
                        "拖到设备发送   ·   滚轮翻页  {}/{}",
                        start / PAGE + 1,
                        total.div_ceil(PAGE)
                    )
                } else {
                    "拖到设备发送".to_owned()
                };
                self.transfer_label(&title, mid, 4., w - 24., 26., 12., s, ink);
                if items.is_empty() {
                    self.transfer_label("暂无在线设备", mid, 42., w - 20., 32., 13., s, muted);
                    return;
                }
                self.reveal.set(((h - 32.) / 78.).clamp(0., 1.));
                for (i, target) in items.iter().enumerate() {
                    let x = mid + (i as f64 - (items.len() - 1) as f64 / 2.) * 94.;
                    let on = *hover == Some(start + i);
                    let cx = x * s;
                    let cy = (if on { 53. } else { 56. }) * s;
                    self.shape(
                        cx - 44. * s,
                        34. * s,
                        cx + 44. * s,
                        102. * s,
                        if on { accent } else { ink },
                        |u, v| {
                            let d =
                                rounded_distance(u - cx, v - 68. * s, 44. * s, 34. * s, 15. * s);
                            (0.5 - d).clamp(0., 1.)
                                * if on {
                                    0.20 + 0.57 * (1.5 - d.abs()).clamp(0., 1.)
                                } else {
                                    0.073
                                }
                        },
                    );
                    let c = if on { accent } else { ink };
                    if on {
                        self.glow(cx, cy, 22. * s, accent, 0.26);
                    }
                    let phone = target.platform == "android";
                    let (a, b) = if phone {
                        (6. * s, 10. * s)
                    } else {
                        (11. * s, 7. * s)
                    };
                    self.shape(
                        cx - a - 2. * s,
                        cy - b - 2. * s,
                        cx + a + 2. * s,
                        cy + b + 2. * s,
                        c,
                        |u, v| {
                            (0.5 + s - rounded_distance(u - cx, v - cy, a, b, 2.5 * s).abs())
                                .clamp(0., 1.)
                        },
                    );
                    if phone {
                        self.segment(
                            (cx - 1.5 * s, cy + 7. * s),
                            (cx + 1.5 * s, cy + 7. * s),
                            1.4 * s,
                            c,
                        );
                    } else {
                        self.segment((cx, cy + 7. * s), (cx, cy + 11. * s), 1.6 * s, c);
                        self.segment(
                            (cx - 5. * s, cy + 11. * s),
                            (cx + 5. * s, cy + 11. * s),
                            1.6 * s,
                            c,
                        );
                    }
                    self.transfer_label(&target.name, x, 72., 80., 24., 11.5, s, c);
                }
                self.reveal.set(1.);
            }
            Face::Sending(phase, step, progress) => {
                let cy = h * s / 2.;
                let cx = 21. * s;
                let t = *step as f64 * 0.033;
                let text = match phase.as_str() {
                    "success" => {
                        Badge {
                            phase: t,
                            count: 1,
                            done: Some(t.min(0.95)),
                            brand,
                            alpha: 255,
                        }
                        .paint(self, s, (42. * s) as i32, light, ink);
                        "文件已发送"
                    }
                    "attention" => {
                        self.transfer_label("!", 21., 0., 18., h, 16., s, accent);
                        "请查看文件传输"
                    }
                    _ => {
                        self.ring((cx, cy), 10. * s, 1.5 * s, 1., accent, 0.22);
                        for j in 0..24 {
                            let angle = t * 4.9 - j as f64 * 0.14;
                            let (x, y) = (cx + 10. * s * angle.cos(), cy + 10. * s * angle.sin());
                            self.disc(x, y, 1.35 * s, accent, 1. - j as f64 / 24.);
                            if j == 0 {
                                self.glow(x, y, 6. * s, accent, 0.48);
                            }
                        }
                        self.segment((cx, cy + 4. * s), (cx, cy - 4. * s), 1.6 * s, ink);
                        for sign in [-1., 1.] {
                            self.segment(
                                (cx, cy - 4. * s),
                                (cx + sign * 3.5 * s, cy - 0.5 * s),
                                1.6 * s,
                                ink,
                            );
                        }
                        "正在发送文件"
                    }
                };
                let label = match progress {
                    Some((i, n, Some(percent))) => format!("发送中  {i}/{n}  ·  {percent}%"),
                    Some((i, n, None)) => format!("等待接收  {i}/{n}"),
                    _ => text.to_owned(),
                };
                self.transfer_label(&label, mid + 10., 0., w - 54., h, 12.5, s, ink);
            }
        }
    }
}
