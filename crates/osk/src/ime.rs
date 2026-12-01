//! Constants and small rules of the input method (text-input-v3): field type (`content_purpose`), hints (`content_hint`), automatic capitalization.

pub const HINT_AUTO_CAPITALIZATION: u32 = 0x4;
pub const HINT_HIDDEN_TEXT: u32 = 0x40;

/// Whether a capital is needed after `before` (text before the cursor): start of field, or after a sentence end (`. ! ?`) followed by spaces, or after a newline.
pub fn needs_capital(before: &str) -> bool {
    let trimmed = before.trim_end_matches([' ', '\t', '\u{a0}']);
    match trimmed.chars().last() {
        None => true,
        Some('\n') => true,
        Some('.' | '!' | '?' | '…') => trimmed.len() < before.len(),
        Some(_) => false,
    }
}

/// Text before the cursor (`cursor` = byte offset, like text-input).
pub fn before_cursor(text: &str, cursor: u32) -> &str {
    let mut end = (cursor as usize).min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capital_at_start_and_after_sentence_end() {
        assert!(needs_capital(""));
        assert!(needs_capital("   "));
        assert!(needs_capital("Bonjour. "));
        assert!(needs_capital("Quoi ?  "));
        assert!(needs_capital("line\n"));
        assert!(!needs_capital("Bonjour."));
        assert!(!needs_capital("Bonjour"));
        assert!(!needs_capital("Bonjour "));
        assert!(!needs_capital("a, "));
    }

    #[test]
    fn before_cursor_respects_utf8_boundaries() {
        assert_eq!(before_cursor("été", 2), "é");
        assert_eq!(before_cursor("été", 1), "");
        assert_eq!(before_cursor("abc", 99), "abc");
    }
}
