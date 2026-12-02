use crate::cell::Cell;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Damage {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
}

pub trait TermGrid {
    fn size(&self) -> Size;
    fn resize(&mut self, size: Size);
    fn feed(&mut self, bytes: &[u8]) -> Vec<Damage>;
    fn cell(&self, x: u16, y: u16) -> Cell;
    fn title(&self) -> &str;
    fn cursor_position(&self) -> (u16, u16);
    fn hide_cursor(&self) -> bool;
    fn scrollback_offset(&self) -> usize;
    fn visible_text(&self) -> String {
        let size = self.size();
        let mut out = String::new();
        for y in 0..size.rows {
            let mut line = String::new();
            for x in 0..size.cols {
                let c = self.cell(x, y);
                if c.width != 0 {
                    c.push_codepoints(&mut line);
                }
            }
            let line = line.trim_end();
            if y > 0 {
                out.push('\n');
            }
            out.push_str(line);
        }
        out.trim_end_matches('\n').to_string()
    }
    fn session_text(&mut self) -> String {
        self.visible_text()
    }
}
