#include <gunfu/hud.hpp>

#include <cassert>
#include <cmath>
#include <cstdint>
#include <iostream>

namespace {

bool near(float a, float b) {
    return std::abs(a - b) < 0.0001F;
}

void test_text_scale_is_not_a_pixel_size_or_resolution_multiplier() {
    for (uint32_t height : {720U, 1080U, 1440U, 2160U}) {
        const gunfu::HudLayout layout = gunfu::make_hud_layout(height);
        assert(layout.text_scale == gunfu::kHudTextScale);
        assert(layout.text_scale == 1.25F);
        assert(layout.text_scale > 0.25F && layout.text_scale < 2.0F);
    }
}

void test_rows_are_separate_and_scale_with_output() {
    const gunfu::HudLayout hd = gunfu::make_hud_layout(1080U);
    assert(near(hd.ui, 1.0F));
    assert(near(hd.x, 24.0F) && near(hd.y, 24.0F) && near(hd.line, 25.0F));
    assert(near(hd.row(0U), 24.0F));
    assert(near(hd.row(1U), 49.0F));
    assert(near(hd.row(2U), 74.0F));
    assert(near(hd.row(3U), 99.0F));
    assert(near(hd.row(4U), 124.0F));

    const gunfu::HudLayout qhd = gunfu::make_hud_layout(1440U);
    assert(near(qhd.ui, 4.0F / 3.0F));
    assert(near(qhd.row(1U) - qhd.row(0U), qhd.line));
    assert(near(qhd.row(4U) - qhd.row(3U), qhd.line));
    assert(qhd.row(1U) > qhd.row(0U));

    const gunfu::HudLayout small = gunfu::make_hud_layout(720U);
    assert(near(small.ui, 0.75F));
    assert(small.text_scale == hd.text_scale);
}

void test_panels_contain_idle_sequence_paused_and_menu_rows() {
    for (uint32_t height : {1080U, 1440U, 2160U}) {
        const gunfu::HudLayout layout = gunfu::make_hud_layout(height);
        assert(near(layout.panel_height(3U), 115.0F * layout.ui));
        assert(near(layout.panel_height(4U), 140.0F * layout.ui));
        assert(near(layout.panel_height(10U), 290.0F * layout.ui));

        // Panel origin is y - 10*ui. These bounds leave room below the last row's top
        // for the measured 15..34 px glyphs and at least 10*ui of bottom padding.
        const float panel_bottom = layout.y - 10.0F * layout.ui + layout.panel_height(4U);
        assert(panel_bottom - layout.row(4U) >= 25.0F * layout.ui);
        const float menu_bottom = layout.y - 10.0F * layout.ui + layout.panel_height(10U);
        assert(menu_bottom - layout.row(10U) >= 25.0F * layout.ui);
    }
}

}  // namespace

int main() {
    test_text_scale_is_not_a_pixel_size_or_resolution_multiplier();
    test_rows_are_separate_and_scale_with_output();
    test_panels_contain_idle_sequence_paused_and_menu_rows();
    std::cout << "HUD layout tests passed\n";
    return 0;
}
