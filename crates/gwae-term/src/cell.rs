#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CColor {
    #[default]
    Default,
    Idx(u8),
    Rgb(u8, u8, u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Style {
    pub fg: CColor,
    pub bg: CColor,
    pub underline_color: CColor,
    pub bold: bool,
    pub underline: bool,
    pub inverse: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub ch: char,
    pub combining: [char; MAX_COMBINING],
    pub style: Style,
    pub width: u8,
}

pub const MAX_COMBINING: usize = 5;

pub const NO_COMBINING: [char; MAX_COMBINING] = ['\0'; MAX_COMBINING];

impl Cell {
    pub fn push_codepoints(&self, out: &mut String) {
        out.push(self.ch);
        for &c in &self.combining {
            if c == '\0' {
                break;
            }
            out.push(c);
        }
    }
}

impl Default for Cell {
    fn default() -> Self {
        Cell {
            ch: ' ',
            combining: NO_COMBINING,
            style: Style::default(),
            width: 1,
        }
    }
}
