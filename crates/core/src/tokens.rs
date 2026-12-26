//! Design tokens: one spacing ramp, one type scale, one set of state
//! layers, shared by bar, pill, panels and settings so rhythm comes from
//! rules, not eyeballing. Values only; nothing here runs at idle.

/// 4px spacing ramp (Fluent/Atlassian style). Every padding and gap in
/// the shell is one of these steps.
pub mod space {
    pub const XS: f32 = 4.0;
    pub const S: f32 = 8.0;
    pub const M: f32 = 12.0;
    pub const L: f32 = 16.0;
    pub const XL: f32 = 20.0;
    pub const XXL: f32 = 24.0;
    pub const XXXL: f32 = 32.0;
    pub const RAMP: [f32; 7] = [XS, S, M, L, XL, XXL, XXXL];
}

/// One type scale for pill, islands, panels and settings.
pub mod text {
    pub const CAPTION: f32 = 11.0;
    pub const BODY: f32 = 13.0;
    pub const TITLE: f32 = 15.0;
    pub const HEADLINE: f32 = 19.0;
    pub const DISPLAY: f32 = 24.0;
    pub const SCALE: [f32; 5] = [CAPTION, BODY, TITLE, HEADLINE, DISPLAY];
}

/// Interaction state layers (Material/Fluent): the same hover, pressed
/// and focus treatment on every clickable thing.
pub mod state {
    /// Alpha of the hover wash over a surface.
    pub const HOVER_ALPHA: f32 = 0.06;
    /// Alpha of the pressed wash; always stronger than hover.
    pub const PRESSED_ALPHA: f32 = 0.10;
    /// Keyboard focus ring width.
    pub const FOCUS_RING: f32 = 2.0;
    /// Smallest comfortable hit target; bar slots already exceed it.
    pub const HIT_MIN: f32 = 40.0;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn spacing_is_a_4px_ramp() {
        for step in space::RAMP {
            assert_eq!(step % 4.0, 0.0, "{step} off the 4px ramp");
        }
        assert!(space::RAMP.windows(2).all(|w| w[0] < w[1]));
    }
    #[test]
    fn type_scale_ascends() {
        assert!(text::SCALE.windows(2).all(|w| w[0] < w[1]));
    }
    #[test]
    fn pressed_reads_stronger_than_hover() {
        let (hover, pressed, hit) = (state::HOVER_ALPHA, state::PRESSED_ALPHA, state::HIT_MIN);
        assert!(pressed > hover);
        assert!(hit >= 40.0);
    }
}
