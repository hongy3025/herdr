use std::borrow::Cow;

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

pub(crate) fn display_width(text: &str) -> usize {
    UnicodeWidthStr::width(text)
}

pub(crate) fn clipped_context(text: &str, cells: usize) -> Cow<'_, str> {
    if display_width(text) <= cells {
        return Cow::Borrowed(text);
    }
    let Some(mut remaining) = cells.checked_sub(1) else {
        return Cow::Borrowed("");
    };
    let mut start = text.len();
    for (index, grapheme) in text.grapheme_indices(true).rev() {
        let width = display_width(grapheme);
        if width > remaining {
            break;
        }
        remaining -= width;
        start = index;
    }
    if start == text.len() {
        Cow::Borrowed("…")
    } else {
        Cow::Owned(format!("…{}", &text[start..]))
    }
}

pub(crate) fn truncate_end(text: &str, max_width: usize) -> String {
    if display_width(text) <= max_width {
        return text.to_string();
    }
    if max_width == 0 {
        return String::new();
    }
    if max_width == 1 {
        return "…".to_string();
    }

    let prefix = take_prefix_width(text, max_width.saturating_sub(1));
    format!("{prefix}…")
}

fn take_prefix_width(text: &str, max_width: usize) -> String {
    let mut output = String::new();
    let mut width = 0usize;
    for ch in text.chars() {
        let ch_width = UnicodeWidthChar::width(ch).unwrap_or(0);
        if width + ch_width > max_width {
            break;
        }
        output.push(ch);
        width += ch_width;
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipped_context_keeps_suffix_graphemes_whole() {
        assert_eq!(clipped_context("工作树/api-e\u{301}界", 5), "…-e\u{301}界");
        assert_eq!(clipped_context("fix/👩‍💻", 3), "…👩‍💻");
        assert_eq!(clipped_context("fix/界", 2), "…");
        assert_eq!(clipped_context("fix/界", 0), "");
    }

    #[test]
    fn truncate_end_uses_display_width() {
        let text = truncate_end("提交 herdr 的反馈", 16);

        assert_eq!(text, "提交 herdr 的反…");
        assert!(display_width(&text) <= 16);
    }
}
