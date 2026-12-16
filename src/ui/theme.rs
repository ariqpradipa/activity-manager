//! Adaptive dark and light palettes for Activity Manager.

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

            window_bg: c(0x121416),
            sidebar_bg: c(0x181b1e),
            titlebar_bg: c(0x191c1f),
            panel_bg: c(0x15171a),
            surface_bg: c(0x1e2125),
            surface_hover: c(0x282c31),
            surface_active: c(0x32373d),
            row_alt: ca(0xffffff00),
            row_hover: ca(0xffffff09),
            row_selected: ca(0xb4f77617),
            row_selected_border: ca(0xb4f77648),
            input_bg: c(0x101215),
            badge_bg: ca(0xffffff13),
            overlay_scrim: ca(0x090b0eb3),

            border: ca(0xffffff1a),
            border_subtle: ca(0xffffff10),
            border_strong: ca(0xffffff2b),

            text_primary: c(0xf4f6f7),
            text_secondary: c(0xbdc3cb),
            text_muted: c(0x939ba7),
            text_on_accent: c(0x142009),

            accent: c(0xb6f57a),
            accent_soft: ca(0xb6f57a19),
            success: c(0x60dfae),
            success_soft: ca(0x60dfae1c),
            warning: c(0xf6bd76),
            warning_soft: ca(0xf6bd7622),
            danger: c(0xff8086),
            danger_soft: ca(0xff80861f),

            cpu_user: c(0xb6f57a),
            cpu_system: c(0x55c5ac),
            p_core: c(0xb6f57a),
            e_core: c(0x6acef9),
            mem_app: c(0xbba1ff),
            mem_wired: c(0x78bcff),
            mem_compressed: c(0xf2a0bf),
            mem_cached: c(0x66ceba),
            gpu: c(0x79bcff),
            disk_read: c(0xffb276),
            disk_write: c(0xf38883),
            net_rx: c(0x55ddcc),
            net_tx: c(0x77a8ff),
        }
    }

    pub fn light() -> Self {
        Self {
            is_dark: false,

            window_bg: c(0xf2f4f5),
            sidebar_bg: c(0xf6f8fa),
            titlebar_bg: c(0xfbfcfc),
            panel_bg: c(0xffffff),
            surface_bg: c(0xf4f6f7),
            surface_hover: c(0xedf0f2),
            surface_active: c(0xe6eaed),
            row_alt: ca(0x00000000),
            row_hover: ca(0x14262f08),
            row_selected: ca(0x6aae221a),
            row_selected_border: ca(0x659b3140),
            input_bg: c(0xf8fafb),
            badge_bg: ca(0x1327370c),
            overlay_scrim: ca(0x0c162270),

            border: ca(0x19272c21),
            border_subtle: ca(0x19272c13),
            border_strong: ca(0x19272c36),

            text_primary: c(0x151a20),
            text_secondary: c(0x48535e),
            text_muted: c(0x646f7b),
            text_on_accent: c(0xffffff),

            accent: c(0x437607),
            accent_soft: ca(0x77b72620),
            success: c(0x06795c),
            success_soft: ca(0x0a936a1b),
            warning: c(0x995408),
            warning_soft: ca(0xb769081a),
            danger: c(0xc63142),
            danger_soft: ca(0xc6314216),

            cpu_user: c(0x4a800b),
            cpu_system: c(0x178171),
            p_core: c(0x4a800b),
            e_core: c(0x1170ab),
            mem_app: c(0x7953c9),
            mem_wired: c(0x2872b9),
            mem_compressed: c(0xc4497d),
            mem_cached: c(0x00816e),
            gpu: c(0x2474be),
            disk_read: c(0xbd5e15),
            disk_write: c(0xcd434a),
            net_rx: c(0x008579),
            net_tx: c(0x3866ba),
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
