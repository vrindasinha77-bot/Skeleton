//! Escaping and truncation for values placed in log records.

/// Longest client-supplied value kept in a log record, in characters.
pub const MAX_CLIENT_VALUE_CHARS: usize = 256;
/// Appended when a client value is truncated.
pub const TRUNCATION_MARKER: &str = "...";

/// Escapes every character that could split or forge a log line: control
/// characters (C0, DEL, C1) and the Unicode line/paragraph separators.
pub fn escape_control(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for c in input.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() || c == '\u{2028}' || c == '\u{2029}' => {
                out.push_str(&format!("\\u{{{:02x}}}", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}

/// Prepares a client-supplied value (path, header) for a log record:
/// escaped, then cut to 256 characters with a `...` marker.
pub fn client_value(input: &str) -> String {
    let escaped = escape_control(input);
    if escaped.chars().count() <= MAX_CLIENT_VALUE_CHARS {
        return escaped;
    }
    let mut out: String = escaped.chars().take(MAX_CLIENT_VALUE_CHARS).collect();
    out.push_str(TRUNCATION_MARKER);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn is_unsafe(c: char) -> bool {
        c.is_control() || c == '\u{2028}' || c == '\u{2029}'
    }

    #[test]
    fn escapes_line_breaks_and_tabs() {
        assert_eq!(escape_control("a\nb\rc\td"), "a\\nb\\rc\\td");
    }

    #[test]
    fn escapes_other_control_chars_as_hex() {
        assert_eq!(escape_control("x\u{7f}y\u{1b}"), "x\\u{7f}y\\u{1b}");
        assert_eq!(escape_control("\u{2028}"), "\\u{2028}");
    }

    #[test]
    fn leaves_plain_text_alone() {
        assert_eq!(client_value(""), "");
        assert_eq!(client_value("/ghost/read/42"), "/ghost/read/42");
    }

    #[test]
    fn truncates_only_past_256_chars() {
        let exact = "a".repeat(256);
        assert_eq!(client_value(&exact), exact);
        let long = "b".repeat(257);
        let out = client_value(&long);
        assert_eq!(out, format!("{}...", "b".repeat(256)));
    }

    // Feature: black-box-recorder, Property 1: Sanitized client values contain no control characters and are bounded
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]
        #[test]
        fn prop_client_value_is_safe_and_bounded(chars in proptest::collection::vec(any::<char>(), 0..400)) {
            let input: String = chars.into_iter().collect();
            let out = client_value(&input);
            prop_assert!(!out.chars().any(is_unsafe));
            prop_assert!(out.chars().count() <= MAX_CLIENT_VALUE_CHARS + TRUNCATION_MARKER.len());
            if !input.chars().any(is_unsafe) && input.chars().count() <= MAX_CLIENT_VALUE_CHARS {
                prop_assert_eq!(out, input);
            }
        }
    }
}