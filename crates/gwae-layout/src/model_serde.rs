//! Serialization notes for the layout model.
//!
//! `Layout` derives `Serialize`/`Deserialize` directly so the binary can dump
//! the whole tree via `Alt+Shift+d`. Round-trip identity is verified in tests
//! below (`serde_json` is a dev-dependency only; the library keeps its
//! std + serde surface, per the monorepo rules).

#[cfg(test)]
mod tests {
    use crate::{Layout, Width};

    #[test]
    fn default_layout_roundtrips() {
        let layout = Layout::default();
        let json = serde_json::to_string(&layout).unwrap();
        let back: Layout = serde_json::from_str(&json).unwrap();
        assert_eq!(layout, back);
    }

    #[test]
    fn multi_column_roundtrips() {
        let mut layout = Layout::default();
        let row = layout.focus.row;
        let p = layout.alloc_pane();
        layout.add_column(row, Width::Cells(40), vec![p]);
        let json = serde_json::to_string(&layout).unwrap();
        let back: Layout = serde_json::from_str(&json).unwrap();
        assert_eq!(layout, back);
    }

    #[test]
    fn legacy_pane_status_is_ignored_on_load() {
        // Handovers and session files from older gwae carried a `status`
        // per pane. It is no longer part of the wire format: any value must
        // still parse, and the loaded pane starts as `Plain`.
        use crate::Pane;
        for st in ["Plain", "Running", "Idle", "Failed", "Done", "Sparkling"] {
            let json = format!(r#"{{"id":7,"status":"{st}"}}"#);
            let p: Pane = serde_json::from_str(&json).unwrap();
            assert_eq!(p.id, 7);
        }
    }

    #[test]
    fn serialized_panes_carry_no_status() {
        let mut layout = Layout::default();
        let row = layout.focus.row;
        let p = layout.alloc_pane();
        layout.add_column(row, Width::Cells(40), vec![p]);
        let json = serde_json::to_string(&layout).unwrap();
        assert!(!json.contains("status"), "{json}");
        let back: Layout = serde_json::from_str(&json).unwrap();
        assert_eq!(layout, back);
    }
}
