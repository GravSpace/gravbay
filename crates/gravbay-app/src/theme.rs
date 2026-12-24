//! Design tokens for Gravbay's Material You (Material Design 3) dark and light palettes.
//!
//! Uses a calm Tonal Iris / Periwinkle seed with layered surface containers and
//! synchronizes `gpui-component` via [`Theme::update`] so popovers, tooltips,
//! inputs, and editors never drift from Gravbay's palette.

use gpui_kit::component::theme::{Theme, ThemeMode as UiThemeMode};
use gpui_kit::{px, rgb, rgba, App, Hsla, Rgba, WindowAppearance};
use gravbay_core::ThemeMode;

/// Explicit installed monospace family so `Theme::change` skips the upstream missing-font probe.
fn platform_mono_font() -> &'static str {
    if cfg!(target_os = "macos") {
        "Menlo"
    } else if cfg!(target_os = "windows") {
        "Consolas"
    } else {
        "DejaVu Sans Mono"
    }
}

/// Resolve whether dark mode should be active for a persisted `ThemeMode`.
pub fn resolve_is_dark(mode: ThemeMode, appearance: WindowAppearance) -> bool {
    match mode {
        ThemeMode::Light => false,
        ThemeMode::Dark => true,
        ThemeMode::System => matches!(
            appearance,
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ),
    }
}

/// Synchronize `gpui-component`'s colors, semantic tokens, radii, and typography with Material You.
pub fn sync_component_theme(is_dark: bool, cx: &mut App) {
    let mono = platform_mono_font();
    // Pre-assign an explicit mono family before `Theme::change` so gpui-component skips
    // probing its sentinel `"gpui-kit-font-that-is-not-installed"` family on theme switches.
    Theme::global_mut(cx).mono_font_family = mono.into();

    let mode = if is_dark {
        UiThemeMode::Dark
    } else {
        UiThemeMode::Light
    };
    Theme::change(mode, None, cx);

    let p = if is_dark {
        Palette::dark()
    } else {
        Palette::light()
    };
    Theme::update(cx, |theme| {
        theme.mono_font_family = mono.into();
        theme.font_size = px(13.0);
        theme.mono_font_size = px(12.5);
        theme.radius = px(14.0);
        theme.radius_lg = px(20.0);

        let c = &mut theme.colors;
        c.background = Hsla::from(p.bg_pane);
        c.foreground = Hsla::from(p.text_primary);
        c.input = Hsla::from(p.border);
        c.border = Hsla::from(p.border);
        c.ring = Hsla::from(p.primary);
        c.primary = Hsla::from(p.primary);
        c.primary_foreground = Hsla::from(p.on_primary);
        c.primary_hover = Hsla::from(p.primary);
        c.primary_active = Hsla::from(p.primary);
        c.popover = Hsla::from(p.bg_surface);
        c.popover_foreground = Hsla::from(p.text_primary);
        c.muted = Hsla::from(p.bg_input);
        c.muted_foreground = Hsla::from(p.text_muted);
        c.secondary = Hsla::from(p.secondary_container);
        c.secondary_foreground = Hsla::from(p.on_secondary_container);
        c.secondary_hover = Hsla::from(p.bg_hover);
        c.secondary_active = Hsla::from(p.bg_pill_active);
        c.accent = Hsla::from(p.secondary_container);
        c.accent_foreground = Hsla::from(p.on_secondary_container);
        c.danger = Hsla::from(p.status_error);
        c.danger_foreground = Hsla::from(if is_dark {
            rgb(0x690005)
        } else {
            rgb(0xFFFFFF)
        });
        c.danger_hover = Hsla::from(p.error_container);
        c.danger_active = Hsla::from(p.error_container);
        c.list = Hsla::from(p.bg_pane);
        c.list_head = Hsla::from(p.bg_pane);
        c.list_even = Hsla::from(p.bg_pane);
        c.list_hover = Hsla::from(p.bg_hover);
        c.list_active = Hsla::from(p.bg_selected);
        c.list_active_border = Hsla::from(p.border_pill_active);
        c.caret = Hsla::from(p.primary);
        c.selection = Hsla::from(if is_dark {
            rgba(0xADC6FF44)
        } else {
            rgba(0x3B5CCC30)
        });

        let mut hl = (*theme.highlight_theme).clone();
        hl.style.editor_background = Some(Hsla::from(p.bg_input));
        hl.style.editor_gutter_background = Some(Hsla::from(p.bg_input));
        hl.style.editor_active_line = Some(Hsla::from(p.bg_hover));
        hl.style.editor_active_line_number = Some(Hsla::from(p.text_primary));
        theme.highlight_theme = std::sync::Arc::new(hl);
    });
    Theme::sync_scrollbar_appearance(cx);
}

/// Material You (M3) tonal surface and container color palette.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    /// Surface Container Lowest — window frame and top chrome backdrop.
    pub bg_window: Rgba,
    /// Surface — primary file explorer pane and side preview surface.
    pub bg_pane: Rgba,
    /// Surface Container High — dialogs, context menus, and elevated snackbars.
    pub bg_surface: Rgba,
    /// Surface Container Highest — filled inputs, omnibox pill, and tooltips.
    pub bg_input: Rgba,
    /// Subtle on-surface state layer for hover feedback.
    pub bg_hover: Rgba,
    /// Active selection background (soft secondary container).
    pub bg_selected: Rgba,
    /// Active navigation pill / chip background (secondary container).
    pub bg_pill_active: Rgba,
    /// Resting chip / container button background (surface container).
    pub bg_pill_idle: Rgba,
    /// Outline Variant — standard container hairline.
    pub border: Rgba,
    /// Quiet internal divider hairline.
    pub border_subtle: Rgba,
    /// Active pill / focused element outline tint.
    pub border_pill_active: Rgba,
    /// On Surface — high-emphasis primary ink.
    pub text_primary: Rgba,
    /// On Surface Variant — secondary metadata ink.
    pub text_secondary: Rgba,
    /// Quiet muted ink for hints, shortcuts, and empty icons.
    pub text_muted: Rgba,
    /// Primary accent (alias of `primary` for concise call sites).
    pub accent: Rgba,
    /// M3 Primary role.
    pub primary: Rgba,
    /// M3 On Primary role.
    pub on_primary: Rgba,
    /// M3 Primary Container role.
    pub primary_container: Rgba,
    /// M3 On Primary Container role.
    pub on_primary_container: Rgba,
    /// M3 Secondary Container role.
    pub secondary_container: Rgba,
    /// M3 On Secondary Container role.
    pub on_secondary_container: Rgba,
    /// M3 Error Container role.
    pub error_container: Rgba,
    /// M3 On Error Container role.
    pub on_error_container: Rgba,
    /// Warm tertiary folder glyph tint harmonized with Tonal Iris.
    pub folder_amber: Rgba,
    /// Active transfer indicator tint.
    pub signal_amber: Rgba,
    pub status_success: Rgba,
    pub status_warning: Rgba,
    pub status_error: Rgba,
    pub is_dark: bool,
}

impl Palette {
    /// Material You light tonal palette (Tonal Iris / Periwinkle seed).
    pub fn light() -> Self {
        Self {
            bg_window: rgb(0xEDF0F7),
            bg_pane: rgb(0xFBFBFF),
            bg_surface: rgb(0xF0F2FA),
            bg_input: rgb(0xE6EAF4),
            bg_hover: rgba(0x181C2710),
            bg_selected: rgb(0xDCE5FF),
            bg_pill_active: rgb(0xDCE5FF),
            bg_pill_idle: rgb(0xEAEFF8),
            border: rgba(0x28304921),
            border_subtle: rgba(0x28304912),
            border_pill_active: rgba(0x3B5CCC47),
            text_primary: rgb(0x181C27),
            text_secondary: rgb(0x454B5E),
            text_muted: rgb(0x6C7286),
            accent: rgb(0x3B5CCC),
            primary: rgb(0x3B5CCC),
            on_primary: rgb(0xFFFFFF),
            primary_container: rgb(0xDAE2FF),
            on_primary_container: rgb(0x0F2764),
            secondary_container: rgb(0xDCE5FF),
            on_secondary_container: rgb(0x1C2A4B),
            error_container: rgb(0xFFDAD6),
            on_error_container: rgb(0x410002),
            folder_amber: rgb(0xB3770C),
            signal_amber: rgb(0xC98500),
            status_success: rgb(0x16794B),
            status_warning: rgb(0xA66D00),
            status_error: rgb(0xBA1A1A),
            is_dark: false,
        }
    }

    /// Material You dark tonal palette (Tonal Iris / Periwinkle seed).
    pub fn dark() -> Self {
        Self {
            bg_window: rgb(0x0F1117),
            bg_pane: rgb(0x161922),
            bg_surface: rgb(0x202430),
            bg_input: rgb(0x262B38),
            bg_hover: rgba(0xE3E6F212),
            bg_selected: rgb(0x2C3752),
            bg_pill_active: rgb(0x303B57),
            bg_pill_idle: rgb(0x1D212C),
            border: rgba(0xC5C8DC24),
            border_subtle: rgba(0xC5C8DC14),
            border_pill_active: rgba(0xADC6FF4A),
            text_primary: rgb(0xE3E6F2),
            text_secondary: rgb(0xB3B8CA),
            text_muted: rgb(0x82889C),
            accent: rgb(0xADC6FF),
            primary: rgb(0xADC6FF),
            on_primary: rgb(0x122D65),
            primary_container: rgb(0x274380),
            on_primary_container: rgb(0xD8E2FF),
            secondary_container: rgb(0x303B57),
            on_secondary_container: rgb(0xDAE2F9),
            error_container: rgb(0x5C1D1A),
            on_error_container: rgb(0xFFDAD6),
            folder_amber: rgb(0xF0C26C),
            signal_amber: rgb(0xF2B84B),
            status_success: rgb(0x7DDCA5),
            status_warning: rgb(0xF2C96B),
            status_error: rgb(0xFFB4AB),
            is_dark: true,
        }
    }
}
