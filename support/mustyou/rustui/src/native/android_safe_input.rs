/// Rebase cached content-local points while preserving their window positions.
/// The return value requests cancellation of any in-flight pointer gesture.
pub(crate) fn rebase<T>(
    old: (f64, f64),
    new: (f64, f64),
    cursor: &mut Option<(f32, f32)>,
    ime_tap: &mut Option<(f32, f32)>,
    touch: &mut Option<T>,
    mouse_down: &mut bool,
    mouse_cancelled: &mut bool,
) -> bool {
    if old == new {
        return false;
    }
    let dx = (old.0 - new.0) as f32;
    let dy = (old.1 - new.1) as f32;
    for point in [cursor, ime_tap].into_iter().flatten() {
        point.0 += dx;
        point.1 += dy;
    }
    let had_touch = touch.take().is_some();
    let had_mouse = std::mem::take(mouse_down);
    *mouse_cancelled |= had_mouse;
    had_touch || had_mouse
}

#[cfg(test)]
mod tests {
    use super::rebase;

    #[test]
    fn origin_change_preserves_window_points_and_cancels_only_active_gestures() {
        let mut cursor = Some((100.0, 50.0));
        let mut ime_tap = Some((75.0, 55.0));
        let mut touch = Some(7_u64);
        let mut mouse_down = true;
        let mut mouse_cancelled = false;
        assert!(!rebase(
            (0.0, 24.0),
            (0.0, 24.0),
            &mut cursor,
            &mut ime_tap,
            &mut touch,
            &mut mouse_down,
            &mut mouse_cancelled
        ));
        assert_eq!((touch, mouse_down, mouse_cancelled), (Some(7), true, false));
        assert!(rebase(
            (0.0, 24.0),
            (12.0, 0.0),
            &mut cursor,
            &mut ime_tap,
            &mut touch,
            &mut mouse_down,
            &mut mouse_cancelled
        ));
        assert_eq!(cursor, Some((88.0, 74.0)));
        assert_eq!(ime_tap, Some((63.0, 79.0)));
        assert_eq!((touch, mouse_down, mouse_cancelled), (None, false, true));
        assert!(!rebase(
            (12.0, 0.0),
            (0.0, 24.0),
            &mut cursor,
            &mut ime_tap,
            &mut touch,
            &mut mouse_down,
            &mut mouse_cancelled
        ));
        assert_eq!((cursor, ime_tap), (Some((100.0, 50.0)), Some((75.0, 55.0))));
    }
}
