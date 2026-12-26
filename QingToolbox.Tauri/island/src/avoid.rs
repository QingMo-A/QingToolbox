use crate::{display::MonitorMetrics, overlay::Bounds, settings::Settings};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Avoidance {
    amount: f64,
    last: Option<Instant>,
    outside: Option<Instant>,
    pub through: bool,
    pub active: bool,
}
impl Avoidance {
    pub fn held(keys: &[u16], down: impl Fn(i32) -> bool) -> bool {
        !keys.is_empty() && keys.iter().all(|&key| down(key as i32) || (key == 91 && down(92)))
    }
    pub fn near(b: Bounds, (x, y): (i32, i32), pad: i32) -> bool {
        !b.is_empty()
            && x >= b.x - pad
            && x < b.x + b.width + pad
            && y >= b.y - pad
            && y < b.y + b.height + pad
    }
    pub fn tick(
        &mut self,
        now: Instant,
        near: bool,
        ctrl: bool,
        expanded: bool,
        settings: &Settings,
    ) -> bool {
        let old = (self.amount, self.through, self.active);
        let bypass = ctrl != settings.ctrl_to_avoid || expanded || !settings.smart_avoid;
        self.through = settings.click_through || !bypass;
        if bypass || near {
            self.outside = None;
            self.active = !bypass;
        } else if self.active
            && now.duration_since(*self.outside.get_or_insert(now))
                >= Duration::from_millis(settings.avoid_delay_ms.into())
        {
            self.active = false;
        }
        let dt = self
            .last
            .replace(now)
            .map_or(0.016, |t| now.duration_since(t).as_secs_f64().min(0.05));
        let duration = if self.active {
            settings.avoid_shrink_ms
        } else {
            settings.avoid_restore_ms
        };
        self.amount = if settings.reduced_motion || !settings.smart_avoid || duration == 0 {
            self.active as u8 as f64
        } else if self.active {
            (self.amount + dt * 1000.0 / duration as f64).min(1.0)
        } else {
            (self.amount - dt * 1000.0 / duration as f64).max(0.0)
        };
        old != (self.amount, self.through, self.active)
    }
    pub fn progress(&self) -> f64 {
        self.amount * self.amount * (3.0 - 2.0 * self.amount)
    }
}

pub fn fold(b: Bounds, m: &MonitorMetrics, s: &Settings, p: f64, mini: bool) -> Bounds {
    if p <= 0.0 {
        return b;
    }
    let scale = m.scale * s.scale;
    let lerp = |a: i32, z: f64| (a as f64 + (z - a as f64) * p).round() as i32;
    let w = lerp(
        b.width,
        ((if mini { 20.0 } else { 84.0 }) * scale).min(b.width as f64),
    );
    let h = lerp(
        b.height,
        (if s.surface_style == crate::settings::SurfaceStyle::Liquid {
            7.0
        } else {
            3.0
        }) * scale,
    )
    .max(2);
    let edge = if s.anchor.grows_downward() {
        m.y as f64 + 3.0 * scale
    } else {
        (m.y + m.height as i32 - h) as f64 - 3.0 * scale
    };
    Bounds {
        x: b.x + (b.width - w) / 2,
        y: lerp(b.y, edge),
        width: w,
        height: h,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn held_chord_and_defaults() {
        let mut s: Settings = serde_json::from_str(r#"{"smartAvoid":true}"#).unwrap();
        assert_eq!(s.avoid_keys, [17]);
        assert!(!s.hide_while_held);
        s.apply(serde_json::from_str(r#"{"avoidKeys":[17,16,72],"hideWhileHeld":true}"#).unwrap());
        let saved: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(saved.avoid_keys, [16,17,72]);
        assert!(saved.hide_while_held);
        assert!(!Avoidance::held(&[17, 16, 72], |key| key != 72));
        assert!(Avoidance::held(&[91, 72], |key| key == 92 || key == 72));
        s.avoid_keys = vec![0];
        s.normalize();
        assert_eq!(s.avoid_keys, [17]);
    }
    #[test]
    fn custom_timings_and_legacy_defaults() {
        let mut s: Settings = serde_json::from_str(r#"{"smartAvoid":true}"#).unwrap();
        assert!(s.ctrl_to_avoid);
        s.ctrl_to_avoid = false;
        assert_eq!(
            (
                s.avoid_distance,
                s.avoid_shrink_ms,
                s.avoid_delay_ms,
                s.avoid_restore_ms
            ),
            (20, 200, 300, 200)
        );
        s.apply(serde_json::from_str(r#"{"avoidDistance":42,"avoidShrinkMs":100,"avoidDelayMs":500,"avoidRestoreMs":400}"#).unwrap());
        let mut a = Avoidance::default();
        let start = Instant::now();
        let mut step = |ms, near| {
            a.tick(start + Duration::from_millis(ms), near, false, false, &s);
            a.amount
        };
        step(0, false);
        assert_eq!(step(50, true), 0.5);
        assert_eq!(step(100, true), 1.0);
        step(150, false);
        assert_eq!(step(649, false), 1.0);
        assert_eq!(step(699, false), 0.875);
        s.apply(
            serde_json::from_str(
                r#"{"avoidDistance":999,"avoidShrinkMs":0,"avoidDelayMs":0,"avoidRestoreMs":0}"#,
            )
            .unwrap(),
        );
        assert_eq!(s.avoid_distance, 200);
        a.tick(start + Duration::from_millis(710), true, false, false, &s);
        assert_eq!(a.progress(), 1.0);
        a.tick(start + Duration::from_millis(720), false, false, false, &s);
        assert_eq!(a.progress(), 0.0);
    }
    #[test]
    fn ctrl_only_by_default() {
        let s = Settings::default();
        let mut a = Avoidance::default();
        for (ctrl, expanded, fold) in [(false,false,false),(true,false,true),(false,false,false),(true,true,false)] {
            a.tick(Instant::now(),true,ctrl,expanded,&s);
            assert_eq!((a.active,a.through),(fold,fold));
        }
    }
    #[test]
    fn leave_reenter_ctrl_and_expansion() {
        let s = Settings { ctrl_to_avoid: false, ..Default::default() };
        let mut a = Avoidance::default();
        let start = Instant::now();
        let mut step = |ms, near, ctrl, expanded| {
            a.tick(start + Duration::from_millis(ms), near, ctrl, expanded, &s);
            (a.active, a.through)
        };
        assert_eq!(step(0, true, false, false), (true, true));
        step(20, false, false, false);
        assert!(step(319, false, false, false).0);
        step(320, true, false, false);
        step(330, false, false, false);
        assert!(step(629, false, false, false).0);
        assert!(!step(630, false, false, false).0);
        assert_eq!(step(650, true, true, false), (false, false));
        assert_eq!(step(670, true, false, true), (false, false));
        assert_eq!(step(690, true, false, false), (true, true));
    }
}
