#pragma once

#include <cstdint>

namespace gunfu {

/// PengVIn ABI 1.2 draw2d text scale is a font multiplier, not a pixel size.
/// Its font atlas already scales with the output height; do not multiply this by ui again.
inline constexpr float kHudTextScale = 1.25F;

struct HudLayout {
    float ui;
    float x;
    float y;
    float line;
    float text_scale;

    constexpr float row(uint32_t index) const noexcept {
        return y + line * static_cast<float>(index);
    }

    /// Contains rows 0..last_row, with top padding and room for glyph height/bottom padding.
    constexpr float panel_height(uint32_t last_row) const noexcept {
        return (static_cast<float>(last_row) + 1.0F) * line + 15.0F * ui;
    }
};

constexpr HudLayout make_hud_layout(uint32_t height) noexcept {
    const float scaled = static_cast<float>(height) / 1080.0F;
    const float ui = scaled < 0.75F ? 0.75F : scaled;
    return HudLayout{ui, 24.0F * ui, 24.0F * ui, 25.0F * ui, kHudTextScale};
}

}  // namespace gunfu
