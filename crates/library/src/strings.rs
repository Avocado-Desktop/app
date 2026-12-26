//! Text the way JavaScript treats it, which is what clients of the original format expect.

use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

/// The text with accents and other marks taken off its letters.
pub fn without_marks(text: &str) -> impl Iterator<Item = char> {
    text.nfd().filter(|&c| !is_combining_mark(c))
}

/// What `\s` and `trim` count as space. Rust's own idea of it differs in two characters.
pub fn is_space(c: char) -> bool {
    c == '\u{feff}' || (c.is_whitespace() && c != '\u{85}')
}

pub fn trim(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// Text as it is compared in search.
pub fn fold(text: &str) -> String {
    trim(&without_marks(text).collect::<String>().to_lowercase()).to_owned()
}

/// Stable 32-bit hash (FNV-1a), for whatever has to look random but stay the same.
pub fn hash(text: &str) -> u32 {
    text.chars().fold(0x811c_9dc5, |h, c| (h ^ u32::from(c)).wrapping_mul(0x0100_0193))
}

/// `Number.toString(36)`.
pub fn base36(mut number: u64) -> String {
    let mut digits = Vec::new();
    loop {
        digits.extend(char::from_digit((number % 36) as u32, 36));
        number /= 36;
        if number == 0 {
            return digits.iter().rev().collect();
        }
    }
}

/// `encodeURIComponent`.
pub fn encode_uri_component(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            out.push(byte.into());
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_marks_case_and_space() {
        assert_eq!(fold("\u{feff} LUCÍA Ferra\u{301}n\n"), "lucia ferran");
        assert_eq!(fold("Καλημέρα"), "καλημερα");
    }

    #[test]
    fn writes_numbers_and_addresses_like_javascript() {
        assert_eq!([base36(0), base36(35), base36(36), base36(4_294_967_295)], ["0", "z", "10", "1z141z3"]);
        assert_eq!(encode_uri_component("a b/ü_-"), "a%20b%2F%C3%BC_-");
    }
}
