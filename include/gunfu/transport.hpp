#pragma once

#include <cstddef>
#include <cstdint>
#include <string>
#include <string_view>

namespace gunfu {

// VISE's vise:emit_event topic accepts an outer JSON envelope. Its payload
// string is then passed to Core::emit_event as payload_json, so a Luau string
// payload must be JSON-encoded twice: once for the inner event and once for
// the outer PengVIn topic envelope.
inline std::string json_quote(std::string_view text) {
    static constexpr char hex[] = "0123456789abcdef";
    std::string out;
    out.reserve(text.size() + 2);
    out.push_back('"');
    for (const unsigned char ch : text) {
        switch (ch) {
        case '"': out += "\\\""; break;
        case '\\': out += "\\\\"; break;
        case '\b': out += "\\b"; break;
        case '\f': out += "\\f"; break;
        case '\n': out += "\\n"; break;
        case '\r': out += "\\r"; break;
        case '\t': out += "\\t"; break;
        default:
            if (ch < 0x20u) {
                out += "\\u00";
                out.push_back(hex[(ch >> 4u) & 0x0fu]);
                out.push_back(hex[ch & 0x0fu]);
            } else {
                out.push_back(static_cast<char>(ch));
            }
        }
    }
    out.push_back('"');
    return out;
}

inline std::string make_vise_event_envelope(std::string_view name,
                                             std::string_view payload) {
    const std::string inner_payload_json = json_quote(payload);
    std::string out = "{\"name\":";
    out += json_quote(name);
    out += ",\"payload\":";
    out += json_quote(inner_payload_json);
    out.push_back('}');
    return out;
}

}  // namespace gunfu
