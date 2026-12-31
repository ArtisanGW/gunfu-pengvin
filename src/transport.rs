//! JSON string encoding for PengVIn/VISE event transport.

/// Quotes a UTF-8 string using the same escapes as the original byte-oriented
/// C++ implementation.  Valid UTF-8 is preserved byte-for-byte; ASCII control
/// characters use short escapes where available and lowercase `\\u00xx`
/// otherwise.
pub fn json_quote(text: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";

    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if (ch as u32) < 0x20 => {
                let byte = ch as u8;
                out.push_str("\\u00");
                out.push(HEX[((byte >> 4) & 0x0f) as usize] as char);
                out.push(HEX[(byte & 0x0f) as usize] as char);
            }
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

/// Builds the outer `vise:emit_event` envelope.  Its payload string is passed
/// to `Core::emit_event` as `payload_json`, so a Luau string payload must be
/// JSON-encoded twice: once for the inner event and once for this envelope.
pub fn make_vise_event_envelope(name: &str, payload: &str) -> String {
    let inner_payload_json = json_quote(payload);
    let mut out = String::from("{\"name\":");
    out.push_str(&json_quote(name));
    out.push_str(",\"payload\":");
    out.push_str(&json_quote(&inner_payload_json));
    out.push('}');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_basic_packets_and_escapes() {
        assert_eq!(json_quote("G1abc"), "\"G1abc\"");
        assert_eq!(json_quote("a\"b\\c\n"), "\"a\\\"b\\\\c\\n\"");
        assert_eq!(json_quote("\u{1}"), "\"\\u0001\"");
        assert_eq!(json_quote(""), "\"\"");
        assert_eq!(json_quote("a/b"), "\"a/b\"");
    }

    #[test]
    fn every_ascii_control_has_the_exact_cpp_escape() {
        for byte in 0_u8..=0x1f {
            let input = (byte as char).to_string();
            let expected = match byte {
                0x08 => "\"\\b\"".to_owned(),
                0x09 => "\"\\t\"".to_owned(),
                0x0a => "\"\\n\"".to_owned(),
                0x0c => "\"\\f\"".to_owned(),
                0x0d => "\"\\r\"".to_owned(),
                _ => format!("\"\\u00{byte:02x}\""),
            };
            assert_eq!(json_quote(&input), expected, "control byte {byte:#04x}");
        }
    }

    #[test]
    fn valid_utf8_and_non_control_unicode_are_preserved() {
        let text = "Aé水😀\u{7f}\u{2028}";
        assert_eq!(json_quote(text), format!("\"{text}\""));
        assert_eq!(json_quote("\\\""), "\"\\\\\\\"\"");
    }

    #[test]
    fn envelope_contains_double_encoded_payload() {
        let envelope = make_vise_event_envelope("gunfu.pose.player", "G1abc");
        assert_eq!(
            envelope,
            "{\"name\":\"gunfu.pose.player\",\"payload\":\"\\\"G1abc\\\"\"}"
        );

        let inner = "\"G1abc\"";
        assert_eq!(json_quote(inner), "\"\\\"G1abc\\\"\"");
        assert_eq!(
            make_vise_event_envelope("", ""),
            "{\"name\":\"\",\"payload\":\"\\\"\\\"\"}"
        );
    }

    #[test]
    fn envelope_quotes_the_name_and_payload_without_adding_spaces() {
        assert_eq!(
            make_vise_event_envelope("a\"b", "c\\d"),
            "{\"name\":\"a\\\"b\",\"payload\":\"\\\"c\\\\\\\\d\\\"\"}"
        );
        assert_eq!(
            make_vise_event_envelope("gunfu.pose.target", &"a".repeat(3682)).len(),
            3727
        );
        assert!(make_vise_event_envelope("gunfu.pose.target", &"a".repeat(3682)).len() < 4096);
    }
}
