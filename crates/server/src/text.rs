//! The text rules of docs/PROTOCOL.md that the protocol handlers share.

/// PROTOCOL `clean(s, max)`: removes the control characters U+0000–U+0008,
/// U+000B–U+001F and U+007F, trims whitespace and keeps at most `max`
/// characters (Unicode scalar values, not bytes).
pub(crate) fn clean(s: &str, max: usize) -> String {
    let kept: String = s
        .chars()
        .filter(|c| !matches!(c, '\u{0}'..='\u{8}' | '\u{B}'..='\u{1F}' | '\u{7F}'))
        .collect();
    kept.trim().chars().take(max).collect()
}

/// PROTOCOL `nameKey(s)`: Unicode lowercase, then `ı` becomes `i` and the
/// combining dot above (U+0307) is removed, so `I`, `ı`, `i` and `İ` match.
/// Two names are the same name when their keys are equal.
pub(crate) fn name_key(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| *c != '\u{307}')
        .map(|c| if c == 'ı' { 'i' } else { c })
        .collect()
}

/// A color as the protocol takes it: `#rrggbb`, hex digits in either case.
pub(crate) fn is_color(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s.bytes().skip(1).all(|byte| byte.is_ascii_hexdigit())
}

/// A reaction emoji: 1–16 characters, no whitespace or control characters,
/// no ASCII letters or digits, and at least one code point at U+2100 or
/// above, or © or ®.
#[cfg_attr(not(test), expect(dead_code, reason = "the protocol handlers use it"))]
pub(crate) fn is_reaction_emoji(s: &str) -> bool {
    let length = s.chars().count();
    (1..=16).contains(&length)
        && !s
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c.is_ascii_alphanumeric())
        && s.chars()
            .any(|c| u32::from(c) >= 0x2100 || c == '©' || c == '®')
}

/// Whether `s` has the shape of an upload url,
/// `^/uploads/[a-f0-9]{32}(\.[a-z0-9]{1,8})?$`. It does not look for the file.
#[cfg_attr(not(test), expect(dead_code, reason = "the protocol handlers use it"))]
pub(crate) fn is_upload_url(s: &str) -> bool {
    let Some(name) = s.strip_prefix("/uploads/") else {
        return false;
    };
    let (stem, extension) = match name.split_once('.') {
        Some((stem, extension)) => (stem, Some(extension)),
        None => (name, None),
    };
    stem.len() == 32
        && stem
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        && extension.map_or(true, |extension| {
            (1..=8).contains(&extension.len())
                && extension
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        })
}
