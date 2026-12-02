use gwae_layout::{scroll_stops, Action, FollowScroll, Layout, Preset, Viewport, Width};
use proptest::prelude::*;

fn follow() -> FollowScroll {
    FollowScroll::default()
}

fn view() -> Viewport {
    Viewport::new(120)
}

fn random_actions() -> impl Strategy<Value = Vec<Action>> {
    use Action::*;
    let action = prop_oneof![
        Just(FocusLeft),
        Just(FocusRight),
        Just(FocusUp),
        Just(FocusDown),
        Just(SplitBelow),
        Just(NewColumn),
        Just(SpawnAgent),
        Just(MovePaneLeft),
        Just(MovePaneRight),
        Just(KillPane),
    ];
    prop::collection::vec(action, 0..40)
}

fn width_preserving_actions() -> impl Strategy<Value = Vec<Action>> {
    use Action::*;
    let action = prop_oneof![Just(MovePaneLeft), Just(MovePaneRight),];
    prop::collection::vec(action, 0..30)
}

fn total_widths(layout: &Layout) -> Vec<Width> {
    let mut out = Vec::new();
    for row in &layout.rows {
        for col in &row.columns {
            out.push(col.width);
        }
    }
    out
}

fn seed_columns(layout: &mut Layout, n: usize) {
    for _ in 0..n {
        let _ = layout.apply(Action::NewColumn, view(), follow());
        let _ = layout.apply(Action::FocusRight, view(), follow());
    }
}

proptest! {
    #[test]
    fn focus_stays_in_bounds(actions in random_actions()) {
        let mut layout = Layout::default();
        seed_columns(&mut layout, 4);
        for a in actions {
            let _ = layout.apply(a, view(), follow());
            let row = layout.focused_row().unwrap();
            assert!(row.columns.is_empty() || layout.focus.column < row.columns.len());
            if let Some(col) = row.columns.get(layout.focus.column) {
                assert!(layout.focus.pane < col.panes.len().max(1));
            }
        }
    }

    #[test]
    fn move_and_scroll_never_resize(actions in width_preserving_actions()) {
        let mut layout = Layout::default();
        seed_columns(&mut layout, 6);
        let before = total_widths(&layout);
        for a in actions {
            let _ = layout.apply(a, view(), follow());
        }
        let mut before_sorted: Vec<String> = before.iter().map(|w| format!("{w:?}")).collect();
        let mut after_sorted: Vec<String> =
            total_widths(&layout).iter().map(|w| format!("{w:?}")).collect();
        before_sorted.sort();
        after_sorted.sort();
        assert_eq!(before_sorted, after_sorted);
    }
}

#[test]
fn rows_never_reorder() {
    let mut layout = Layout::default();
    let a = layout.new_row();
    let b = layout.new_row();
    let ids: Vec<_> = layout.rows.iter().map(|r| r.id).collect();
    assert_eq!(ids, vec![layout.focus.row, a, b]);
    let _ = layout.apply(Action::NewColumn, view(), follow());
    let ids2: Vec<_> = layout.rows.iter().map(|r| r.id).collect();
    assert_eq!(ids, ids2);
}

#[test]
fn spawn_agent_inserts_column_right_of_focus_and_focuses_it() {
    let mut layout = Layout::default();
    let n_before = layout.focused_row().unwrap().columns.len();
    let _ = layout.apply(Action::FocusRight, view(), follow());
    let focused_before = layout.focus.column;
    let last_before = layout.focused_row().unwrap().columns.last().unwrap().panes[0];
    let _ = layout.apply(Action::SpawnAgent, view(), follow());
    let row = layout.focused_row().unwrap();
    assert_eq!(row.columns.len(), n_before + 1);
    assert_eq!(layout.focus.column, focused_before + 1);
    assert_eq!(row.columns[layout.focus.column].panes.len(), 1);
    assert_eq!(layout.focus.pane, 0);
    assert_eq!(row.columns.last().unwrap().panes[0], last_before);
}

#[test]
fn new_spawn_scrolls_the_new_pane_into_view() {
    let mut layout = Layout::default();
    for _ in 0..8 {
        let _ = layout.apply(Action::NewColumn, view(), follow());
    }
    if let Some(row) = layout.row_mut(layout.focus.row) {
        row.scroll_x = 0;
    }
    let n_before = layout.focused_row().unwrap().columns.len();
    let focused_before = layout.focus.column;
    let _ = layout.apply(Action::SpawnAgent, view(), follow());
    let row = layout.focused_row().unwrap();
    assert_eq!(row.columns.len(), n_before + 1);
    assert_eq!(layout.focus.column, focused_before + 1);
    let scroll_after = row.scroll_x;
    assert!(scroll_after > 0);
    let (s, e) = layout.focused_range(view().cols).unwrap();
    assert!(
        s as i32 - scroll_after < view().cols as i32,
        "new pane off-screen"
    );
    assert!(e as i32 - scroll_after >= 0);
}

#[test]
fn kill_pane_keeps_slot_then_falls_left() {
    let mut layout = Layout::default();
    let _ = layout.apply(Action::FocusRight, view(), follow());
    let _ = layout.apply(Action::FocusRight, view(), follow());
    let n = layout.focused_row().unwrap().columns.len();
    let right_pid = layout.focused_row().unwrap().columns[3].panes[0];
    let _ = layout.apply(Action::KillPane, view(), follow());
    let row = layout.focused_row().unwrap();
    assert_eq!(row.columns.len(), n - 1, "column collapsed");
    assert_eq!(layout.focus.column, 2, "focus keeps its slot");
    assert_eq!(row.columns[layout.focus.column].panes[0], right_pid);

    let left_pid = layout.focused_row().unwrap().columns[1].panes[0];
    let _ = layout.apply(Action::KillPane, view(), follow());
    assert_eq!(layout.focus.column, 1, "no column to the right, fall left");
    let row = layout.focused_row().unwrap();
    assert_eq!(row.columns[layout.focus.column].panes[0], left_pid);
}

#[test]
fn close_pane_removes_by_id_and_compacts() {
    let mut layout = Layout::default();
    let _ = layout.apply(Action::FocusRight, view(), follow());
    let _ = layout.apply(Action::FocusRight, view(), follow());
    let focused = layout.focused_pane_id().unwrap();
    let dead = layout.focused_row().unwrap().columns[0].panes[0];
    let _ = layout.apply(Action::ClosePane(dead), view(), follow());
    let row = layout.focused_row().unwrap();
    assert_eq!(row.columns.len(), 3, "column collapsed");
    assert_eq!(layout.focus.column, 1);
    assert_eq!(layout.focused_pane_id(), Some(focused));
    assert!(layout.locate_pane(dead).is_none(), "dead pane fully gone");
    assert!(!layout.panes.contains_key(&dead), "pane record dropped");
}

#[test]
fn close_focused_pane_in_stack_prefers_pane_above() {
    let mut layout = Layout::default();
    let _ = layout.apply(Action::SplitBelow, view(), follow());
    let above = layout.focused_row().unwrap().columns[0].panes[0];
    let focused = layout.focused_pane_id().unwrap();
    let _ = layout.apply(Action::ClosePane(focused), view(), follow());
    assert_eq!(layout.focus.pane, 0);
    assert_eq!(layout.focused_pane_id(), Some(above));
}

#[test]
fn close_unknown_pane_is_noop() {
    let mut layout = Layout::default();
    let before = layout.clone();
    let _ = layout.apply(Action::ClosePane(9999), view(), follow());
    assert_eq!(layout, before);
}

#[test]
fn close_last_pane_resets_to_default() {
    let mut layout = Layout::new(1);
    let pid = layout.focused_pane_id().unwrap();
    let _ = layout.apply(Action::ClosePane(pid), view(), follow());
    assert!(!layout.rows.is_empty());
    assert!(layout.focused_pane_id().is_some());
}

fn layout_with_widths(widths: &[Width]) -> Layout {
    let mut layout = Layout::new(1);
    if let Some(row) = layout.row_mut(layout.focus.row) {
        row.columns.clear();
    }
    let row = layout.focus.row;
    for w in widths {
        let pane = layout.alloc_pane();
        layout.add_column(row, *w, vec![pane]);
    }
    layout
}

#[test]
fn four_quarters_tile_the_viewport_exactly() {
    let q = Width::Preset(Preset::Quarter);
    let layout = layout_with_widths(&[q, q, q, q]);
    for cols in [341u16, 342, 343, 344, 80, 81, 82, 83, 120] {
        let ranges = layout.column_x_ranges(layout.focus.row, cols).unwrap();
        assert_eq!(ranges.first().unwrap().0, 0);
        assert_eq!(
            ranges.last().unwrap().1,
            cols as u32,
            "4x quarter must end exactly at the right edge for cols={cols}"
        );
        for w in ranges.windows(2) {
            assert_eq!(w[0].1, w[1].0, "gap/overlap at cols={cols}");
        }
        for (s, e) in &ranges {
            let w = (e - s) as i32;
            let ideal = cols as f64 / 4.0;
            assert!(
                (w as f64 - ideal).abs() <= 1.0,
                "column width {w} deviates >1 from ideal {ideal} at cols={cols}"
            );
        }
    }
}

#[test]
fn focusing_rightmost_of_exact_fit_strip_never_scrolls() {
    let q = Width::Preset(Preset::Quarter);
    for cols in [80u16, 81, 82, 83, 120, 341, 342, 343, 344] {
        let mut layout = layout_with_widths(&[q, q, q, q]);
        let vp = Viewport::new(cols);
        for _ in 0..3 {
            let scroll = layout.apply(Action::FocusRight, vp, follow()).unwrap();
            assert_eq!(scroll, 0, "over-scrolled at cols={cols}");
        }
    }
}

#[test]
fn overflowing_strip_scroll_clamps_to_last_column_edge() {
    let q = Width::Preset(Preset::Quarter);
    let mut layout = layout_with_widths(&[q, q, q, q, q, q]);
    let vp = Viewport::new(120);
    let mut scroll = 0;
    for _ in 0..5 {
        scroll = layout.apply(Action::FocusRight, vp, follow()).unwrap();
    }
    let ranges = layout.column_x_ranges(layout.focus.row, vp.cols).unwrap();
    let total = ranges.last().unwrap().1 as i32;
    assert_eq!(scroll, total - vp.cols as i32, "scroll stops at strip edge");
}

#[test]
fn clamp_scrolls_snaps_back_after_viewport_widens() {
    let q = Width::Preset(Preset::Quarter);
    let mut layout = layout_with_widths(&[q, q, q, q, q, q]);
    let narrow = Viewport::new(80);
    for _ in 0..5 {
        let _ = layout.apply(Action::FocusRight, narrow, follow());
    }
    assert!(layout.row(layout.focus.row).unwrap().scroll_x > 0);
    let wide = Viewport::new(300);
    layout.clamp_scrolls(wide);
    let scroll = layout.row(layout.focus.row).unwrap().scroll_x;
    assert!(
        scroll <= layout.max_scroll(wide),
        "stale scroll not clamped"
    );
    let ranges = layout.column_x_ranges(layout.focus.row, wide.cols).unwrap();
    let total = ranges.last().unwrap().1 as i32;
    assert!(
        scroll + (wide.cols as i32) <= total || scroll == 0,
        "viewport extends past strip: background revealed"
    );
}

fn preset_width() -> impl Strategy<Value = Width> {
    prop_oneof![
        Just(Width::Preset(Preset::Quarter)),
        Just(Width::Preset(Preset::Third)),
        Just(Width::Preset(Preset::Half)),
    ]
}

fn mixed_width() -> impl Strategy<Value = Width> {
    prop_oneof![
        Just(Width::Preset(Preset::Full)),
        Just(Width::Preset(Preset::ThreeQuarters)),
        Just(Width::Preset(Preset::TwoThirds)),
        Just(Width::Preset(Preset::Half)),
        Just(Width::Preset(Preset::Third)),
        Just(Width::Preset(Preset::Quarter)),
        (1u16..200).prop_map(Width::Cells),
    ]
}

proptest! {
    #[test]
    fn column_ranges_tile_without_drift(
        widths in prop::collection::vec(preset_width(), 1..8),
        cols in 20u16..500,
    ) {
        let layout = layout_with_widths(&widths);
        let ranges = layout.column_x_ranges(layout.focus.row, cols).unwrap();
        prop_assert_eq!(ranges[0].0, 0);
        for w in ranges.windows(2) {
            prop_assert_eq!(w[0].1, w[1].0);
        }
        let mut exact12 = 0u64;
        for (i, (_, e)) in ranges.iter().enumerate() {
            exact12 += widths[i].twelfths(cols);
            let ideal = exact12 as f64 / 12.0;
            prop_assert!(
                ((*e as f64) - ideal).abs() <= 1.0,
                "boundary {} drifted from ideal {} (cols={})", e, ideal, cols
            );
        }
        let total12: u64 = widths.iter().map(|w| w.twelfths(cols)).sum();
        if total12 <= (cols as u64) * 12 {
            prop_assert!(
                ranges.last().unwrap().1 <= cols as u32,
                "strip overflows viewport: {:?} cols={}", ranges, cols
            );
        }
    }
}

#[test]
fn focus_down_past_last_strip_creates_one_and_up_reclaims_it() {
    let mut layout = Layout::new(1);
    assert_eq!(layout.rows.len(), 1);
    let first = layout.focus.row;
    let _ = layout.apply(Action::FocusDown, view(), follow());
    assert_eq!(layout.rows.len(), 2, "empty strip created below");
    let new_row = layout.focus.row;
    assert_ne!(new_row, first);
    assert!(layout.row_is_empty(new_row));
    let _ = layout.apply(Action::FocusDown, view(), follow());
    assert_eq!(layout.rows.len(), 2);
    assert_eq!(layout.focus.row, new_row);
    let _ = layout.apply(Action::FocusUp, view(), follow());
    assert_eq!(layout.focus.row, first);
    assert_eq!(layout.rows.len(), 1, "empty strip reclaimed on leave");
}

#[test]
fn spawning_into_a_new_strip_keeps_it() {
    let mut layout = Layout::new(1);
    let first = layout.focus.row;
    let _ = layout.apply(Action::FocusDown, view(), follow());
    let _ = layout.apply(Action::NewColumn, view(), follow());
    assert_eq!(layout.focused_row().unwrap().columns.len(), 1);
    let _ = layout.apply(Action::FocusUp, view(), follow());
    assert_eq!(layout.focus.row, first);
    assert_eq!(layout.rows.len(), 2, "populated strip survives");
}

#[test]
fn killing_the_last_pane_of_a_strip_shifts_focus_up() {
    let mut layout = Layout::new(1);
    let first = layout.focus.row;
    let _ = layout.apply(Action::FocusDown, view(), follow());
    let _ = layout.apply(Action::NewColumn, view(), follow());
    let strip = layout.focus.row;
    let _ = layout.apply(Action::KillPane, view(), follow());
    assert_eq!(layout.rows.len(), 1);
    assert_eq!(layout.focus.row, first);
    assert!(!layout.rows.iter().any(|r| r.id == strip));
    assert!(!layout.row_is_empty(layout.focus.row));
}

#[test]
fn killing_the_last_pane_of_the_first_strip_shifts_focus_down() {
    let mut layout = Layout::new(1);
    let first = layout.focus.row;
    let _ = layout.apply(Action::FocusDown, view(), follow());
    let _ = layout.apply(Action::NewColumn, view(), follow());
    let second = layout.focus.row;
    let _ = layout.apply(Action::FocusUp, view(), follow());
    assert_eq!(layout.focus.row, first);
    let _ = layout.apply(Action::KillPane, view(), follow());
    assert_eq!(layout.focus.row, second);
    assert_eq!(layout.rows.len(), 1);
}

#[test]
fn move_pane_down_carries_it_to_a_new_strip() {
    let mut layout = Layout::new(2);
    let pid = layout.focused_pane_id().unwrap();
    let _ = layout.apply(Action::MovePaneDown, view(), follow());
    assert_eq!(layout.rows.len(), 2);
    assert_eq!(
        layout.focused_pane_id(),
        Some(pid),
        "pane travels with focus"
    );
    assert_eq!(layout.focused_row().unwrap().columns.len(), 1);
    assert_eq!(layout.rows[0].columns.len(), 1);
    let _ = layout.apply(Action::MovePaneUp, view(), follow());
    assert_eq!(layout.rows.len(), 1);
    assert_eq!(layout.focused_pane_id(), Some(pid));
    assert_eq!(layout.rows[0].columns.len(), 2);
}

#[test]
fn moving_a_lone_pane_off_its_strip_is_a_noop() {
    let mut layout = Layout::new(1);
    let before = layout.clone();
    let _ = layout.apply(Action::MovePaneDown, view(), follow());
    assert_eq!(layout, before, "a lone pane has nowhere new to go");
}

fn assert_scrolls_on_stops(layout: &Layout, vp: Viewport, ctx: &str) {
    for row in &layout.rows {
        let stops = scroll_stops(layout, row.id, vp.cols);
        assert!(
            stops.contains(&row.scroll_x),
            "{ctx}: scroll_x={} not on a stop {:?} (row {})",
            row.scroll_x,
            stops,
            row.id
        );
    }
}

proptest! {
    #[test]
    fn scroll_is_always_quantized(actions in random_actions()) {
        let mut layout = Layout::default();
        seed_columns(&mut layout, 6);
        assert_scrolls_on_stops(&layout, view(), "seed");
        for a in actions {
            let _ = layout.apply(a, view(), follow());
            assert_scrolls_on_stops(&layout, view(), &format!("after {a:?}"));
        }
    }

    #[test]
    fn scroll_is_quantized_for_mixed_widths(
        widths in prop::collection::vec(mixed_width(), 1..6),
        walks in 0..6usize,
        cols in 40u16..400,
    ) {
        let mut layout = layout_with_widths(&widths);
        let vp = Viewport::new(cols);
        for i in 0..walks {
            let action = if i % 2 == 0 { Action::FocusRight } else { Action::FocusLeft };
            let _ = layout.apply(action, vp, follow());
            assert_scrolls_on_stops(&layout, vp, &format!("mixed {widths:?} walk {i} cols {cols}"));
            if let Some((s, e)) = layout.focused_range(vp.cols) {
                let scroll = layout.focused_row().unwrap().scroll_x;
                if e - s <= cols as u32 {
                    prop_assert!(s as i32 >= scroll && e as i32 <= scroll + cols as i32,
                        "focused col {s}..{e} clipped at scroll {scroll} (cols={cols})");
                }
            }
        }
    }

    #[test]
    fn clamp_scrolls_lands_on_stops_after_resize(
        actions in random_actions(),
        cols in 20u16..500,
    ) {
        let mut layout = Layout::default();
        seed_columns(&mut layout, 6);
        for a in actions {
            let _ = layout.apply(a, view(), follow());
        }
        let vp = Viewport::new(cols);
        layout.clamp_scrolls(vp);
        assert_scrolls_on_stops(&layout, vp, &format!("after resize to {cols}"));
    }
}

#[test]
fn focus_scroll_states_paint_columns_at_identical_offsets() {
    let q = Width::Preset(Preset::Quarter);
    let mut layout = layout_with_widths(&[q, q, q, q, q, q, q, q]);
    let vp = Viewport::new(120);
    let starts: Vec<i32> = layout
        .column_x_ranges(layout.focus.row, vp.cols)
        .unwrap()
        .iter()
        .map(|(s, _)| *s as i32)
        .collect();
    let max_scroll = layout.max_scroll(vp);
    for _ in 0..7 {
        let scroll = layout.apply(Action::FocusRight, vp, follow()).unwrap();
        assert!(
            starts.contains(&scroll) || scroll == max_scroll,
            "focus walk produced off-boundary scroll {scroll}"
        );
        let (s, e) = layout.focused_range(vp.cols).unwrap();
        assert!(s as i32 >= scroll, "focused column clipped on the left");
        assert!(
            e as i32 <= scroll + vp.cols as i32,
            "focused column clipped on the right"
        );
    }
    for _ in 0..7 {
        let scroll = layout.apply(Action::FocusLeft, vp, follow()).unwrap();
        assert!(
            starts.contains(&scroll) || scroll == max_scroll,
            "reverse focus walk produced off-boundary scroll {scroll}"
        );
    }
}

#[test]
fn visible_ranges_are_identical_at_every_stop_for_uniform_columns() {
    let q = Width::Preset(Preset::Quarter);
    let layout = layout_with_widths(&[q, q, q, q, q, q, q, q]);
    for cols in [342u16, 341, 343, 82, 83, 121] {
        let vp = Viewport::new(cols);
        let row = layout.focus.row;
        let stops = scroll_stops(&layout, row, vp.cols);
        let mut grids: Vec<Vec<(i32, i32)>> = Vec::new();
        for stop in &stops {
            let vis = layout.visible_column_x_ranges(row, vp.cols, *stop).unwrap();
            let on: Vec<(i32, i32)> = vis
                .into_iter()
                .filter(|(s, e)| *e > 0 && *s < cols as i32)
                .collect();
            assert_eq!(on.first().unwrap().0, 0, "cols={cols} stop={stop}");
            for w in on.windows(2) {
                assert_eq!(w[0].1, w[1].0, "gap at cols={cols} stop={stop}");
            }
            assert_eq!(
                on.last().unwrap().1,
                cols as i32,
                "right edge uncovered at cols={cols} stop={stop}"
            );
            grids.push(on);
        }
        let shape = |g: &Vec<(i32, i32)>| -> Vec<i32> { g.iter().map(|(s, _)| *s).collect() };
        let first = shape(&grids[0]);
        for (i, g) in grids.iter().enumerate() {
            assert_eq!(
                shape(g),
                first,
                "grid shape changed at cols={cols} stop index {i}"
            );
        }
    }
}

#[test]
fn toggle_full_width_round_trips_to_quarter() {
    let mut layout = layout_with_widths(&[Width::Preset(Preset::Third), Width::DEFAULT]);
    let width = |l: &Layout| l.focused_row().unwrap().columns[l.focus.column].width;

    layout
        .apply(Action::ToggleFullWidth, view(), follow())
        .unwrap();
    assert_eq!(width(&layout), Width::Preset(Preset::Full));

    layout
        .apply(Action::ToggleFullWidth, view(), follow())
        .unwrap();
    assert_eq!(width(&layout), Width::Preset(Preset::Quarter));

    layout
        .apply(Action::ToggleFullWidth, view(), follow())
        .unwrap();
    assert_eq!(width(&layout), Width::Preset(Preset::Full));
}

#[test]
fn column_focus_persists_across_horizontal_movement() {
    let mut layout = Layout::default();
    let _ = layout.apply(Action::SplitBelow, view(), follow());
    let _ = layout.apply(Action::SplitBelow, view(), follow());
    assert_eq!(layout.focus.pane, 2);
    let deep = layout.focused_pane_id().unwrap();
    let _ = layout.apply(Action::FocusRight, view(), follow());
    assert_eq!(
        layout.focus.pane, 0,
        "shallow neighbor starts at its own top"
    );
    let _ = layout.apply(Action::FocusLeft, view(), follow());
    assert_eq!(layout.focus.pane, 2);
    assert_eq!(layout.focused_pane_id(), Some(deep));
}

#[test]
fn column_focus_persists_across_strips() {
    let mut layout = Layout::default();
    let _ = layout.apply(Action::SplitBelow, view(), follow());
    let deep = layout.focused_pane_id().unwrap();
    let _ = layout.apply(Action::FocusDown, view(), follow());
    let _ = layout.apply(Action::NewColumn, view(), follow());
    let _ = layout.apply(Action::FocusUp, view(), follow());
    assert_eq!(layout.focus.pane, 1);
    assert_eq!(layout.focused_pane_id(), Some(deep));
}

#[test]
fn column_focus_tracks_panes_removed_above_it() {
    let mut layout = Layout::default();
    let _ = layout.apply(Action::SplitBelow, view(), follow());
    let _ = layout.apply(Action::SplitBelow, view(), follow());
    let deep = layout.focused_pane_id().unwrap();
    let top = layout.focused_row().unwrap().columns[0].panes[0];
    let _ = layout.apply(Action::FocusRight, view(), follow());
    let _ = layout.apply(Action::ClosePane(top), view(), follow());
    let _ = layout.apply(Action::FocusLeft, view(), follow());
    assert_eq!(layout.focused_pane_id(), Some(deep));
}

#[test]
fn column_focus_clamps_when_the_stack_shrinks() {
    let mut layout = Layout::default();
    let _ = layout.apply(Action::SplitBelow, view(), follow());
    let bottom = layout.focused_pane_id().unwrap();
    let _ = layout.apply(Action::FocusRight, view(), follow());
    let _ = layout.apply(Action::ClosePane(bottom), view(), follow());
    let _ = layout.apply(Action::FocusLeft, view(), follow());
    assert_eq!(layout.focus.pane, 0);
    assert!(layout.focused_pane_id().is_some());
}

#[test]
fn focusing_right_from_a_full_pane_peeks_the_next_pane() {
    let mut layout = layout_with_widths(&[Width::Preset(Preset::Full), Width::DEFAULT]);
    let vp = Viewport::new(120);
    let scroll = layout.apply(Action::FocusRight, vp, follow()).unwrap();
    assert!(
        scroll > 0,
        "quarter pane is past the right edge; must scroll"
    );
    let (_s, e) = layout.focused_range(vp.cols).unwrap();
    assert!(
        e as i32 <= scroll + vp.cols as i32,
        "focused quarter not fully revealed"
    );
    let full_end = layout.column_x_ranges(layout.focus.row, vp.cols).unwrap()[0].1 as i32;
    assert!(
        full_end - scroll > vp.cols as i32 / 2,
        "full pane hurled off-screen (full_end={full_end}, scroll={scroll})"
    );
    assert_scrolls_on_stops(&layout, vp, "full->quarter focus right");
}

#[test]
fn cycle_width_scrolls_rightmost_column_into_view() {
    let mut layout = layout_with_widths(&[
        Width::Preset(Preset::Half),
        Width::Preset(Preset::Half),
        Width::Preset(Preset::Half),
    ]);
    layout.focus.column = 2;
    layout.apply(Action::FocusRight, view(), follow()).unwrap();
    layout.apply(Action::FocusLeft, view(), follow()).unwrap();

    for _ in 0..4 {
        layout.apply(Action::CycleWidth, view(), follow()).unwrap();
        let cols = view().cols;
        let ranges = layout.column_x_ranges(layout.focus.row, cols).unwrap();
        let (s, e) = ranges[layout.focus.column];
        let scroll = layout.focused_row().unwrap().scroll_x;
        assert!(
            (s as i32) >= scroll && (e as i32) <= scroll + cols as i32,
            "focused column {s}..{e} not fully visible at scroll {scroll}"
        );
    }
}

#[test]
fn new_columns_split_the_screen_progressively_until_four() {
    let mut l = Layout::progressive(1);
    let widths = |l: &Layout| -> Vec<Width> { l.rows[0].columns.iter().map(|c| c.width).collect() };
    assert_eq!(widths(&l), vec![Width::Preset(Preset::Full)]);
    for (n, p) in [(2, Preset::Half), (3, Preset::Third), (4, Preset::Quarter)] {
        l.apply(Action::NewColumn, view(), follow()).unwrap();
        assert_eq!(widths(&l), vec![Width::Preset(p); n]);
    }
    l.rows[0].columns[0].width = Width::Preset(Preset::Half);
    l.apply(Action::NewColumn, view(), follow()).unwrap();
    let w = widths(&l);
    assert_eq!(w.len(), 5);
    assert_eq!(w[0], Width::Preset(Preset::Half), "past four, widths are left alone");
}
