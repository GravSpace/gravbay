//! Scrollable release notes section with lightweight Markdown parsing.

use gpui_kit::assets::IconName;
use gpui_kit::{
    div, px, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled,
};

use crate::components::UiCallback;
use crate::icons::icon;
use crate::theme::Palette;

const MAX_NOTES_CHARS: usize = 2_000;

/// Parsed release-note line used for clean typographic rendering without extra crates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NoteLine {
    Heading(String),
    Bullet(String),
    Paragraph(String),
}

/// Render the structured, scrollable release notes section with a GitHub link.
pub(crate) fn render_release_notes(
    p: Palette,
    notes: &str,
    on_open_release_page: UiCallback,
) -> impl IntoElement {
    let (lines, truncated) = parse_release_lines(notes, MAX_NOTES_CHARS);
    let header = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .text_size(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text_primary)
                .child("Release notes"),
        )
        .child(
            div()
                .id("upd-notes-github")
                .px(px(8.0))
                .py(px(3.0))
                .flex()
                .items_center()
                .gap(px(4.0))
                .rounded(px(999.0))
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.primary)
                .hover(move |s| s.bg(p.bg_hover))
                .cursor_pointer()
                .on_click(move |_, w, cx| on_open_release_page(w, cx))
                .child("View on GitHub")
                .child(icon(IconName::ExternalLink, 11.5, p.primary)),
        );

    let mut content = div().flex().flex_col().gap(px(5.0));
    if lines.is_empty() {
        content = content.child(
            div()
                .text_size(px(12.0))
                .text_color(p.text_muted)
                .child("A newer release is available on GitHub Releases."),
        );
    } else {
        for line in lines {
            content = content.child(render_note_line(p, line));
        }
    }
    if truncated {
        content = content.child(
            div()
                .pt(px(4.0))
                .text_size(px(11.0))
                .text_color(p.text_muted)
                .child("Showing preview — open GitHub for full release notes."),
        );
    }

    div().flex().flex_col().gap(px(8.0)).child(header).child(
        div()
            .id("upd-notes")
            .max_h(px(180.0))
            .p(px(12.0))
            .overflow_y_scroll()
            .rounded(px(14.0))
            .bg(p.bg_input)
            .border_1()
            .border_color(p.border_subtle)
            .child(content),
    )
}

fn render_note_line(p: Palette, line: NoteLine) -> impl IntoElement {
    match line {
        NoteLine::Heading(text) => div()
            .pt(px(2.0))
            .text_size(px(12.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(p.text_primary)
            .child(text)
            .into_any_element(),
        NoteLine::Bullet(text) => div()
            .flex()
            .items_start()
            .gap(px(8.0))
            .text_size(px(12.0))
            .text_color(p.text_secondary)
            .child(
                div()
                    .mt(px(6.0))
                    .w(px(4.0))
                    .h(px(4.0))
                    .flex_shrink_0()
                    .rounded(px(999.0))
                    .bg(p.text_muted),
            )
            .child(div().flex_1().min_w(px(0.0)).child(text))
            .into_any_element(),
        NoteLine::Paragraph(text) => div()
            .text_size(px(12.0))
            .text_color(p.text_secondary)
            .child(text)
            .into_any_element(),
    }
}

/// Parse lightweight GitHub Markdown release notes into headings, bullets, and paragraphs.
pub(crate) fn parse_release_lines(raw: &str, max_chars: usize) -> (Vec<NoteLine>, bool) {
    let mut out = Vec::new();
    let mut used = 0usize;
    let mut truncated = false;
    for raw_line in raw.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let line = if let Some(rest) = trimmed
            .strip_prefix("### ")
            .or_else(|| trimmed.strip_prefix("## "))
            .or_else(|| trimmed.strip_prefix("# "))
        {
            NoteLine::Heading(clean_inline_md(rest))
        } else if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("+ "))
        {
            NoteLine::Bullet(clean_inline_md(rest))
        } else {
            NoteLine::Paragraph(clean_inline_md(trimmed))
        };
        let len = match &line {
            NoteLine::Heading(s) | NoteLine::Bullet(s) | NoteLine::Paragraph(s) => {
                s.chars().count()
            }
        };
        if used + len > max_chars && !out.is_empty() {
            truncated = true;
            break;
        }
        used += len;
        out.push(line);
    }
    (out, truncated)
}

fn clean_inline_md(input: &str) -> String {
    input.replace("**", "").replace('`', "").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_markdown_headings_bullets_and_truncates() {
        let md =
            "## What's changed\n\n- Faster `SFTP` listing\n* **Fix** timeout\nLong trailing line";
        let (lines, truncated) = parse_release_lines(md, 42);
        assert!(truncated);
        assert_eq!(
            lines,
            vec![
                NoteLine::Heading("What's changed".to_string()),
                NoteLine::Bullet("Faster SFTP listing".to_string()),
            ]
        );
    }
}
