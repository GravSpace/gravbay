//! Modular GPUI UI components wrapped for Gravbay.

use gpui_kit::{App, Window};

/// Zero-argument UI event callback passed from root view to child components.
pub type UiCallback = Box<dyn Fn(&mut Window, &mut App)>;

/// Single-argument UI event callback passed from root view to child components.
pub type ArgCallback<T> = Box<dyn Fn(T, &mut Window, &mut App)>;

pub mod batch_rename_modal;
pub mod bookmark_advanced;
pub mod bookmark_gdrive_fields;
pub mod bookmark_modal;
pub mod bookmark_proto_bar;
pub mod bookmark_telegram_fields;
pub mod chmod_modal;
pub mod chrome_ui;
pub mod conflict_modal;
pub mod copy_to_modal;
pub mod dialog_tabs;
pub mod file_list;
pub mod file_list_helpers;
pub mod folder_picker;
pub mod folder_sync_modal;
pub mod folder_tree;
pub mod home_dashboard;
pub mod home_dashboard_cards;
mod home_dashboard_pools;
pub mod info_modal;
mod info_modal_sha;
pub mod modal_ui;
pub mod modals;
pub mod nav_bar;
pub mod pool_modal;
pub mod pool_quota_section;
pub mod preview_body;
pub mod preview_panel;
pub mod settings_modal;
pub mod settings_pool_encryption;
pub mod settings_security;
pub mod sidebar;
pub mod sidebar_helpers;
pub mod sidebar_pools;
pub mod status_bar;
pub mod status_quota;
pub mod tab_bar;
pub mod telegram_access_hero;
pub mod telegram_access_invites;
pub mod telegram_access_key;
pub mod telegram_access_modal;
pub mod telegram_access_sections;
pub mod telegram_login_modal;
pub mod toast;
pub mod toolbar;
pub mod toolbar_controls;
pub mod transfer_filter;
pub mod transfer_panel;
pub mod transfer_row;
pub mod update_modal;
pub mod update_modal_hero;
pub mod update_modal_notes;
pub mod update_modal_sections;
