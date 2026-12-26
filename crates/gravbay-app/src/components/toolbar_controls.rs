//! Segmented view mode control extracted from `toolbar.rs`.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::{
    div, px, rgba, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled,
};

use crate::components::chrome_ui::m3_tooltip;
use crate::components::UiCallback;
use crate::icons::icon;
use crate::theme::Palette;

pub(super) fn view_mode_segmented(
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
