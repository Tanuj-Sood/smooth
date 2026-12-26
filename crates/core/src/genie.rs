//! Where a bar icon sits on the screen, for the minimise animation.
//!
//! Windows asks the shell where a minimising window should fly to
//! (`HSHELL_GETMINRECT`). The answer is a rectangle of `i16` screen
//! coordinates. This module only does the arithmetic: given the Apps
//! island's place in interface units, which app button, and the screen's
//! origin and scale, it works out that rectangle — or refuses, when the
//! answer would not fit or would not be sane. Refusing is always safe:
//! Windows then uses its own animation.

/// The Apps island's resting geometry, in interface units. These mirror
/// `views::bar` (`SLOT`, the 5-unit gaps, the 38×34 button, 40 tall);
/// they are restated here so the arithmetic can be tested without Windows.
pub const SLOT: f32 = 42.0;
pub const GAP: f32 = 5.0;
pub const BUTTON_W: f32 = 38.0;
pub const BUTTON_H: f32 = 34.0;
pub const ISLAND_H: f32 = 40.0;

/// A monitor in physical pixels, and how many of them one interface unit
/// takes on it.
#[derive(Clone, Copy, Debug)]
pub struct Screen {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub scale: f32,
}

/// The screen rectangle of the `index`-th app button (0-based, after the
/// Start button) in an Apps island at (`island_x`, `island_y`) interface
/// units on `screen`.
///
/// `None` when the scale is not usable, the rectangle would fall outside
/// the monitor, or it would not fit the `i16` coordinates the shell-hook
/// answer carries.
pub fn icon_rect(island_x: f32, island_y: f32, index: usize, screen: Screen) -> Option<(i16, i16, i16, i16)> {
    let (origin_x, origin_y, monitor_w, monitor_h, scale) = (screen.x, screen.y, screen.w, screen.h, screen.scale);
    if !scale.is_finite() || scale <= 0.0 || monitor_w <= 0 || monitor_h <= 0 {
        return None;
    }
    // Start button first, then the apps, each in its own slot.
    let slot_x = island_x + GAP + SLOT * (index as f32 + 1.0);
    let cx = slot_x + SLOT / 2.0;
    let cy = island_y + ISLAND_H / 2.0;
    let left = origin_x as f32 + (cx - BUTTON_W / 2.0) * scale;
    let top = origin_y as f32 + (cy - BUTTON_H / 2.0) * scale;
    let right = origin_x as f32 + (cx + BUTTON_W / 2.0) * scale;
    let bottom = origin_y as f32 + (cy + BUTTON_H / 2.0) * scale;
    // Wholly on this monitor, with a sane size, before answering.
    if left < origin_x as f32 || top < origin_y as f32 || right > (origin_x + monitor_w) as f32 || bottom > (origin_y + monitor_h) as f32 || right - left < 8.0 || bottom - top < 8.0 {
        return None;
    }
    let fit = |v: f32| -> Option<i16> {
        let v = v.round();
        (v >= i16::MIN as f32 && v <= i16::MAX as f32).then_some(v as i16)
    };
    // Inset a little: a rect flush with the screen edge (bottom bar) can
    // be ignored by the animation; the icon centre is what matters.
    Some((fit(left + 4.0)?, fit(top + 4.0)?, fit(right - 4.0)?, fit(bottom - 4.0)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_app_sits_after_start() {
        // Island at x=1000 on a 2560×1600 screen at 125%: Start occupies
        // 1005..1047, the first app 1047..1089, centred at 1068 units.
        let r = icon_rect(1000.0, 1240.0, 0, Screen { x: 0, y: 0, w: 2560, h: 1600, scale: 1.25 }).unwrap();
        assert_eq!(r, (1315, 1558, 1355, 1592));
    }

    #[test]
    fn later_apps_step_by_slot() {
        let a = icon_rect(1000.0, 1240.0, 0, Screen { x: 0, y: 0, w: 2560, h: 1600, scale: 1.25 }).unwrap();
        let b = icon_rect(1000.0, 1240.0, 3, Screen { x: 0, y: 0, w: 2560, h: 1600, scale: 1.25 }).unwrap();
        assert_eq!(b.0 - a.0, (SLOT * 3.0 * 1.25).round() as i16);
        assert_eq!(b.1, a.1);
    }

    #[test]
    fn second_monitor_origin_is_added() {
        let r = icon_rect(100.0, 100.0, 0, Screen { x: 2560, y: -200, w: 1920, h: 1080, scale: 1.0 }).unwrap();
        assert!(r.0 > 2560 && r.1 > -200);
    }

    #[test]
    fn refuses_off_monitor_and_bad_scale() {
        assert_eq!(icon_rect(5000.0, 100.0, 0, Screen { x: 0, y: 0, w: 2560, h: 1600, scale: 1.25 }), None);
        assert_eq!(icon_rect(100.0, 100.0, 0, Screen { x: 0, y: 0, w: 2560, h: 1600, scale: 0.0 }), None);
        assert_eq!(icon_rect(100.0, 100.0, 0, Screen { x: 0, y: 0, w: 2560, h: 1600, scale: f32::NAN }), None);
    }
}
