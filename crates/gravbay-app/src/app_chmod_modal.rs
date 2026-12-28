//! Edit Permissions (POSIX chmod) & S3/MinIO Object ACL modal controller.

use gpui_kit::component::input::InputEvent;
use gpui_kit::{AnyElement, Context, IntoElement, Window};
use gravbay_core::RemoteEntry;

use crate::app::{on_view, on_view_arg, GravbayApp};
use crate::app_ops::{create_focused_input, spawn_fs_mutation};
use crate::components::chmod_modal::{render_chmod_modal, ChmodCallbacks};
use crate::ops;
use crate::state::chmod::{ChmodDraft, PermissionKind};
use crate::state::{ActiveModal, Toast};
use crate::theme::Palette;

impl GravbayApp {
    /// Open the appropriate permissions modal for `entry` based on backend capabilities.
    pub(crate) fn open_chmod_modal(
        &mut self,
        entry: RemoteEntry,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.guard_tab_writable(self.tabs.active_id(), "editing permissions", cx) {
            return;
        }
        let Some(fs) = self.tabs.active().fs.clone() else {
            return;
        };
        let caps = fs.capabilities();
        let proto = fs.protocol_name();

        if caps.supports_chmod {
            let draft = ChmodDraft::posix(&entry);
            let initial = match &draft.kind {
                PermissionKind::Posix { raw_octal, .. } => raw_octal.clone(),
                PermissionKind::S3Acl { .. } => "0644".to_string(),
            };
            let input = create_focused_input(w, cx, "0644", &initial);
            let sub_change = cx.subscribe(&input, |this, entity, ev: &InputEvent, cx| match ev {
                InputEvent::Change => {
                    let val = entity.read(cx).value().to_string();
                    if let Some(ActiveModal::Chmod(d)) = this.modal.as_mut() {
                        d.set_octal(val);
                        cx.notify();
                    }
                }
                InputEvent::PressEnter { .. } => {
                    this.confirm_chmod(cx);
                }
                _ => {}
            });
            self.prompt_input = Some(input);
            self.chmod_sub = Some(sub_change);
            self.modal = Some(ActiveModal::Chmod(draft));
            cx.notify();
        } else if caps.supports_object_acl {
            let draft = ChmodDraft::s3_acl(&entry);
            let path = entry.path.clone();
            let rt = self.runtime.handle().clone();
            self.prompt_input = None;
            self.chmod_sub = None;
            self.modal = Some(ActiveModal::Chmod(draft));
            cx.notify();

            cx.spawn(async move |this, cx| {
                let res = rt
                    .spawn(async move { fs.get_object_acl(&path).await })
                    .await;
                let fetched = res.ok().and_then(|r| r.ok()).flatten();
                let _ = this.update(cx, |app, cx| {
                    if let Some(ActiveModal::Chmod(d)) = app.modal.as_mut() {
                        if let PermissionKind::S3Acl { acl, loading } = &mut d.kind {
                            *loading = false;
                            if let Some(val) = fetched {
                                *acl = val;
                            }
                            cx.notify();
                        }
                    }
                });
            })
            .detach();
        } else {
            self.show_toast(Toast::info(format!(
                "Permissions are not supported on {proto}"
            )));
            cx.notify();
        }
    }

    pub(crate) fn render_chmod_modal_view(
        &self,
        p: Palette,
        draft: &ChmodDraft,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let reduce = self.bookmarks.config.reduce_motion;
        render_chmod_modal(
            p,
            draft,
            self.prompt_input.as_ref(),
            reduce,
            ChmodCallbacks {
                on_toggle_bit: on_view_arg(cx, |this, mask, w, cx| {
                    let updated = if let Some(ActiveModal::Chmod(d)) = this.modal.as_mut() {
                        d.toggle_bit(mask)
                    } else {
                        None
                    };
                    if let (Some(octal), Some(input)) = (updated, this.prompt_input.clone()) {
                        input.update(cx, |s, cx| s.set_value(octal, w, cx));
                    }
                    cx.notify();
                }),
                on_select_acl: on_view_arg(cx, |this, val: String, _, cx| {
                    if let Some(ActiveModal::Chmod(d)) = this.modal.as_mut() {
                        if let PermissionKind::S3Acl { acl, .. } = &mut d.kind {
                            *acl = val;
                            cx.notify();
                        }
                    }
                }),
                on_cancel: on_view(cx, |this, w, cx| this.close_modal_and_refocus(w, cx)),
                on_confirm: on_view(cx, |this, _, cx| this.confirm_chmod(cx)),
            },
        )
        .into_any_element()
    }

    pub(crate) fn confirm_chmod(&mut self, cx: &mut Context<Self>) {
        if !self.guard_tab_writable(self.tabs.active_id(), "editing permissions", cx) {
            return;
        }
        let Some(ActiveModal::Chmod(draft)) = self.modal.take() else {
            return;
        };
        if !draft.is_valid() {
            self.modal = Some(ActiveModal::Chmod(draft));
            self.show_toast(Toast::error("Enter a valid octal mode (e.g. 644 or 0755)"));
            cx.notify();
            return;
        }
        self.prompt_input = None;
        self.chmod_sub = None;

        let Some(fs) = self.tabs.active().fs.clone() else {
            cx.notify();
            return;
        };
        match draft.kind {
            PermissionKind::Posix { raw_octal, .. } => {
                spawn_fs_mutation(
                    self,
                    "Permissions updated",
                    ops::chmod_and_refresh(fs, draft.parent, draft.path, raw_octal),
                    cx,
                );
            }
            PermissionKind::S3Acl { acl, .. } => {
                spawn_fs_mutation(
                    self,
                    "Object ACL updated",
                    ops::set_acl_and_refresh(fs, draft.parent, draft.path, acl),
                    cx,
                );
            }
        }
    }
}
