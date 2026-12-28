//! Material You Folder Sync dry-run diff modal (`F9` / `N7`).

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::{
    div, px, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled,
};
use gravbay_core::entry::format_bytes;

use crate::app_folder_sync::{FolderSyncDraft, SyncOp};
use crate::components::modal_ui::{checkbox_card, dialog_btn, modal_shell, ModalHeader};
use crate::components::{ArgCallback, UiCallback};
use crate::theme::Palette;

/// Callbacks emitted by the Folder Sync modal.
pub struct FolderSyncCallbacks {
    pub on_toggle_ignore: UiCallback,
    pub on_toggle_mirror: UiCallback,
    pub on_toggle_recursive: UiCallback,
    pub on_toggle_item: ArgCallback<usize>,
    pub on_sync: UiCallback,
    pub on_cancel: UiCallback,
}

/// Render the dry-run folder synchronization summary modal.
pub fn render_folder_sync_modal(
    p: Palette,
    draft: &FolderSyncDraft,
    reduce_motion: bool,
    cb: FolderSyncCallbacks,
) -> impl IntoElement {
    let new_count = draft
        .items
        .iter()
        .filter(|i| i.selected && i.op == SyncOp::Copy)
        .count();
    let upd_count = draft
        .items
        .iter()
        .filter(|i| i.selected && i.op == SyncOp::Update)
        .count();
    let del_count = draft
        .items
        .iter()
        .filter(|i| i.selected && i.op == SyncOp::Delete)
        .count();
    let skip_count = draft.items.iter().filter(|i| i.op == SyncOp::Skip).count();
    let pending = new_count + upd_count + del_count;
    let on_item = Rc::new(cb.on_toggle_item);

    let mut list = div()
        .id("sync-list-scroll")
        .max_h(px(220.0))
        .overflow_y_scroll()
        .p(px(10.0))
        .rounded(px(12.0))
        .bg(p.bg_input)
        .border_1()
        .border_color(p.border_subtle)
        .flex()
        .flex_col()
        .gap(px(4.0));
    if draft.items.is_empty() {
        list = list.child(
            div()
                .text_size(px(12.0))
                .text_color(p.text_muted)
                .child("No files found in the source folder."),
        );
    } else {
        for (idx, item) in draft.items.iter().take(200).enumerate() {
            let color = match item.op {
                SyncOp::Copy => p.status_success,
                SyncOp::Update => p.accent,
                SyncOp::Delete => p.status_error,
                SyncOp::Skip => p.text_muted,
            };
            let clickable = item.op != SyncOp::Skip && !draft.running;
            let on_i = on_item.clone();
            let mut row = div()
                .id(SharedString::from(format!("sync-row-{idx}")))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .py(px(2.0))
                .px(px(4.0))
                .rounded(px(6.0))
                .text_size(px(11.5));
            if clickable {
                row = row
                    .cursor_pointer()
                    .hover(move |s| s.bg(p.bg_hover))
                    .on_click(move |_, w, cx| on_i(idx, w, cx));
            }
            let mark = if item.op == SyncOp::Skip {
                "·"
            } else if item.selected {
                "✓"
            } else {
                "○"
            };
            list = list.child(
                row.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .min_w(px(0.0))
                        .child(
                            div()
                                .w(px(14.0))
                                .text_size(px(11.0))
                                .text_color(if item.selected { color } else { p.text_muted })
                                .child(mark),
                        )
                        .child(
                            div()
                                .w(px(50.0))
                                .text_size(px(10.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color)
                                .child(item.op.label()),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_color(if item.op == SyncOp::Skip || !item.selected {
                                    p.text_muted
                                } else {
                                    p.text_primary
                                })
                                .child(item.name.clone()),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(11.0))
                        .text_color(p.text_muted)
                        .child(item.size.map(format_bytes).unwrap_or_default()),
                ),
            );
        }
    }

    let options = div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(checkbox_card(
            p,
            "sync-ignore",
            "Ignore .git, node_modules, target, .DS_Store",
            draft.ignore_defaults,
            cb.on_toggle_ignore,
        ))
        .child(checkbox_card(
            p,
            "sync-mirror",
            if draft.truncated {
                "Mirror mode disabled (scan limit reached)"
            } else {
                "Mirror mode: delete destination-only files"
            },
            draft.mirror_delete && !draft.truncated,
            cb.on_toggle_mirror,
        ))
        .child(checkbox_card(
            p,
            "sync-recursive",
            if draft.scanning {
                "Scanning subfolders…"
            } else if draft.truncated {
                "Include subfolders (cap reached: 8 levels / 2,000 files)"
            } else {
                "Include subfolders (up to 8 levels / 2,000 files)"
            },
            draft.recursive,
            cb.on_toggle_recursive,
        ));

    let route = div()
        .p(px(10.0))
        .rounded(px(12.0))
        .bg(p.bg_pill_idle)
        .border_1()
        .border_color(p.border_subtle)
        .flex()
        .flex_col()
        .gap(px(3.0))
        .text_size(px(11.5))
        .child(
            div()
                .text_color(p.text_primary)
                .truncate()
                .child(format!("From: {}", draft.source_label)),
        )
        .child(
            div()
                .text_color(p.text_secondary)
                .truncate()
                .child(format!("To:   {}", draft.target_label)),
        );

    let body = div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(route)
        .child(options)
        .child(list);

    let subtitle = if del_count > 0 {
        format!("{new_count} new · {upd_count} update · {del_count} delete · {skip_count} same")
    } else {
        format!("{new_count} new · {upd_count} update · {skip_count} same")
    };
    let header = ModalHeader {
        title: "Folder sync (dry-run)",
        subtitle: Some(SharedString::from(subtitle)),
        glyph: Some(IconName::ArrowUpDown),
        icon_color: Some(p.accent),
        width: 560.0,
        reduce_motion,
        anim_id: "folder-sync",
    };

    let footer = div()
        .flex()
        .items_center()
        .justify_end()
        .gap(px(8.0))
        .child(dialog_btn(
            p,
            "sync-cancel",
            if draft.running { "Stop" } else { "Cancel" },
            false,
            false,
            cb.on_cancel,
        ))
        .child(dialog_btn(
            p,
            "sync-run",
            if draft.running {
                "Syncing…"
            } else {
                "Sync selected"
            },
            true,
            draft.running || draft.scanning || pending == 0,
            cb.on_sync,
        ));

    modal_shell(p, header, None, body, footer)
}
