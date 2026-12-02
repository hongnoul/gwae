use super::palette::Palette;
use gwae_term::CColor;
use serde::de::{self, Visitor};
use serde::Deserialize;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color(pub CColor);

impl Default for Color {
    fn default() -> Self {
        Color(CColor::Default)
    }
}

impl Color {
    pub fn color(self) -> CColor {
        self.0
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        deserializer.deserialize_any(ColorVisitor)
    }
}

struct ColorVisitor;

impl<'de> Visitor<'de> for ColorVisitor {
    type Value = Color;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a 256-color index (0-255), a hex RGB string like \"#00ffff\", or \"default\"")
    }

    fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        Ok(Color(CColor::Idx(v.min(255) as u8)))
    }

    fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        Ok(Color(CColor::Idx(v.clamp(0, 255) as u8)))
    }

    fn visit_str<E>(self, s: &str) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        if s.eq_ignore_ascii_case("default") {
            return Ok(Color(CColor::Default));
        }
        let hex = s.trim_start_matches('#');
        if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(de::Error::custom(
                "color must be \"default\" or a 6-digit hex RGB like \"#00ffff\"",
            ));
        }
        let r = u8::from_str_radix(&hex[0..2], 16).map_err(de::Error::custom)?;
        let g = u8::from_str_radix(&hex[2..4], 16).map_err(de::Error::custom)?;
        let b = u8::from_str_radix(&hex[4..6], 16).map_err(de::Error::custom)?;
        Ok(Color(CColor::Rgb(r, g, b)))
    }

    fn visit_string<E>(self, s: String) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        self.visit_str(&s)
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ThemeConfig {
    pub base: Option<Color>,
    pub surface: Option<Color>,
    pub overlay: Option<Color>,
    pub accent: Option<Color>,
    pub text: Option<Color>,
    pub label: Option<Color>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ThemeTable {
    #[allow(dead_code)]
    preset: Option<de::IgnoredAny>,
    base: Option<Color>,
    surface: Option<Color>,
    overlay: Option<Color>,
    accent: Option<Color>,
    text: Option<Color>,
    label: Option<Color>,
}

impl<'de> Deserialize<'de> for ThemeConfig {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct ThemeVisitor;
        impl<'de> Visitor<'de> for ThemeVisitor {
            type Value = ThemeConfig;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a [theme] table of color overrides")
            }
            fn visit_str<E>(self, _v: &str) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                Ok(ThemeConfig::default())
            }
            fn visit_string<E>(self, _v: String) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                Ok(ThemeConfig::default())
            }
            fn visit_map<A>(self, map: A) -> Result<Self::Value, A::Error>
            where
                A: de::MapAccess<'de>,
            {
                let t = ThemeTable::deserialize(de::value::MapAccessDeserializer::new(map))?;
                Ok(ThemeConfig {
                    base: t.base,
                    surface: t.surface,
                    overlay: t.overlay,
                    accent: t.accent,
                    text: t.text,
                    label: t.label,
                })
            }
        }
        deserializer.deserialize_any(ThemeVisitor)
    }
}

impl ThemeConfig {
    pub fn resolve(&self) -> Palette {
        let mut p = Palette::RETRO;
        if let Some(c) = self.base {
            p.base = c.color();
        }
        if let Some(c) = self.surface {
            p.surface = c.color();
        }
        if let Some(c) = self.overlay {
            p.overlay = c.color();
        }
        if let Some(c) = self.accent {
            p.accent = c.color();
        }
        if let Some(c) = self.text {
            p.text = c.color();
        }
        if let Some(c) = self.label {
            p.label = c.color();
        }
        p
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_config_keeps_retro() {
        #[derive(Deserialize)]
        struct W {
            #[serde(default)]
            theme: ThemeConfig,
        }
        let w: W = toml::from_str("").unwrap();
        assert_eq!(w.theme.resolve(), Palette::RETRO);
    }

    #[test]
    fn overrides_replace_only_the_named_keys() {
        #[derive(Deserialize)]
        struct W {
            theme: ThemeConfig,
        }
        let w: W =
            toml::from_str("[theme]\naccent = \"#ff00ff\"\nlabel = 12\ntext = \"default\"\n")
                .unwrap();
        let p = w.theme.resolve();
        assert_eq!(p.accent, CColor::Rgb(0xff, 0x00, 0xff));
        assert_eq!(p.label, CColor::Idx(12));
        assert_eq!(p.text, CColor::Default);
        assert_eq!(p.base, Palette::RETRO.base, "rest of retro is kept");
    }

    #[test]
    fn color_accepts_index_hex_and_default() {
        #[derive(Deserialize)]
        struct W {
            c: Color,
        }
        let w: W = toml::from_str("c = 12").unwrap();
        assert_eq!(w.c.color(), CColor::Idx(12));
        let w: W = toml::from_str("c = \"#00ffff\"").unwrap();
        assert_eq!(w.c.color(), CColor::Rgb(0x00, 0xff, 0xff));
        let w: W = toml::from_str("c = \"00ffff\"").unwrap();
        assert_eq!(w.c.color(), CColor::Rgb(0x00, 0xff, 0xff));
        let w: W = toml::from_str("c = \"default\"").unwrap();
        assert_eq!(w.c.color(), CColor::Default);
    }

    #[test]
    fn retired_preset_is_silently_ignored() {
        #[derive(Deserialize)]
        struct W {
            theme: ThemeConfig,
        }
        let w: W = toml::from_str("theme = \"nord\"").unwrap();
        assert_eq!(w.theme.resolve(), Palette::RETRO);
        let w: W = toml::from_str("[theme]\npreset = \"nord\"\n").unwrap();
        assert_eq!(w.theme.resolve(), Palette::RETRO);
    }

    #[test]
    fn unknown_theme_key_is_a_parse_error() {
        let r = toml::from_str::<ThemeConfig>("[theme]\nacccent = \"#ff0000\"\n");
        assert!(r.is_err(), "typos must fail loudly, not paint silently");
    }

    #[test]
    fn removed_status_tint_keys_are_parse_errors() {
        #[derive(Deserialize)]
        #[allow(dead_code)]
        struct W {
            theme: ThemeConfig,
        }
        for key in ["running", "idle", "failed", "done"] {
            let src = format!("[theme]\n{key} = \"#ffffff\"\n");
            assert!(toml::from_str::<W>(&src).is_err(), "{key} must be rejected");
        }
    }
}
