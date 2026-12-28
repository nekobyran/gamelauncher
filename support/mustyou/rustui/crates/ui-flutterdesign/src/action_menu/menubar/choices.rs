//! Material Plus UI 1.14.0 MPMenu checkbox and radio rows. The label and
//! command ID are ordinary menu entries. Stable menu and item IDs scope state.
//! Mark geometry follows internal/icons.dart. MIT notice in palette.rs.
use super::{AppActionMenuEntry, AppActionMenuEvent, AppMenubar, Duration, FADE, fade};
use ui_render::{BezPath, Color, Point, Rect, Scene};

#[derive(Clone, Debug)]
pub enum AppMenubarChoice {
    Checkbox {
        checked: bool,
        controlled: bool,
    },
    Radio {
        group: String,
        selected: bool,
        controlled: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct AppMenubarChange {
    pub item: String,
    pub group: Option<String>,
    pub checked: bool,
}

pub(super) struct Mark {
    pub(super) menu: usize,
    pub(super) row: usize,
    group: Option<String>,
    controlled: bool,
    close: bool,
    pub(super) checked: bool,
    from: f64,
    elapsed: Duration,
}

impl Mark {
    pub(super) fn sample(&self) -> (f64, f64) {
        let t = fade(
            (self.elapsed.as_secs_f64() / FADE.as_secs_f64()).min(1.),
            false,
        );
        let alpha = self.from + (f64::from(self.checked as u8) - self.from) * t;
        (
            alpha,
            if self.group.is_some() {
                alpha
            } else {
                0.6 + 0.4 * alpha
            },
        )
    }

    fn set(&mut self, checked: bool, reduced: bool) {
        if self.checked == checked {
            return;
        }
        self.from = self.sample().0;
        self.checked = checked;
        self.elapsed = if reduced { FADE } else { Duration::ZERO };
    }

    pub(super) fn advance(&mut self, dt: Duration, reduced: bool) {
        self.elapsed = if reduced {
            FADE
        } else {
            (self.elapsed + dt).min(FADE)
        };
    }

    pub(super) fn animating(&self) -> bool {
        self.elapsed < FADE
    }

    pub(super) fn draw(&self, scene: &mut Scene, slot: Rect, tint: Color) {
        let (alpha, scale) = self.sample();
        if alpha == 0. {
            return;
        }
        let c = slot.center();
        if alpha < 1. {
            scene.push_opacity((alpha * 255.).round() as f32 / 255.);
        }
        if self.group.is_some() {
            scene.fill_circle(c, 5. * scale, tint);
        } else {
            let unit = scale * slot.width() / 16.;
            let p = |x: f64, y: f64| Point::new(c.x + (x - 8.) * unit, c.y + (y - 8.) * unit);
            let mut check = BezPath::new();
            check.move_to(p(3.5, 8.5));
            check.line_to(p(6.5, 11.5));
            check.line_to(p(12.5, 5.5));
            scene.stroke_path_round(check, tint, 1.75 * unit);
        }
        if alpha < 1. {
            scene.pop_opacity();
        }
    }
}

impl AppMenubar {
    /// Attach to a root leaf by stable ID. All members of a radio group
    /// share one owner and one control mode. The default MP close policy is false.
    pub fn bind_choice(
        &mut self,
        title: &str,
        item: &str,
        choice: AppMenubarChoice,
        close_on_press: bool,
    ) -> bool {
        let Some(menu) = self.words.iter().position(|w| w.id == title) else {
            return false;
        };
        let Some(row) = self.words[menu]
            .entries
            .iter()
            .position(|e| matches!(e,AppActionMenuEntry::Item(i) if i.id==item))
        else {
            return false;
        };
        let (group, checked, controlled) = match choice {
            AppMenubarChoice::Checkbox {
                checked,
                controlled,
            } => (None, checked, controlled),
            AppMenubarChoice::Radio {
                group,
                selected,
                controlled,
            } => (Some(group), selected, controlled),
        };
        if group.is_some()
            && self.marks.iter().any(|m| {
                m.menu == menu && m.row != row && m.group == group && m.controlled != controlled
            })
        {
            return false;
        }
        self.marks.retain(|m| m.menu != menu || m.row != row);
        self.marks.push(Mark {
            menu,
            row,
            group,
            controlled,
            checked: false,
            close: close_on_press,
            from: 0.,
            elapsed: FADE,
        });
        self.set_checked(title, item, checked, true)
    }

    /// Supply an external value. This never emits another change notification.
    pub fn set_checked(&mut self, title: &str, item: &str, checked: bool, reduced: bool) -> bool {
        let Some(mark) = self.find_mark(title, item) else {
            return false;
        };
        let (menu, row, group) = (mark.menu, mark.row, mark.group.clone());
        for m in self.marks.iter_mut().filter(|m| m.menu == menu) {
            if m.row == row {
                m.set(checked, reduced);
            } else if checked && group.is_some() && m.group == group {
                m.set(false, reduced);
            }
        }
        true
    }

    fn find_mark(&self, title: &str, item: &str) -> Option<&Mark> {
        self.marks.iter().find(|m| {
            let word = &self.words[m.menu];
            word.id == title
                && matches!(&word.entries[m.row],AppActionMenuEntry::Item(i) if i.id==item)
        })
    }

    pub fn mark_frame(&self, title: &str, item: &str) -> Option<(f64, f64)> {
        self.find_mark(title, item).map(Mark::sample)
    }
    pub fn take_change(&mut self) -> Option<AppMenubarChange> {
        self.change.take()
    }

    // Outer None delegates ordinary entries to AppAdaptiveActionMenu.
    pub(super) fn activate_choice(
        &mut self,
        row: usize,
        reduced: bool,
    ) -> Option<Option<AppActionMenuEvent>> {
        let owner = self.owner?;
        let mark = self
            .marks
            .iter()
            .find(|m| m.menu == owner && m.row == row)?;
        let word = &self.words[owner];
        let AppActionMenuEntry::Item(leaf) = &word.entries[row] else {
            return None;
        };
        if !self.menu.is_open() || !leaf.enabled {
            return Some(None);
        }
        let (close, controlled) = (mark.close, mark.controlled);
        let event = if mark.group.is_some() && mark.checked {
            None
        } else {
            let change = AppMenubarChange {
                item: leaf.id.clone(),
                group: mark.group.clone(),
                checked: !mark.checked,
            };
            if !controlled {
                let title = word.id.clone();
                self.set_checked(&title, &change.item, change.checked, reduced);
            }
            let event = AppActionMenuEvent::Selected(change.item.clone());
            self.change = Some(change);
            Some(event)
        };
        if close {
            self.menu.close(reduced);
        }
        Some(event)
    }
}
