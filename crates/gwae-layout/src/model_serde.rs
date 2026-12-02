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
