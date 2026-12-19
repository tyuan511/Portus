use super::{
    active_after_close, active_after_close_right, active_after_move, reorder_destination,
    resolve_new_local_tab_cwd,
};

#[test]
fn closing_tabs_preserves_the_active_session_or_selects_a_neighbor() {
    assert_eq!(active_after_close(2, 0, 3), 1);
    assert_eq!(active_after_close(1, 3, 3), 1);
    assert_eq!(active_after_close(1, 1, 3), 1);
    assert_eq!(active_after_close(3, 3, 3), 2);
    assert_eq!(active_after_close_right(0, 1), 0);
    assert_eq!(active_after_close_right(1, 1), 1);
    assert_eq!(active_after_close_right(3, 1), 1);
}

#[test]
fn reordering_tabs_computes_insertion_index_and_tracks_active_tab() {
    // [A, B, C, D]: drag A before C -> [B, A, C, D]
    assert_eq!(reorder_destination(0, 2, false), 1);
    // [A, B, C, D]: drag A after C -> [B, C, A, D]
    assert_eq!(reorder_destination(0, 2, true), 2);
    // [A, B, C, D]: drag C before A -> [C, A, B, D]
    assert_eq!(reorder_destination(2, 0, false), 0);
    // [A, B, C, D]: drag C after A -> [A, C, B, D]
    assert_eq!(reorder_destination(2, 0, true), 1);
    // No-op adjacent drops stay in place
    assert_eq!(reorder_destination(1, 0, true), 1);
    assert_eq!(reorder_destination(1, 2, false), 1);
    assert_eq!(reorder_destination(1, 1, false), 1);
    assert_eq!(reorder_destination(1, 1, true), 1);

    // Active tab index updates across all move directions
    assert_eq!(active_after_move(1, 1, 3), 3);
    assert_eq!(active_after_move(1, 0, 2), 0);
    assert_eq!(active_after_move(1, 0, 1), 0);
    assert_eq!(active_after_move(1, 3, 0), 2);
    assert_eq!(active_after_move(1, 3, 1), 2);
    assert_eq!(active_after_move(1, 3, 2), 1);
}

#[test]
fn new_local_tab_cwd_prefers_active_then_last_selected_local_dir() {
    let dir_a = tempfile::tempdir().unwrap();
    let dir_b = tempfile::tempdir().unwrap();
    let dir_a_str = dir_a.path().to_str().unwrap();

    assert_eq!(
        resolve_new_local_tab_cwd(Some(dir_a_str), Some(dir_b.path())),
        Some(dir_a.path().to_path_buf())
    );
    assert_eq!(
        resolve_new_local_tab_cwd(None, Some(dir_b.path())),
        Some(dir_b.path().to_path_buf())
    );

    let missing_dir = dir_a.path().join("removed");
    let missing_str = missing_dir.to_str().unwrap();
    assert_eq!(
        resolve_new_local_tab_cwd(Some(missing_str), Some(dir_b.path())),
        Some(dir_b.path().to_path_buf())
    );
    assert_eq!(
        resolve_new_local_tab_cwd(Some(missing_str), Some(&missing_dir)),
        None
    );
    assert_eq!(resolve_new_local_tab_cwd(None, None), None);
}
