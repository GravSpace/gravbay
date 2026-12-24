//! Get Info / Properties modal displaying metadata, SHA-256 checksum, and S3 presigned URLs.

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::{
    div, px, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled,
};
use gravbay_core::entry::format_bytes;
use gravbay_core::EntryKind;

use crate::components::modal_ui::{dialog_btn, modal_shell, ModalHeader};
use crate::components::{ArgCallback, UiCallback};
use crate::icons::icon;
use crate::state::modal::{InfoDraft, PRESIGN_TTL_PRESETS};
use crate::theme::Palette;

/// Callbacks emitted by the Get Info dialog.
pub struct InfoModalCallbacks {
    pub on_copy_path: UiCallback,
    pub on_compute_sha256: UiCallback,
    pub on_copy_sha256: UiCallback,
    pub on_select_presign_ttl: ArgCallback<u64>,
    pub on_generate_presign: UiCallback,
    pub on_copy_presign: UiCallback,
    pub on_chmod: Option<UiCallback>,
    pub on_close: UiCallback,
}

/// Render metadata details, on-demand SHA-256 checksum, and S3 presigned URL generator.
pub fn render_info_modal(
    p: Palette,
    draft: &InfoDraft,
    supports_presign: bool,
    reduce_motion: bool,
    cb: InfoModalCallbacks,
) -> impl IntoElement {
    let entry = &draft.entry;
    let kind_label = entry_kind_label(entry.kind, &entry.name);
    let size_label = match (entry.kind, entry.size) {
        (EntryKind::Directory, None) => "—".to_string(),
        (_, Some(bytes)) => format!("{} ({bytes} bytes)", format_bytes(bytes)),
        (_, None) => "Unknown".to_string(),
    };
    let modified_label = entry
        .modified
        .map(|dt| dt.format("%d %b %Y, %H:%M:%S UTC").to_string())
        .unwrap_or_else(|| "—".to_string());
    let perm_label = entry
        .permissions
        .map(|pm| {
            format!(
                "{}  ({})",
                pm.format_symbolic(entry.kind),
                pm.format_octal()
            )
        })
        .unwrap_or_else(|| "Not exposed".to_string());

    let mut rows = div()
        .p(px(12.0))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .rounded(px(10.0))
        .bg(p.bg_input)
        .border_1()
        .border_color(p.border_subtle)
        .child(meta_row(p, "Type", kind_label))
        .child(meta_row(p, "Size", size_label))
        .child(meta_row(p, "Modified", modified_label))
        .child(meta_row(p, "Permissions", perm_label));

    if let Some(owner) = &entry.owner {
        rows = rows.child(meta_row(p, "Owner", owner.clone()));
    }

    let mut body = div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(copy_box(
            p,
            "info-copy-path",
            "Remote path",
            entry.path.to_string(),
            cb.on_copy_path,
        ))
        .child(rows);

    if !entry.is_dir() {
        body = body.child(render_sha256_section(
            p,
            draft,
            cb.on_compute_sha256,
            cb.on_copy_sha256,
        ));
        if supports_presign {
            body = body.child(render_presign_section(
                p,
                draft,
                cb.on_select_presign_ttl,
                cb.on_generate_presign,
                cb.on_copy_presign,
            ));
        }
    }

    let mut footer = div().flex().items_center().justify_between();
    if let Some(on_chmod) = cb.on_chmod {
        footer = footer.child(dialog_btn(
            p,
            "info-chmod",
            "Edit permissions…",
            false,
            false,
            on_chmod,
        ));
    } else {
        footer = footer.child(div());
    }
    footer = footer.child(dialog_btn(
        p,
        "info-close",
        "Done",
        true,
        false,
        cb.on_close,
    ));

    modal_shell(
        p,
        ModalHeader {
            title: "File info",
            subtitle: Some(SharedString::from(entry.name.clone())),
            glyph: Some(IconName::Info),
            icon_color: Some(p.text_primary),
            width: 460.0,
            reduce_motion,
            anim_id: "info",
        },
        None,
        body,
        footer,
    )
}

fn entry_kind_label(kind: EntryKind, name: &str) -> String {
    match kind {
        EntryKind::Directory => "Folder".to_string(),
        EntryKind::Symlink => "Symbolic link".to_string(),
        EntryKind::File => name
            .rsplit_once('.')
            .filter(|(_, ext)| !ext.is_empty() && ext.len() <= 10)
            .map(|(_, ext)| format!("{} file", ext.to_uppercase()))
            .unwrap_or_else(|| "File".to_string()),
    }
}

fn render_sha256_section(
    p: Palette,
    draft: &InfoDraft,
    on_compute: UiCallback,
    on_copy: UiCallback,
) -> impl IntoElement {
    let mut card = section_card(p, "SHA-256 checksum");
    if let Some(hex) = &draft.sha256 {
        card = card.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(11.0))
                        .text_color(p.text_primary)
                        .truncate()
                        .child(hex.clone()),
                )
                .child(mini_copy_btn(p, "info-copy-sha256", on_copy)),
        );
    } else {
        let row = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(div().text_size(px(11.5)).text_color(p.text_muted).child(
                if draft.computing_sha256 {
                    "Streaming file…"
                } else {
                    "Computed on demand without buffering to RAM"
                },
            ))
            .child(action_pill(
                p,
                "info-compute-sha",
                if draft.computing_sha256 {
                    "Hashing…"
                } else {
                    "Compute"
                },
                draft.computing_sha256,
                on_compute,
            ));
        card = card.child(row);
    }
    if let Some(err) = &draft.sha256_error {
        card = card.child(
            div()
                .text_size(px(11.0))
                .text_color(p.status_error)
                .child(err.clone()),
        );
    }
    card
}

fn render_presign_section(
    p: Palette,
    draft: &InfoDraft,
    on_ttl: ArgCallback<u64>,
    on_generate: UiCallback,
    on_copy: UiCallback,
) -> impl IntoElement {
    let on_ttl = std::rc::Rc::new(on_ttl);
    let mut ttl_row = div().flex().items_center().gap(px(4.0));
    for &(secs, label) in PRESIGN_TTL_PRESETS {
        let active = draft.presign_ttl_secs == secs;
        let on_ttl_cb = on_ttl.clone();
        ttl_row = ttl_row.child(
            div()
                .id(SharedString::from(format!("presign-ttl-{secs}")))
                .px(px(8.0))
                .py(px(3.0))
                .rounded(px(999.0))
                .bg(if active {
                    p.bg_selected
                } else {
                    p.bg_pill_idle
                })
                .border_1()
                .border_color(if active { p.accent } else { p.border_subtle })
                .text_size(px(11.0))
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if active {
                    p.text_primary
                } else {
                    p.text_secondary
                })
                .cursor_pointer()
                .on_click(move |_, w, cx| (on_ttl_cb)(secs, w, cx))
                .child(label),
        );
    }

    let mut card = section_card(p, "Presigned GET URL").child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(ttl_row)
            .child(action_pill(
                p,
                "info-presign-btn",
                if draft.presigning {
                    "Signing…"
                } else {
                    "Copy URL"
                },
                draft.presigning,
                on_generate,
            )),
    );
    if let Some(url) = &draft.presigned_url {
        card = card.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(11.0))
                        .text_color(p.text_secondary)
                        .truncate()
                        .child(url.clone()),
                )
                .child(mini_copy_btn(p, "info-copy-presign", on_copy)),
        );
    }
    if let Some(err) = &draft.presign_error {
        card = card.child(
            div()
                .text_size(px(11.0))
                .text_color(p.status_error)
                .child(err.clone()),
        );
    }
    card
}

fn section_card(p: Palette, title: &'static str) -> gpui_kit::Div {
    div()
        .p(px(10.0))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .rounded(px(10.0))
        .bg(p.bg_input)
        .border_1()
        .border_color(p.border_subtle)
        .child(
            div()
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.text_muted)
                .child(title),
        )
}

fn copy_box(
    p: Palette,
    id: &'static str,
    label: &'static str,
    value: String,
    on_copy: UiCallback,
) -> impl IntoElement {
    div()
        .p(px(10.0))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .rounded(px(10.0))
        .bg(p.bg_input)
        .border_1()
        .border_color(p.border_subtle)
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.text_muted)
                        .child(label),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(p.text_primary)
                        .truncate()
                        .child(value),
                ),
        )
        .child(mini_copy_btn(p, id, on_copy))
}

fn mini_copy_btn(p: Palette, id: &'static str, on_copy: UiCallback) -> impl IntoElement {
    div()
        .id(id)
        .w(px(28.0))
        .h(px(28.0))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(7.0))
        .bg(p.bg_pill_idle)
        .border_1()
        .border_color(p.border_subtle)
        .hover(move |s| s.bg(p.bg_hover))
        .cursor_pointer()
        .on_click(move |_, w, cx| (on_copy)(w, cx))
        .child(icon(IconName::Copy, 13.0, p.text_secondary))
}

fn action_pill(
    p: Palette,
    id: &'static str,
    label: &'static str,
    busy: bool,
    on_click: UiCallback,
) -> impl IntoElement {
    let mut el = div()
        .id(id)
        .px(px(10.0))
        .h(px(26.0))
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(5.0))
        .rounded(px(999.0))
        .bg(p.bg_pill_idle)
        .border_1()
        .border_color(p.border_subtle)
        .text_size(px(11.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(if busy { p.text_muted } else { p.text_primary });
    if busy {
        el = el.child(Spinner::new());
    } else {
        el = el
            .hover(move |s| s.bg(p.bg_hover))
            .cursor_pointer()
            .on_click(move |_, w, cx| (on_click)(w, cx));
    }
    el.child(label)
}

fn meta_row(p: Palette, label: &'static str, value: String) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            div()
                .text_size(px(12.0))
                .text_color(p.text_muted)
                .child(label),
        )
        .child(
            div()
                .text_size(px(12.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.text_primary)
                .truncate()
                .child(value),
        )
}
