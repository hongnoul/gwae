use gwae_term::CColor;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub base: CColor,
    pub surface: CColor,
    pub overlay: CColor,
    pub accent: CColor,
    pub text: CColor,
    pub label: CColor,
}

const fn rgb(hex: u32) -> CColor {
    CColor::Rgb(
        ((hex >> 16) & 0xff) as u8,
        ((hex >> 8) & 0xff) as u8,
        (hex & 0xff) as u8,
    )
}

impl Default for Palette {
    fn default() -> Self {
        Palette::RETRO
    }
}

impl Palette {
    pub const RETRO: Palette = Palette {
        base: rgb(0x000000),
        surface: rgb(0x000000),
        overlay: rgb(0x3f3f3f),
        accent: rgb(0xffffff),
        text: rgb(0xffffff),
        label: rgb(0x808080),
    };

    pub fn muted(c: CColor) -> CColor {
        match c {
            CColor::Rgb(r, g, b) => CColor::Rgb(
                ((r as u16 * 3) / 5) as u8,
                ((g as u16 * 3) / 5) as u8,
                ((b as u16 * 3) / 5) as u8,
            ),
            other => other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_palette_is_retro() {
        let p = Palette::default();
        assert_eq!(p, Palette::RETRO);
        assert_eq!(p.base, CColor::Rgb(0, 0, 0));
        assert_eq!(p.surface, CColor::Rgb(0, 0, 0));
        assert_eq!(p.text, CColor::Rgb(0xff, 0xff, 0xff));
        for c in [p.overlay, p.accent, p.label] {
            assert!(matches!(c, CColor::Rgb(..)), "{c:?} is not an RGB color");
        }
        assert_ne!(
            p.accent, p.overlay,
            "focused and unfocused tiles must differ"
        );
    }

    #[test]
    fn muted_scales_rgb_and_passes_the_rest_through() {
        assert_eq!(
            Palette::muted(CColor::Rgb(0xff, 0xff, 0xff)),
            CColor::Rgb(0x99, 0x99, 0x99)
        );
        assert_eq!(Palette::muted(CColor::Idx(6)), CColor::Idx(6));
        assert_eq!(Palette::muted(CColor::Default), CColor::Default);
    }
}
