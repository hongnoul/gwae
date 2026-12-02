pub use gwae_term::{Cell, Damage, NullGrid, Size, Style, TermGrid};

#[derive(Debug, Clone, Default)]
pub struct FakeTerminal {
    size: Size,
    pub rows: Vec<Vec<char>>,
    pub fed: Vec<u8>,
    pub title: String,
}

impl FakeTerminal {
    pub fn new(size: Size) -> Self {
        let rows = vec![vec![' '; size.cols as usize]; size.rows as usize];
        FakeTerminal {
            size,
            rows,
            fed: Vec::new(),
            title: String::new(),
        }
    }

    pub fn frame(&self) -> Vec<String> {
        self.rows.iter().map(|r| r.iter().collect()).collect()
    }
}

impl TermGrid for FakeTerminal {
    fn size(&self) -> Size {
        self.size
    }
    fn resize(&mut self, size: Size) {
        self.size = size;
        self.rows = vec![vec![' '; size.cols as usize]; size.rows as usize];
    }
    fn feed(&mut self, bytes: &[u8]) -> Vec<Damage> {
        self.fed.extend_from_slice(bytes);
        vec![Damage {
            x: 0,
            y: 0,
            w: self.size.cols,
            h: self.size.rows,
        }]
    }
    fn cell(&self, x: u16, y: u16) -> Cell {
        let ch = self
            .rows
            .get(y as usize)
            .and_then(|r| r.get(x as usize))
            .copied()
            .unwrap_or(' ');
        Cell {
            ch,
            style: Style::default(),
            width: 1,
            ..Cell::default()
        }
    }

    fn title(&self) -> &str {
        &self.title
    }

    fn cursor_position(&self) -> (u16, u16) {
        (0, 0)
    }

    fn hide_cursor(&self) -> bool {
        false
    }

    fn scrollback_offset(&self) -> usize {
        0
    }
}
