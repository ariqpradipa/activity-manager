//! Adaptive native macOS Dark & Light theme palettes for Activity Manager.

use gpui::{Hsla, Rgba, WindowAppearance, rgb, rgba};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemePreference {
    #[default]
    System,
    Dark,
    Light,
}

impl ThemePreference {
    pub fn cycle(self) -> Self {
        match self {
            ThemePreference::System => ThemePreference::Dark,
            ThemePreference::Dark => ThemePreference::Light,
            ThemePreference::Light => ThemePreference::System,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ThemePreference::System => "Auto",
            ThemePreference::Dark => "Dark",
            ThemePreference::Light => "Light",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub is_dark: bool,

    // Surfaces
    pub window_bg: Hsla,
    pub sidebar_bg: Hsla,
    pub titlebar_bg: Hsla,
    pub panel_bg: Hsla,
    pub surface_bg: Hsla,
    pub surface_hover: Hsla,
    pub surface_active: Hsla,
    pub row_alt: Hsla,
    pub row_hover: Hsla,
    pub row_selected: Hsla,
    pub row_selected_border: Hsla,
    pub input_bg: Hsla,
    pub badge_bg: Hsla,
    pub overlay_scrim: Hsla,

    // Borders
    pub border: Hsla,
    pub border_subtle: Hsla,
    pub border_strong: Hsla,

    // Typography
    pub text_primary: Hsla,
    pub text_secondary: Hsla,
    pub text_muted: Hsla,
    pub text_on_accent: Hsla,

    // Brand & Semantic Accents
    pub accent: Hsla,
    pub accent_soft: Hsla,
    pub success: Hsla,
    pub success_soft: Hsla,
    pub warning: Hsla,
    pub warning_soft: Hsla,
    pub danger: Hsla,
    pub danger_soft: Hsla,

    // Telemetry series colors
    pub cpu_user: Hsla,
    pub cpu_system: Hsla,
    pub p_core: Hsla,
    pub e_core: Hsla,
    pub mem_app: Hsla,
    pub mem_wired: Hsla,
    pub mem_compressed: Hsla,
    pub mem_cached: Hsla,
    pub gpu: Hsla,
    pub disk_read: Hsla,
    pub disk_write: Hsla,
    pub net_rx: Hsla,
    pub net_tx: Hsla,
}

#[inline]
fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}

#[inline]
fn ca(hex: u32) -> Hsla {
    rgba(hex).into()
}

impl Theme {
    pub fn resolve(pref: ThemePreference, appearance: WindowAppearance) -> Self {
        let dark = match pref {
            ThemePreference::Dark => true,
            ThemePreference::Light => false,
            ThemePreference::System => matches!(
                appearance,
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
        };
        if dark { Self::dark() } else { Self::light() }
    }

    pub fn dark() -> Self {
        Self {
            is_dark: true,

            window_bg: ca(0x111317f5),
            sidebar_bg: ca(0x161920cc),
            titlebar_bg: ca(0x161920e6),
            panel_bg: c(0x181b21),
            surface_bg: c(0x1d2129),
            surface_hover: c(0x252a34),
            surface_active: c(0x2c3240),
            row_alt: ca(0xffffff05),
            row_hover: ca(0xffffff0b),
            row_selected: ca(0x0a84ff2b),
            row_selected_border: ca(0x0a84ff88),
            input_bg: ca(0x0b0d11cc),
            badge_bg: ca(0xffffff12),
            overlay_scrim: ca(0x00000099),

            border: ca(0xffffff14),
            border_subtle: ca(0xffffff0b),
            border_strong: ca(0xffffff24),

            text_primary: c(0xf2f4f8),
            text_secondary: c(0xa3adbf),
            text_muted: c(0x6e7789),
            text_on_accent: c(0xffffff),

            accent: c(0x0a84ff),
            accent_soft: ca(0x0a84ff22),
            success: c(0x30d158),
            success_soft: ca(0x30d15820),
            warning: c(0xff9f0a),
            warning_soft: ca(0xff9f0a22),
            danger: c(0xff453a),
            danger_soft: ca(0xff453a24),

            cpu_user: c(0x3898ff),
            cpu_system: c(0xff5f57),
            p_core: c(0x3898ff),
            e_core: c(0x30d158),
            mem_app: c(0x30d158),
            mem_wired: c(0xff9f0a),
            mem_compressed: c(0xbf5af2),
            mem_cached: c(0x64d2ff),
            gpu: c(0x9e7bff),
            disk_read: c(0x30d158),
            disk_write: c(0xff9f0a),
            net_rx: c(0x5ac8fa),
            net_tx: c(0xff375f),
        }
    }

    pub fn light() -> Self {
        Self {
            is_dark: false,

            window_bg: ca(0xf8f9fbf8),
            sidebar_bg: ca(0xeeeff3d8),
            titlebar_bg: ca(0xf4f5f8eb),
            panel_bg: c(0xffffff),
            surface_bg: c(0xf4f5f8),
            surface_hover: c(0xeaeaef),
            surface_active: c(0xe1e3ea),
            row_alt: ca(0x00000004),
            row_hover: ca(0x00000009),
            row_selected: ca(0x007aff1e),
            row_selected_border: ca(0x007aff77),
            input_bg: c(0xffffff),
            badge_bg: ca(0x0000000d),
            overlay_scrim: ca(0x0f121866),

            border: ca(0x00000014),
            border_subtle: ca(0x0000000b),
            border_strong: ca(0x00000024),

            text_primary: c(0x16181d),
            text_secondary: c(0x525a69),
            text_muted: c(0x848c9c),
            text_on_accent: c(0xffffff),

            accent: c(0x007aff),
            accent_soft: ca(0x007aff1a),
            success: c(0x1e9e42),
            success_soft: ca(0x1e9e421a),
            warning: c(0xd97706),
            warning_soft: ca(0xd977061e),
            danger: c(0xdc2626),
            danger_soft: ca(0xdc26261a),

            cpu_user: c(0x007aff),
            cpu_system: c(0xe5484d),
            p_core: c(0x007aff),
            e_core: c(0x1e9e42),
            mem_app: c(0x1e9e42),
            mem_wired: c(0xd97706),
            mem_compressed: c(0x9333ea),
            mem_cached: c(0x0284c7),
            gpu: c(0x7c3aed),
            disk_read: c(0x16a34a),
            disk_write: c(0xd97706),
            net_rx: c(0x0284c7),
            net_tx: c(0xe11d48),
        }
    }

    /// Returns a color with overridden alpha for translucent fills.
    pub fn with_alpha(mut color: Hsla, alpha: f32) -> Hsla {
        color.a = alpha;
        color
    }
}

#[allow(dead_code)]
fn _rgba_helper(v: Rgba) -> Hsla {
    v.into()
}
