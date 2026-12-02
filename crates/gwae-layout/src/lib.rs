pub mod minimap;
pub mod model;
pub mod model_serde;
pub mod verbs;
pub mod viewport;
pub mod width;

pub use model::{Column, Focus, Layout, Pane, PaneId, Row, RowId};
pub use verbs::Action;
pub use viewport::{scroll_stops, snap_scroll, FollowScroll, Viewport};
pub use width::{Preset, Width};

pub type LayoutResult<T> = Result<T, LayoutError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LayoutError {
    UnknownRow(RowId),
    UnknownColumn(usize),
    UnknownPane(usize),
    NothingToKill,
}

impl std::fmt::Display for LayoutError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LayoutError::UnknownRow(r) => write!(f, "row {r} does not exist"),
            LayoutError::UnknownColumn(c) => write!(f, "column index {c} does not exist"),
            LayoutError::UnknownPane(p) => write!(f, "pane index {p} does not exist"),
            LayoutError::NothingToKill => write!(f, "no panes left to kill"),
        }
    }
}

impl std::error::Error for LayoutError {}
