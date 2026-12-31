//! Resolution-independent HUD layout and visibility rules.

/// PengVIn ABI 1.2 `draw2d` text scale is a font multiplier, not a pixel size.
/// Its font atlas already scales with output height, so this is not multiplied
/// by [`HudLayout::ui`].
pub const HUD_TEXT_SCALE: f32 = 1.25;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HudLayout {
    pub ui: f32,
    pub x: f32,
    pub y: f32,
    pub line: f32,
    pub text_scale: f32,
}

impl HudLayout {
    pub const fn row(&self, index: u32) -> f32 {
        self.y + self.line * index as f32
    }

    /// Contains rows `0..=last_row`, with top padding and room for glyph
    /// height/bottom padding.
    pub const fn panel_height(&self, last_row: u32) -> f32 {
        (last_row as f32 + 1.0) * self.line + 15.0 * self.ui
    }
}

pub const fn make_hud_layout(height: u32) -> HudLayout {
    let scaled = height as f32 / 1080.0;
    let ui = if scaled < 0.75 { 0.75 } else { scaled };
    HudLayout {
        ui,
        x: 24.0 * ui,
        y: 24.0 * ui,
        line: 25.0 * ui,
        text_scale: HUD_TEXT_SCALE,
    }
}

/// Hiding the status HUD must not strand controller users without a way to
/// reopen the menu and restore it.  Disabled always wins over both other flags.
pub const fn should_draw_hud(enabled: bool, overlay: bool, menu_open: bool) -> bool {
    enabled && (overlay || menu_open)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.0001
    }

    #[test]
    fn text_scale_is_not_a_pixel_size_or_resolution_multiplier() {
        for height in [720, 1080, 1440, 2160] {
            let layout = make_hud_layout(height);
            assert_eq!(layout.text_scale, HUD_TEXT_SCALE);
            assert_eq!(layout.text_scale, 1.25);
            assert!(layout.text_scale > 0.25 && layout.text_scale < 2.0);
        }
    }

    #[test]
    fn rows_are_separate_and_scale_with_output() {
        let hd = make_hud_layout(1080);
        assert!(near(hd.ui, 1.0));
        assert!(near(hd.x, 24.0));
        assert!(near(hd.y, 24.0));
        assert!(near(hd.line, 25.0));
        for (index, expected) in [24.0, 49.0, 74.0, 99.0, 124.0].into_iter().enumerate() {
            assert!(near(hd.row(index as u32), expected));
        }

        let qhd = make_hud_layout(1440);
        assert!(near(qhd.ui, 4.0 / 3.0));
        assert!(near(qhd.row(1) - qhd.row(0), qhd.line));
        assert!(near(qhd.row(4) - qhd.row(3), qhd.line));
        assert!(qhd.row(1) > qhd.row(0));

        let small = make_hud_layout(720);
        assert!(near(small.ui, 0.75));
        assert_eq!(small.text_scale, hd.text_scale);
        assert!(near(small.x, 18.0));
        assert!(near(small.y, 18.0));
        assert!(near(small.line, 18.75));
    }

    #[test]
    fn minimum_scale_boundary_and_zero_height_match_the_formula() {
        assert_eq!(make_hud_layout(0).ui, 0.75);
        assert_eq!(make_hud_layout(809).ui, 0.75);
        assert_eq!(make_hud_layout(810).ui, 0.75);
        assert!(make_hud_layout(811).ui > 0.75);
        assert_eq!(make_hud_layout(u32::MAX).ui, u32::MAX as f32 / 1080.0);
    }

    #[test]
    fn panels_contain_idle_sequence_paused_and_menu_rows() {
        for height in [1080, 1440, 2160] {
            let layout = make_hud_layout(height);
            assert!(near(layout.panel_height(3), 115.0 * layout.ui));
            assert!(near(layout.panel_height(4), 140.0 * layout.ui));
            assert!(near(layout.panel_height(11), 315.0 * layout.ui));

            let panel_bottom = layout.y - 10.0 * layout.ui + layout.panel_height(4);
            assert!(panel_bottom - layout.row(4) >= 25.0 * layout.ui);
            let menu_bottom = layout.y - 10.0 * layout.ui + layout.panel_height(11);
            assert!(menu_bottom - layout.row(11) >= 25.0 * layout.ui);
        }
    }

    #[test]
    fn layout_methods_are_usable_in_const_contexts() {
        const LAYOUT: HudLayout = make_hud_layout(1080);
        const ROW: f32 = LAYOUT.row(2);
        const PANEL: f32 = LAYOUT.panel_height(4);
        const VISIBLE: bool = should_draw_hud(true, false, true);
        assert_eq!(ROW, 74.0);
        assert_eq!(PANEL, 140.0);
        const { assert!(VISIBLE) };
    }

    #[test]
    fn overlay_hides_status_but_never_strands_the_menu() {
        for enabled in [false, true] {
            for overlay in [false, true] {
                for menu_open in [false, true] {
                    assert_eq!(
                        should_draw_hud(enabled, overlay, menu_open),
                        enabled && (overlay || menu_open)
                    );
                }
            }
        }
        assert!(should_draw_hud(true, true, false));
        assert!(should_draw_hud(true, true, true));
        assert!(!should_draw_hud(true, false, false));
        assert!(should_draw_hud(true, false, true));
        assert!(!should_draw_hud(false, true, false));
        assert!(!should_draw_hud(false, false, true));
    }
}
