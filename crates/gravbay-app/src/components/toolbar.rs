//! Single-row 44 px content toolbar with monochrome Lucide file actions and view controls.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::{
    div, px, rgba, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled,
};

use crate::components::chrome_ui::m3_tooltip;
use crate::components::UiCallback;
use crate::icons::icon;
use crate::motion::animate_pulse;
use crate::theme::Palette;

/// Props controlling enabled and active states inside the file action toolbar.
pub struct ToolbarProps {
    pub connected: bool,
    pub has_selection: bool,
    pub has_clipboard: bool,
    pub can_edit: bool,
    pub supports_chmod: bool,
    pub perm_tooltip: &'static str,
    pub show_hidden: bool,
    pub compact_rows: bool,
    pub tree_view: bool,
    pub queue_open: bool,
    pub active_transfers: usize,
    pub reduce_motion: bool,
}

/// Callbacks wired from the root view into the content action toolbar.
pub struct ToolbarCallbacks {
    pub on_new_folder: UiCallback,
    pub on_new_bookmark: UiCallback,
    pub on_upload: UiCallback,
    pub on_download: UiCallback,
    pub on_edit: UiCallback,
    pub on_rename: UiCallback,
    pub on_chmod: UiCallback,
    pub on_copy: UiCallback,
    pub on_paste: UiCallback,
    pub on_copy_to_tabs: UiCallback,
    pub on_delete: UiCallback,
    pub on_toggle_hidden: UiCallback,
    pub on_toggle_sort: UiCallback,
    pub on_toggle_density: UiCallback,
    pub on_toggle_view_mode: UiCallback,
    pub on_toggle_queue: UiCallback,
}

/// Render the 44 px single-row action toolbar inside the rounded content pane.
pub fn render_toolbar(p: Palette, props: ToolbarProps, cb: ToolbarCallbacks) -> impl IntoElement {
    let primary_label = if props.connected { "New" } else { "Connect" };
    let primary_action = if props.connected {
        cb.on_new_folder
    } else {
        cb.on_new_bookmark
    };

    let left = div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .child(
            div()
                .id("tb-new")
                .h(px(30.0))
                .px(px(12.0))
                .flex()
                .items_center()
                .gap(px(6.0))
                .rounded(px(999.0))
                .bg(p.primary_container)
                .hover(move |s| s.opacity(0.92))
                .cursor_pointer()
                .on_click(move |_, w, cx| primary_action(w, cx))
                .child(icon(IconName::CirclePlus, 15.0, p.on_primary_container))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.on_primary_container)
                        .child(primary_label),
                ),
        )
        .child(div().w(px(1.0)).h(px(18.0)).mx(px(4.0)).bg(p.border_subtle))
        .child(tool_icon_btn(
            p,
            "op-upload",
            IconName::Upload,
            "Upload files",
            None,
            props.connected,
            false,
            false,
            cb.on_upload,
        ))
        .child(tool_icon_btn(
            p,
            "op-download",
            IconName::Download,
            "Download selected",
            None,
            props.connected && props.has_selection,
            false,
            false,
            cb.on_download,
        ))
        .child(tool_icon_btn(
            p,
            "op-edit",
            IconName::SquarePen,
            "Edit in-app",
            None,
            props.connected && props.can_edit,
            false,
            false,
            cb.on_edit,
        ))
        .child(tool_icon_btn(
            p,
            "op-rename",
            IconName::Pencil,
            "Rename",
            None,
            props.has_selection,
            false,
            false,
            cb.on_rename,
        ))
        .child(tool_icon_btn(
            p,
            "op-chmod",
            IconName::Shield,
            props.perm_tooltip,
            None,
            props.has_selection && props.supports_chmod,
            false,
            false,
            cb.on_chmod,
        ))
        .child(tool_icon_btn(
            p,
            "op-copy",
            IconName::Copy,
            "Copy selected",
            Some(if cfg!(target_os = "macos") {
                "⌘C"
            } else {
                "Ctrl+C"
            }),
            props.connected && props.has_selection,
            false,
            false,
            cb.on_copy,
        ))
        .child(tool_icon_btn(
            p,
            "op-paste",
            IconName::ClipboardPaste,
            "Paste here",
            Some(if cfg!(target_os = "macos") {
                "⌘V"
            } else {
                "Ctrl+V"
            }),
            props.connected && props.has_clipboard,
            false,
            false,
            cb.on_paste,
        ))
        .child(tool_icon_btn(
            p,
            "op-copy-tabs",
            IconName::FolderInput,
            "Copy to destinations…",
            Some(if cfg!(target_os = "macos") {
                "⌘⇧V"
            } else {
                "Ctrl+Shift+V"
            }),
            props.connected && (props.has_selection || props.has_clipboard),
            false,
            false,
            cb.on_copy_to_tabs,
        ))
        .child(tool_icon_btn(
            p,
            "op-delete",
            IconName::Trash,
            "Delete",
            None,
            props.has_selection,
            false,
            true,
            cb.on_delete,
        ));

    let right = div()
        .flex()
        .items_center()
        .gap(px(4.0))
        .child(tool_icon_btn(
            p,
            "op-hidden",
            if props.show_hidden {
                IconName::Eye
            } else {
                IconName::EyeOff
            },
            if props.show_hidden {
                "Hide dotfiles"
            } else {
                "Show hidden files"
            },
            None,
            true,
            props.show_hidden,
            false,
            cb.on_toggle_hidden,
        ))
        .child(tool_icon_btn(
            p,
            "op-sort",
            IconName::ArrowUpDown,
            "Reverse sort order",
            None,
            props.connected,
            false,
            false,
            cb.on_toggle_sort,
        ))
        .child(tool_icon_btn(
            p,
            "op-density",
            if props.compact_rows {
                IconName::Rows3
            } else {
                IconName::Rows2
            },
            if props.compact_rows {
                "Comfortable rows"
            } else {
                "Compact rows"
            },
            None,
            true,
            false,
            false,
            cb.on_toggle_density,
        ))
        .child(view_mode_segmented(
            p,
            props.connected,
            props.tree_view,
            cb.on_toggle_view_mode,
        ))
        .child(
            div()
                .relative()
                .child(tool_icon_btn(
                    p,
                    "op-queue",
                    if props.queue_open {
                        IconName::PanelBottomOpen
                    } else {
                        IconName::PanelBottom
                    },
                    "Transfer queue",
                    Some(if cfg!(target_os = "macos") {
                        "⌘J"
                    } else {
                        "Ctrl+J"
                    }),
                    true,
                    props.queue_open,
                    false,
                    cb.on_toggle_queue,
                ))
                .child(if props.active_transfers > 0 {
                    animate_pulse(
                        div()
                            .absolute()
                            .top(px(4.0))
                            .right(px(4.0))
                            .w(px(6.0))
                            .h(px(6.0))
                            .rounded(px(3.0))
                            .bg(p.signal_amber),
                        "op-queue-pulse",
                        props.reduce_motion,
                    )
                } else {
                    div().into_any_element()
                }),
        );

    div()
        .h(px(44.0))
        .px(px(14.0))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .border_b_1()
        .border_color(p.border_subtle)
        .child(left)
        .child(right)
}

#[allow(clippy::too_many_arguments)]
fn tool_icon_btn(
    p: Palette,
    id: &'static str,
    glyph: IconName,
    tooltip: &'static str,
    shortcut: Option<&'static str>,
    enabled: bool,
    active: bool,
    danger: bool,
    on_click: UiCallback,
) -> impl IntoElement {
    let transparent = rgba(0x00000000);
    let fg = if !enabled {
        p.text_muted
    } else if active {
        p.on_secondary_container
    } else {
        p.text_secondary
    };
    let mut el = div()
        .id(id)
        .w(px(30.0))
        .h(px(30.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(999.0))
        .bg(if active {
            p.secondary_container
        } else {
            transparent
        })
        .tooltip(move |w, cx| m3_tooltip(p, tooltip, shortcut).build(w, cx))
        .child(icon(glyph, 15.0, fg));

    if enabled {
        el = el
            .hover(move |s| {
                if danger {
                    s.bg(p.error_container).text_color(p.on_error_container)
                } else if active {
                    s
                } else {
                    s.bg(p.bg_hover)
                }
            })
            .cursor_pointer()
            .on_click(move |_, w, cx| on_click(w, cx));
    }
    el
}

fn view_mode_segmented(
    p: Palette,
    enabled: bool,
    tree_view: bool,
    on_toggle: UiCallback,
) -> impl IntoElement {
    let on_toggle = Rc::new(on_toggle);
    let on_list = on_toggle.clone();
    let on_tree = on_toggle;

    let seg = |id: &'static str,
               glyph: IconName,
               label: &'static str,
               active: bool,
               tooltip: &'static str,
               on_click: Rc<UiCallback>,
               switch_when: bool| {
        let transparent = rgba(0x00000000);
        let fg = if !enabled {
            p.text_muted
        } else if active {
            p.on_secondary_container
        } else {
            p.text_secondary
        };
        let mut el = div()
            .id(id)
            .h(px(24.0))
            .px(px(8.0))
            .flex()
            .items_center()
            .gap(px(4.0))
            .rounded(px(999.0))
            .bg(if enabled && active {
                p.secondary_container
            } else {
                transparent
            })
            .tooltip(move |w, cx| m3_tooltip(p, tooltip, None).build(w, cx))
            .child(icon(glyph, 13.0, fg))
            .child(
                div()
                    .text_size(px(11.5))
                    .font_weight(if enabled && active {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(fg)
                    .child(label),
            );
        if enabled {
            el = el
                .cursor_pointer()
                .hover(move |s| if active { s } else { s.bg(p.bg_hover) })
                .on_click(move |_, w, cx| {
                    if switch_when {
                        on_click(w, cx);
                    }
                });
        }
        el
    };

    div()
        .id("op-view-mode")
        .h(px(28.0))
        .p(px(2.0))
        .flex()
        .items_center()
        .gap(px(1.0))
        .rounded(px(999.0))
        .bg(p.bg_pill_idle)
        .border_1()
        .border_color(p.border_subtle)
        .child(seg(
            "op-view-list",
            IconName::List,
            "List",
            !tree_view,
            if enabled {
                "List view"
            } else {
                "Connect to a server to switch view"
            },
            on_list,
            tree_view,
        ))
        .child(seg(
            "op-view-tree",
            IconName::FolderTree,
            "Tree",
            tree_view,
            if enabled {
                "Folder tree view"
            } else {
                "Connect to a server to switch view"
            },
            on_tree,
            !tree_view,
        ))
}
