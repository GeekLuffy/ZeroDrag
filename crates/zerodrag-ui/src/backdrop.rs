//! Windows 11 native glass backdrop, rounded corners, and Mica design tokens.

use thiserror::Error;

/// Errors returned by Windows DWM backdrop and glass styling operations.
#[derive(Debug, Error)]
pub enum BackdropError {
    /// A Win32 or DWM API call failed.
    #[error("DWM operation `{operation}` failed: {source}")]
    Win32 {
        /// Name of the DWM operation that failed.
        operation: &'static str,
        /// Underlying Windows error.
        #[source]
        source: windows_core::Error,
    },
}

/// System backdrop material supported by Windows 11 DWM.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackdropKind {
    /// No system backdrop (`DWMSBT_NONE`).
    None,
    /// Standard Mica material (`DWMSBT_MAINWINDOW`).
    Mica,
    /// Tabbed / Mica Alt material (`DWMSBT_TABBEDWINDOW`).
    MicaAlt,
    /// Translucent Acrylic material (`DWMSBT_TRANSIENTWINDOW`).
    Acrylic,
}

/// Window corner rounding preference (`DWM_WINDOW_CORNER_PREFERENCE`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CornerPreference {
    /// Let DWM choose the default rounding (`DWMWCP_DEFAULT`).
    Default,
    /// Square corners (`DWMWCP_DONOTROUND`).
    DoNotRound,
    /// Standard rounded corners (`DWMWCP_ROUND`).
    Round,
    /// Small-radius rounded corners (`DWMWCP_ROUNDSMALL`).
    RoundSmall,
}

/// Light or dark appearance mode for Mica and Acrylic surfaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    /// Dark Mica theme.
    Dark,
    /// Light Mica theme.
    Light,
}

/// RGBA color represented as normalized `[0.0, 1.0]` floating-point channels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorRgba {
    /// Red channel in `[0.0, 1.0]`.
    pub r: f32,
    /// Green channel in `[0.0, 1.0]`.
    pub g: f32,
    /// Blue channel in `[0.0, 1.0]`.
    pub b: f32,
    /// Alpha channel in `[0.0, 1.0]`.
    pub a: f32,
}

impl ColorRgba {
    /// Creates a new normalized RGBA color.
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    /// Creates an RGBA color from 8-bit integer channels.
    pub const fn from_u8(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
            a: a as f32 / 255.0,
        }
    }

    /// Converts this color to a GPUI `Rgba` value.
    pub fn to_gpui_rgba(self) -> gpui::Rgba {
        gpui::Rgba {
            r: self.r,
            g: self.g,
            b: self.b,
            a: self.a,
        }
    }

    /// Converts this color to a Direct2D `D2D1_COLOR_F`.
    #[cfg(windows)]
    pub fn to_d2d_color_f(self) -> windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
        windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
            r: self.r,
            g: self.g,
            b: self.b,
            a: self.a,
        }
    }
}

/// Design tokens for ZeroDrag's Windows 11 Dark and Light Mica surfaces.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThemeTokens {
    /// Active theme polarity.
    pub mode: ThemeMode,
    /// Preferred DWM system backdrop material.
    pub backdrop: BackdropKind,
    /// Corner rounding preference for top-level glass windows.
    pub corner_preference: CornerPreference,
    /// Corner radius in logical pixels for inner cards and pills.
    pub corner_radius_px: f32,
    /// Base translucent surface tint layered over Mica.
    pub surface_tint: ColorRgba,
    /// Elevated card / control surface fill.
    pub surface_elevated: ColorRgba,
    /// Subtle hairline border color.
    pub border_subtle: ColorRgba,
    /// Primary foreground text color.
    pub text_primary: ColorRgba,
    /// Secondary / muted foreground text color.
    pub text_secondary: ColorRgba,
    /// Primary accent color for active focus and target outlines.
    pub accent: ColorRgba,
    /// Destructive / Stop action pill fill.
    pub danger: ColorRgba,
    /// Confirm / Approve action pill fill.
    pub confirm: ColorRgba,
    /// Translucent fill for screen-space target highlight boxes.
    pub overlay_highlight_fill: ColorRgba,
    /// Stroke color for screen-space target highlight boxes.
    pub overlay_highlight_stroke: ColorRgba,
}

impl ThemeTokens {
    /// Returns the Dark Mica design token palette.
    pub const fn dark_mica() -> Self {
        Self {
            mode: ThemeMode::Dark,
            backdrop: BackdropKind::Mica,
            corner_preference: CornerPreference::Round,
            corner_radius_px: 12.0,
            surface_tint: ColorRgba::from_u8(28, 28, 32, 180),
            surface_elevated: ColorRgba::from_u8(44, 44, 50, 210),
            border_subtle: ColorRgba::from_u8(255, 255, 255, 28),
            text_primary: ColorRgba::from_u8(245, 246, 250, 255),
            text_secondary: ColorRgba::from_u8(178, 182, 194, 255),
            accent: ColorRgba::from_u8(96, 165, 250, 255),
            danger: ColorRgba::from_u8(220, 53, 69, 235),
            confirm: ColorRgba::from_u8(34, 197, 94, 235),
            overlay_highlight_fill: ColorRgba::from_u8(96, 165, 250, 42),
            overlay_highlight_stroke: ColorRgba::from_u8(96, 165, 250, 230),
        }
    }

    /// Returns the Light Mica design token palette.
    pub const fn light_mica() -> Self {
        Self {
            mode: ThemeMode::Light,
            backdrop: BackdropKind::Mica,
            corner_preference: CornerPreference::Round,
            corner_radius_px: 12.0,
            surface_tint: ColorRgba::from_u8(248, 249, 252, 190),
            surface_elevated: ColorRgba::from_u8(255, 255, 255, 225),
            border_subtle: ColorRgba::from_u8(15, 23, 42, 24),
            text_primary: ColorRgba::from_u8(20, 22, 28, 255),
            text_secondary: ColorRgba::from_u8(92, 99, 114, 255),
            accent: ColorRgba::from_u8(37, 99, 235, 255),
            danger: ColorRgba::from_u8(210, 42, 58, 235),
            confirm: ColorRgba::from_u8(22, 163, 74, 235),
            overlay_highlight_fill: ColorRgba::from_u8(37, 99, 235, 36),
            overlay_highlight_stroke: ColorRgba::from_u8(37, 99, 235, 225),
        }
    }

    /// Returns the design token palette matching the requested `ThemeMode`.
    pub const fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self::dark_mica(),
            ThemeMode::Light => Self::light_mica(),
        }
    }
}

#[cfg(windows)]
mod win32 {
    use super::{BackdropError, BackdropKind, CornerPreference, ThemeMode, ThemeTokens};
    use std::mem::size_of;
    use windows::Win32::Foundation::HWND;
    use windows_core::BOOL;
    use windows::Win32::Graphics::Dwm::{
        DWM_SYSTEMBACKDROP_TYPE, DWM_WINDOW_CORNER_PREFERENCE, DWMSBT_MAINWINDOW, DWMSBT_NONE,
        DWMSBT_TABBEDWINDOW, DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE,
        DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DEFAULT,
        DWMWCP_DONOTROUND, DWMWCP_ROUND, DWMWCP_ROUNDSMALL, DwmExtendFrameIntoClientArea,
        DwmSetWindowAttribute, DWMWINDOWATTRIBUTE,
    };
    use windows::Win32::UI::Controls::MARGINS;

    fn set_dwm_attribute<T>(
        hwnd: HWND,
        attr: DWMWINDOWATTRIBUTE,
        value: &T,
        operation: &'static str,
    ) -> Result<(), BackdropError> {
        // SAFETY: `value` is a valid stack-allocated DWM attribute value whose size matches `size_of::<T>()`.
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                attr,
                (value as *const T).cast(),
                size_of::<T>() as u32,
            )
        }
        .map_err(|source| BackdropError::Win32 { operation, source })
    }

    /// Applies the requested Windows 11 system backdrop (`Mica`, `MicaAlt`, `Acrylic`, or `None`).
    pub fn apply_backdrop(hwnd: HWND, kind: BackdropKind) -> Result<(), BackdropError> {
        let backdrop: DWM_SYSTEMBACKDROP_TYPE = match kind {
            BackdropKind::None => DWMSBT_NONE,
            BackdropKind::Mica => DWMSBT_MAINWINDOW,
            BackdropKind::MicaAlt => DWMSBT_TABBEDWINDOW,
            BackdropKind::Acrylic => DWMSBT_TRANSIENTWINDOW,
        };
        set_dwm_attribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            &backdrop,
            "DWMWA_SYSTEMBACKDROP_TYPE",
        )
    }

    /// Applies the requested Windows 11 corner rounding preference (e.g. `DWMWCP_ROUND`).
    pub fn apply_corner_preference(
        hwnd: HWND,
        pref: CornerPreference,
    ) -> Result<(), BackdropError> {
        let corner: DWM_WINDOW_CORNER_PREFERENCE = match pref {
            CornerPreference::Default => DWMWCP_DEFAULT,
            CornerPreference::DoNotRound => DWMWCP_DONOTROUND,
            CornerPreference::Round => DWMWCP_ROUND,
            CornerPreference::RoundSmall => DWMWCP_ROUNDSMALL,
        };
        set_dwm_attribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner,
            "DWMWA_WINDOW_CORNER_PREFERENCE",
        )
    }

    /// Enables or disables immersive dark mode on the window frame.
    pub fn apply_dark_mode(hwnd: HWND, dark: bool) -> Result<(), BackdropError> {
        let enabled = BOOL::from(dark);
        set_dwm_attribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &enabled,
            "DWMWA_USE_IMMERSIVE_DARK_MODE",
        )
    }

    /// Extends the DWM frame into the entire client area so Mica/Acrylic shows across the window.
    pub fn extend_frame_into_client(hwnd: HWND) -> Result<(), BackdropError> {
        let margins = MARGINS {
            cxLeftWidth: -1,
            cxRightWidth: -1,
            cyTopHeight: -1,
            cyBottomHeight: -1,
        };
        // SAFETY: `margins` is a valid `MARGINS` struct passed to `DwmExtendFrameIntoClientArea`.
        unsafe { DwmExtendFrameIntoClientArea(hwnd, &margins) }.map_err(|source| {
            BackdropError::Win32 {
                operation: "DwmExtendFrameIntoClientArea",
                source,
            }
        })
    }

    /// Applies the full Windows 11 glass window style from a `ThemeTokens` configuration.
    pub fn apply_glass_window_style(
        hwnd: HWND,
        tokens: &ThemeTokens,
    ) -> Result<(), BackdropError> {
        apply_dark_mode(hwnd, tokens.mode == ThemeMode::Dark)?;
        apply_corner_preference(hwnd, tokens.corner_preference)?;
        extend_frame_into_client(hwnd)?;
        apply_backdrop(hwnd, tokens.backdrop)?;
        Ok(())
    }
}

#[cfg(windows)]
pub use win32::{
    apply_backdrop, apply_corner_preference, apply_dark_mode, apply_glass_window_style,
    extend_frame_into_client,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_and_light_mica_tokens_have_distinct_polarities() {
        let dark = ThemeTokens::dark_mica();
        let light = ThemeTokens::light_mica();

        assert_eq!(dark.mode, ThemeMode::Dark);
        assert_eq!(light.mode, ThemeMode::Light);
        assert_eq!(dark.backdrop, BackdropKind::Mica);
        assert_eq!(light.backdrop, BackdropKind::Mica);
        assert_eq!(dark.corner_preference, CornerPreference::Round);
        assert_eq!(light.corner_preference, CornerPreference::Round);

        // Dark mode uses light text on dark surface; light mode uses dark text on light surface.
        assert!(dark.text_primary.r > 0.9);
        assert!(light.text_primary.r < 0.2);
        assert!(dark.surface_tint.r < 0.2);
        assert!(light.surface_tint.r > 0.9);
    }

    #[test]
    fn for_mode_returns_matching_palette() {
        assert_eq!(
            ThemeTokens::for_mode(ThemeMode::Dark),
            ThemeTokens::dark_mica()
        );
        assert_eq!(
            ThemeTokens::for_mode(ThemeMode::Light),
            ThemeTokens::light_mica()
        );
    }

    #[test]
    fn color_conversion_preserves_channels() {
        let c = ColorRgba::from_u8(255, 0, 128, 255);
        let gpui_c = c.to_gpui_rgba();
        assert!((gpui_c.r - 1.0).abs() < 1e-6);
        assert!(gpui_c.g.abs() < 1e-6);
        assert!((gpui_c.b - (128.0 / 255.0)).abs() < 1e-6);
        assert!((gpui_c.a - 1.0).abs() < 1e-6);
    }
}
