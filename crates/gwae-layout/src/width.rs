use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Preset {
    Quarter,
    Third,
    Half,
    TwoThirds,
    ThreeQuarters,
    Full,
}

impl Preset {
    pub const DEFAULT: Preset = Preset::Quarter;

    pub fn ratio(self) -> (u16, u16) {
        match self {
            Preset::Quarter => (1, 4),
            Preset::Third => (1, 3),
            Preset::Half => (1, 2),
            Preset::TwoThirds => (2, 3),
            Preset::ThreeQuarters => (3, 4),
            Preset::Full => (1, 1),
        }
    }

    pub fn next(self) -> Preset {
        match self {
            Preset::Quarter => Preset::Third,
            Preset::Third => Preset::Half,
            Preset::Half => Preset::Quarter,
            Preset::TwoThirds | Preset::ThreeQuarters | Preset::Full => Preset::Quarter,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "WireWidth", into = "WireWidth")]
pub enum Width {
    Preset(Preset),
    Cells(u16),
}

impl Width {
    pub const DEFAULT: Width = Width::Preset(Preset::Quarter);

    pub fn cells(self, viewport_cols: u16) -> u16 {
        match self {
            Width::Preset(p) => {
                let (n, d) = p.ratio();
                let cells = ((viewport_cols as u32) * (n as u32)).div_ceil(d as u32);
                cells.clamp(1, viewport_cols as u32) as u16
            }
            Width::Cells(c) => c.max(1),
        }
    }

    pub fn twelfths(self, viewport_cols: u16) -> u64 {
        match self {
            Width::Preset(p) => {
                let (n, d) = p.ratio();
                (viewport_cols as u64) * (n as u64) * (12 / d as u64)
            }
            Width::Cells(c) => (c.max(1) as u64) * 12,
        }
    }
}

impl Preset {
    pub fn by_name(name: &str) -> Option<Preset> {
        let n: String = name
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_lowercase())
            .collect();
        Some(match n.as_str() {
            "quarter" | "14" => Preset::Quarter,
            "third" | "13" => Preset::Third,
            "half" | "12" => Preset::Half,
            "twothirds" | "23" => Preset::TwoThirds,
            "threequarters" | "34" => Preset::ThreeQuarters,
            "full" | "1" | "11" => Preset::Full,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Preset::Quarter => "quarter",
            Preset::Third => "third",
            Preset::Half => "half",
            Preset::TwoThirds => "two-thirds",
            Preset::ThreeQuarters => "three-quarters",
            Preset::Full => "full",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum WireWidth {
    Name(String),
    Cells(u16),
    Table(WidthTable),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WidthTable {
    #[serde(alias = "Preset")]
    pub preset: Option<String>,
    #[serde(alias = "Cells")]
    pub cells: Option<u16>,
}

impl From<WireWidth> for Width {
    fn from(w: WireWidth) -> Width {
        match w {
            WireWidth::Name(n) => Preset::by_name(&n)
                .map(Width::Preset)
                .unwrap_or(Width::DEFAULT),
            WireWidth::Cells(c) => Width::Cells(c.max(1)),
            WireWidth::Table(t) => match (t.preset, t.cells) {
                (Some(p), _) => Preset::by_name(&p)
                    .map(Width::Preset)
                    .unwrap_or(Width::DEFAULT),
                (None, Some(c)) => Width::Cells(c.max(1)),
                (None, None) => Width::DEFAULT,
            },
        }
    }
}

impl From<Width> for WireWidth {
    fn from(w: Width) -> WireWidth {
        match w {
            Width::Preset(p) => WireWidth::Name(p.name().to_string()),
            Width::Cells(c) => WireWidth::Cells(c),
        }
    }
}

impl Default for Width {
    fn default() -> Self {
        Width::DEFAULT
    }
}
