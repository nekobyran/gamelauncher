//! Material Plus table interactions on the shared fixed-height virtualizer.
use super::AppDataList;
use crate::motion::AppMotionTokens;
mod reorder;
mod resize;
use std::time::Duration;
use std::{cmp::Ordering, collections::HashSet};
use ui_core::{
    ButtonStyle, ColorRole, Command, Direction, KeyInput, Layout, View, Widget,
    model::HitTargetStyle,
};

#[derive(Debug, Clone)]
pub struct AppGridColumn {
    pub id: String,
    pub title: String,
    pub width: f32,
}

impl AppGridColumn {
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            width: 160.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct AppGridRow {
    pub id: String,
    pub cells: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum AppGridEvent {
    Sorted,
    Filtered,
    Selected(String, bool),
    Resized(String),
    Reordered { id: String, from: usize, to: usize },
}

/// The projection holds indices, never copies or sorts application rows in
/// place. Sort ties and an empty sort both preserve source order.
pub struct AppDataGrid {
    columns: Vec<AppGridColumn>,
    display: Vec<usize>,
    offsets: Vec<f32>,
    drag_state: Option<reorder::ColumnDrag>,
    resize: resize::ResizeState,
    elapsed: Duration,
    pub reorderable: bool,
    medium: bool,
    pub search_label: String,
    original: Vec<f32>,
    rows: Vec<AppGridRow>,
    folded: Vec<Vec<String>>,
    order: Vec<usize>,
    sort: Vec<(usize, bool)>,
    query: String,
    selected: HashSet<String>,
    pub rtl: bool,
}

fn natural(mut a: &str, mut b: &str) -> Ordering {
    while !a.is_empty() && !b.is_empty() {
        let digits = |s: &str| s.bytes().take_while(u8::is_ascii_digit).count();
        let (m, n) = (digits(a), digits(b));
        if m != 0 && n != 0 {
            let left = a[..m].trim_start_matches('0');
            let right = b[..n].trim_start_matches('0');
            let order = left.len().cmp(&right.len()).then_with(|| left.cmp(right));
            if order != Ordering::Equal {
                return order;
            }
            a = &a[m..];
            b = &b[n..];
        } else {
            let c = a.chars().next().unwrap();
            let d = b.chars().next().unwrap();
            if c != d {
                return c.cmp(&d);
            }
            a = &a[c.len_utf8()..];
            b = &b[d.len_utf8()..];
        }
    }
    a.len().cmp(&b.len())
}

impl AppDataGrid {
    const ROW: f32 = 40.0;
    const GRIP: f32 = 24.0;

    pub fn new(
        mut columns: Vec<AppGridColumn>,
        rows: Vec<AppGridRow>,
    ) -> Result<Self, &'static str> {
        let mut keys = HashSet::new();
        if columns.is_empty() || columns.iter().any(|c| !keys.insert(&c.id)) {
            return Err("expected unique grid columns");
        }
        keys.clear();
        if rows
            .iter()
            .any(|r| r.cells.len() != columns.len() || !keys.insert(&r.id))
        {
            return Err("expected unique, rectangular grid rows");
        }
        for column in &mut columns {
            column.width = column.width.max(48.0);
        }
        let folded = rows
            .iter()
            .map(|r| r.cells.iter().map(|c| c.to_lowercase()).collect())
            .collect();
        Ok(Self {
            display: (0..columns.len()).collect(),
            offsets: vec![0.; columns.len()],
            drag_state: None,
            resize: resize::ResizeState::default(),
            elapsed: AppMotionTokens::GRID_REFLOW_DURATION,
            reorderable: false,
            medium: false,
            search_label: "搜索".into(),
            original: columns.iter().map(|c| c.width).collect(),
            order: (0..rows.len()).collect(),
            rows,
            columns,
            folded,
            sort: Vec::new(),
            selected: HashSet::new(),
            query: String::new(),
            rtl: false,
        })
    }

    /// Material Plus medium spacing for FlutterDesign hosts. Compact callers
    /// keep the original fixed 40 dp rows and unpadded filter.
    pub fn with_material_spacing(mut self) -> Self {
        self.medium = true;
        self
    }

    fn row_height(&self) -> f32 {
        if self.medium { 52. } else { Self::ROW }
    }

    pub fn row(&self, position: usize) -> Option<&AppGridRow> {
        self.order.get(position).map(|i| &self.rows[*i])
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }
    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }
    pub fn selected(&self) -> &HashSet<String> {
        &self.selected
    }
    pub fn columns(&self) -> &[AppGridColumn] {
        &self.columns
    }

    /// Source indices in display order. Row cells always use source indices.
    pub fn column_order(&self) -> &[usize] {
        &self.display
    }

    fn positions(&self) -> Vec<f32> {
        let mut result = vec![0.; self.columns.len()];
        let mut x = 0.;
        for &col in &self.display {
            result[col] = x;
            x += self.columns[col].width;
        }
        result
    }

    fn offset(&self, col: usize) -> f32 {
        self.offset64(col) as f32
    }

    fn offset64(&self, col: usize) -> f64 {
        if let Some(drag) = &self.drag_state {
            return drag.offsets[col].into();
        }
        if self.elapsed >= AppMotionTokens::GRID_REFLOW_DURATION {
            return 0.;
        }
        let t = self.elapsed.as_secs_f64() / AppMotionTokens::GRID_REFLOW_DURATION.as_secs_f64();
        let progress = AppMotionTokens::DEFAULT_SPATIAL_CURVE.transform(t);
        let sign = if self.rtl { -1. } else { 1. };
        // Keep spring interpolation in double precision until the layout boundary.
        sign * f64::from(self.offsets[col]) * (1. - progress)
    }

    pub fn move_column(&mut self, id: &str, to: usize) -> Option<AppGridEvent> {
        let from = self
            .display
            .iter()
            .position(|&i| self.columns[i].id == id)?;
        if from == to || to >= self.display.len() {
            return None;
        }
        let before = self.positions();
        let col = self.display.remove(from);
        self.display.insert(to, col);
        let sign = if self.rtl { -1. } else { 1. };
        self.offsets = self
            .positions()
            .iter()
            .enumerate()
            .map(|(i, x)| before[i] - x + self.offset(i) * sign)
            .collect();
        self.elapsed = Duration::ZERO;
        self.drag_state = None;
        Some(AppGridEvent::Reordered {
            id: id.into(),
            from,
            to,
        })
    }

    pub fn advance(&mut self, elapsed: Duration, reduced: bool) -> bool {
        let end = AppMotionTokens::GRID_REFLOW_DURATION;
        if self.elapsed >= end {
            return false;
        }
        self.elapsed = if reduced {
            end
        } else {
            (self.elapsed + elapsed).min(end)
        };
        true
    }

    fn project(&mut self) {
        let query = self.query.trim().to_lowercase();
        self.order.clear();
        self.order.extend((0..self.rows.len()).filter(|&i| {
            query.is_empty() || self.folded[i].iter().any(|cell| cell.contains(&query))
        }));
        if self.sort.is_empty() {
            return;
        }
        self.order.sort_by(|&a, &b| {
            for &(col, descending) in &self.sort {
                let x = &self.folded[a][col];
                let y = &self.folded[b][col];
                let order = if x.is_empty() || y.is_empty() {
                    x.is_empty().cmp(&y.is_empty())
                } else if descending {
                    natural(y, x)
                } else {
                    natural(x, y)
                };
                if order != Ordering::Equal {
                    return order;
                }
            }
            Ordering::Equal
        });
    }

    fn cycle(&mut self, col: usize, additive: bool) {
        let old = self.sort.iter().position(|(i, _)| *i == col);
        let next = match old {
            None => Some(false),
            Some(at) if !self.sort[at].1 => Some(true),
            Some(_) => None,
        };
        if !additive {
            self.sort.clear();
        }
        match (old.filter(|_| additive), next) {
            (Some(at), Some(desc)) => self.sort[at].1 = desc,
            (Some(at), None) => {
                self.sort.remove(at);
            }
            (None, Some(desc)) => self.sort.push((col, desc)),
            (None, None) => {}
        }
        self.project();
    }

    pub fn event(&mut self, base: &str, command: &Command, shift: bool) -> Option<AppGridEvent> {
        match command {
            Command::ChangeText { key, value } if key.strip_prefix(base) == Some(".search") => {
                self.query.clone_from(value);
                self.project();
                Some(AppGridEvent::Filtered)
            }
            Command::Click { key } => {
                let suffix = key.strip_prefix(base)?;
                if self.reorderable {
                    for (prefix, delta) in [(".prev.", -1), (".next.", 1)] {
                        if let Some(id) = suffix.strip_prefix(prefix) {
                            let pos = self
                                .display
                                .iter()
                                .position(|&i| self.columns[i].id == id)?;
                            return self.move_column(id, pos.checked_add_signed(delta)?);
                        }
                    }
                }
                if let Some(id) = suffix.strip_prefix(".sort.") {
                    let col = self.columns.iter().position(|c| c.id == id)?;
                    self.cycle(col, shift);
                    return Some(AppGridEvent::Sorted);
                }
                let id = suffix.strip_prefix(".row.")?;
                if !self.order.iter().any(|i| self.rows[*i].id == id) {
                    return None;
                }
                let selected = !self.selected.remove(id);
                if selected {
                    self.selected.insert(id.to_owned());
                }
                Some(AppGridEvent::Selected(id.to_owned(), selected))
            }
            _ => None,
        }
    }

    /// Supply physical horizontal pointer movement relative to the last drag sample.
    pub fn drag(&mut self, id: &str, dx: f32) -> Option<AppGridEvent> {
        let col = self.columns.iter_mut().find(|c| c.id == id)?;
        col.width = (col.width + if self.rtl { -dx } else { dx }).max(48.0);
        Some(AppGridEvent::Resized(id.to_owned()))
    }

    pub fn resize_key(&mut self, id: &str, key: KeyInput, shift: bool) -> Option<AppGridEvent> {
        let amount = if shift { 32.0 } else { 8.0 };
        match key {
            KeyInput::Home => {
                let i = self.columns.iter().position(|c| c.id == id)?;
                self.columns[i].width = self.original[i];
                Some(AppGridEvent::Resized(id.to_owned()))
            }
            KeyInput::Left => self.drag(id, -amount),
            KeyInput::Right => self.drag(id, amount),
            _ => None,
        }
    }

    pub fn row_key(&self, base: &str, current: &str, key: KeyInput) -> Option<(String, f64)> {
        let index = self
            .order
            .iter()
            .position(|i| self.rows[*i].id == current)?;
        let next = match key {
            KeyInput::Home => 0,
            KeyInput::End => self.len() - 1,
            KeyInput::Up => index.checked_sub(1)?,
            KeyInput::Down => index + 1,
            _ => return None,
        };
        Some((
            format!("{base}.row.{}", self.row(next)?.id),
            next as f64 * f64::from(self.row_height()),
        ))
    }

    /// Header and rows share one width vector. The host owns the horizontal
    /// viewport; the list owns vertical scrolling and only builds visible rows.
    pub fn view(&self, base: &str, height: f32, scroll: f64) -> View {
        let width = self.columns.iter().map(|c| c.width).sum::<f32>();
        let row_h = self.row_height();
        let (pad, moves_h, search_h, header_h, border) = if self.medium {
            (16., 48., 88., 56., 1.)
        } else {
            (0., Self::ROW, Self::ROW, Self::ROW, 0.)
        };
        let sized = |width| Layout {
            width: Some(width),
            height: Some(moves_h),
            ..Default::default()
        };
        let mut search = View::new(
            format!("{base}.search"),
            Widget::Input {
                label: self.search_label.clone(),
                value: self.query.clone(),
                hint: if self.medium {
                    String::new()
                } else {
                    "筛选表格".into()
                },
                multiline: false,
            },
        )
        .with_layout(Layout {
            height: Some(search_h - 2. * pad),
            ..sized((width - 2. * pad).max(0.))
        });
        if self.medium {
            search = search.with_input_prefix_icon(ui_core::MaterialIcon::Search);
        }
        let mut header = Vec::new();
        let mut controls = Vec::new();
        // A large negative translation rounded separately can erase precision
        // near the start edge. Resolve the shared column origin only once.
        let origins = self
            .positions()
            .into_iter()
            .enumerate()
            .map(|(col, left)| {
                let x = if self.rtl {
                    width - left - self.columns[col].width
                } else {
                    left
                };
                f64::from(x) + self.offset64(col)
            })
            .collect::<Vec<_>>();
        let slot = |col: usize, inset: f32, w: f32, h: f32| {
            let local = if self.rtl {
                self.columns[col].width - inset - w
            } else {
                inset
            };
            Layout {
                absolute: Some(ui_core::AbsolutePosition {
                    left: (origins[col] + f64::from(local)) as f32 + border,
                    top: 0.,
                }),
                height: Some(h),
                ..sized(w)
            }
        };
        for (pos, &i) in self.display.iter().enumerate() {
            let c = &self.columns[i];
            let dx = self.offset(i);
            if self.reorderable {
                let mut tile = Vec::with_capacity(3);
                let prev = if self.rtl { "→" } else { "←" };
                let next = if self.rtl { "←" } else { "→" };
                let action_width = (c.width / 3.).min(40.);
                for (key, arrow, action, disabled) in [
                    ("prev", prev, "前移", pos == 0),
                    ("next", next, "后移", pos + 1 == self.display.len()),
                ] {
                    let id = format!("{base}.{key}.{}", c.id);
                    let name = format!("{action}{}列", c.title);
                    let button = if self.medium {
                        let icon = if (key == "prev") != self.rtl {
                            ui_core::MaterialIcon::ArrowBackIosNew
                        } else {
                            ui_core::MaterialIcon::ArrowForwardIos
                        };
                        let glyph = View::new(
                            format!("{id}.icon"),
                            Widget::Icon {
                                icon,
                                size: 16.,
                                color: if disabled {
                                    ColorRole::OnSurface
                                } else {
                                    ColorRole::OnSurfaceVariant
                                },
                            },
                        )
                        .with_layout(sized(action_width))
                        .with_semantics_excluded();
                        View::new(id, Widget::HitTarget { label: name })
                            .with_hit_target_style(HitTargetStyle::new(
                                ColorRole::OnSurface,
                                20.,
                                0.08,
                                0.1,
                                0.1,
                            ))
                            .with_children([glyph])
                    } else {
                        View::button(id, arrow, ButtonStyle::Text).with_semantic_value(name)
                    };
                    tile.push(button.disabled(disabled).with_layout(sized(action_width)));
                    if key == "prev" {
                        let dragging = self
                            .drag_state
                            .as_ref()
                            .is_some_and(|drag| drag.source == i);
                        let room = c.width - 2. * action_width;
                        let gap = |side| {
                            View::group(format!("{base}.grip_space.{side}.{}", c.id), [])
                                .with_layout(Layout {
                                    grow: 1.,
                                    width: Some(0.),
                                    ..Default::default()
                                })
                        };
                        tile.push(
                            View::new(
                                format!("{base}.grip.{}", c.id),
                                Widget::HitTarget {
                                    label: format!("拖动{}列", c.title),
                                },
                            )
                            .with_hit_target_style(HitTargetStyle::new(
                                ColorRole::OnSurface,
                                4.,
                                0.08,
                                0.1,
                                0.1,
                            ))
                            .with_semantic_selected(dragging)
                            .with_layout(Layout {
                                direction: Direction::Row,
                                ..sized(room)
                            })
                            .with_children([
                                gap(0),
                                View::text(format!("{base}.grip_title.{}", c.id), &c.title, 14.)
                                    // SkParagraph's centered alignment replaces the leading
                                    // half tracking shift applied to a start-aligned line.
                                    .with_translation(-0.25 / 2., 0.)
                                    .with_text_format(ui_core::TextFormat {
                                        line_height: Some(20. / 14.),
                                        letter_spacing: 0.25,
                                        platform_even_leading: true,
                                        overflow: ui_core::TextOverflow::Ellipsis,
                                        ..Default::default()
                                    })
                                    .with_layout(Layout {
                                        height: Some(20.),
                                        max_width: Some(room),
                                        ..Default::default()
                                    })
                                    .with_semantics_excluded(),
                                gap(1),
                            ]),
                        );
                    }
                }
                let key = format!("{base}.tile.{}", c.id);
                let tile = if self.medium {
                    View::new(
                        key,
                        Widget::Surface {
                            color: ColorRole::SurfaceContainerLow,
                            radius: 0.,
                        },
                    )
                    .with_children(tile)
                } else {
                    View::group(key, tile)
                };
                controls.push(
                    tile.with_layout(Layout {
                        direction: Direction::Row,
                        rtl: self.rtl,
                        ..sized(c.width)
                    })
                    .with_translation(dx, 0.),
                );
            }
            let label = match self.sort.iter().enumerate().find(|(_, (j, _))| *j == i) {
                Some((pos, (_, desc))) => {
                    format!("{} {}{}", c.title, if *desc { "↓" } else { "↑" }, pos + 1)
                }
                None => c.title.clone(),
            };
            let key = format!("{base}.sort.{}", c.id);
            let sort = if self.medium {
                let text = View::text(format!("{key}.title"), &label, 14.)
                    .with_text_format(ui_core::TextFormat {
                        color_blend: Some((ColorRole::OnSurfaceVariant, 1.)),
                        weight: 500.,
                        line_height: Some(20. / 14.),
                        letter_spacing: 0.1,
                        platform_even_leading: true,
                        overflow: ui_core::TextOverflow::Ellipsis,
                        ..Default::default()
                    })
                    .with_layout(Layout {
                        absolute: Some(ui_core::AbsolutePosition {
                            left: pad,
                            top: (header_h - 20.) / 2.,
                        }),
                        width: Some((c.width - Self::GRIP - pad).max(0.)),
                        height: Some(20.),
                        ..Default::default()
                    })
                    .with_semantics_excluded();
                View::new(key, Widget::HitTarget { label })
                    .with_hit_target_style(HitTargetStyle::new(
                        ColorRole::OnSurface,
                        4.,
                        0.08,
                        0.10,
                        0.10,
                    ))
                    .with_children([text])
            } else {
                View::button(key, label, ButtonStyle::Text)
            };
            header.push(sort.with_layout(slot(i, 0., c.width - Self::GRIP, header_h)));
            let resize_key = format!("{base}.resize.{}", c.id);
            let resize = if self.medium {
                let rule = View::new(
                    format!("{resize_key}.rule"),
                    Widget::Surface {
                        color: ColorRole::Outline,
                        radius: 0.,
                    },
                )
                .with_layout(Layout {
                    absolute: Some(ui_core::AbsolutePosition {
                        left: if self.rtl { 21.5 } else { 1.5 },
                        top: 16.,
                    }),
                    width: Some(1.),
                    height: Some(24.),
                    ..Default::default()
                })
                .with_semantics_excluded();
                View::new(
                    resize_key,
                    Widget::HitTarget {
                        label: format!("调整{}列宽", c.title),
                    },
                )
                .with_hit_target_style(HitTargetStyle::new(
                    ColorRole::OnSurface,
                    0.,
                    0.08,
                    0.1,
                    0.1,
                ))
                .with_children([rule])
            } else {
                View::button(resize_key, "↔", ButtonStyle::Text)
            };
            header.push(
                resize
                    .with_semantic_value(format!("{} 列宽 {}", c.title, c.width))
                    .with_layout(slot(i, c.width - Self::GRIP, Self::GRIP, header_h)),
            );
        }
        let line = Layout {
            direction: Direction::Row,
            rtl: self.rtl,
            ..sized(width)
        };
        let sheet_width = width + 2. * border;
        let band = |key: &str, role, h, items: Vec<View>| {
            let key = format!("{base}.{key}");
            let group = if self.medium {
                View::new(
                    key,
                    Widget::Surface {
                        color: role,
                        radius: 0.,
                    },
                )
                .with_children(items)
            } else {
                View::group(key, items)
            };
            group.with_layout(Layout {
                height: Some(h),
                ..line.clone()
            })
        };
        let mut header = band("header", ColorRole::SurfaceContainer, header_h, header);
        header.layout.width = Some(sheet_width);
        let mut children = Vec::new();
        if self.reorderable {
            children.push(
                band("moves", ColorRole::Surface, moves_h, controls).with_translation(border, 0.),
            );
        }
        if self.medium {
            children.push(
                View::group(format!("{base}.top_inset"), []).with_layout(Layout {
                    height: Some(border),
                    ..sized(sheet_width)
                }),
            );
            children.push(
                View::group(
                    format!("{base}.filter"),
                    [search.with_translation(border, 0.)],
                )
                .with_clip_radii(ui_core::CornerRadii {
                    top_left: 11.,
                    top_right: 11.,
                    bottom_left: 0.,
                    bottom_right: 0.,
                })
                .with_layout(Layout {
                    height: Some(search_h),
                    padding: pad,
                    ..sized(sheet_width)
                }),
            );
        } else {
            children.insert(0, search);
        }
        children.push(header);
        let reserved = search_h + header_h + border + if self.reorderable { moves_h } else { 0. };
        let viewport = (height - reserved - border).max(0.);
        let body = AppDataList::new(f64::from(row_h), 2)
            .view_sized(
                &format!("{base}.body"),
                self.len(),
                scroll,
                f64::from(viewport),
                f64::from(sheet_width),
                |i| {
                    let row = &self.rows[self.order[i]];
                    let selected = self.selected.contains(&row.id);
                    let key = format!("{base}.row.{}", row.id);
                    let cells = self.display.iter().map(|&col| {
                        let c = &self.columns[col];
                        let value = &row.cells[col];
                        let mut layout = slot(col, pad, c.width - 2. * pad, row_h - 2. * pad);
                        let mut text =
                            View::text(format!("{base}.cell.{col}.{}", row.id), value, 14.);
                        if self.medium {
                            layout.absolute.as_mut().unwrap().top = pad;
                            text = text.with_text_format(ui_core::TextFormat {
                                line_height: Some(20. / 14.),
                                letter_spacing: 0.25,
                                platform_even_leading: true,
                                overflow: ui_core::TextOverflow::Ellipsis,
                                ..Default::default()
                            });
                        }
                        text.with_layout(layout)
                            .with_hard_clip_rect()
                            .with_semantics_excluded()
                    });
                    let label = self
                        .display
                        .iter()
                        .map(|&col| format!("{} {}", self.columns[col].title, row.cells[col]))
                        .collect::<Vec<_>>()
                        .join("，");
                    let content = View::new(
                        format!("{base}.content.{}", row.id),
                        Widget::Surface {
                            color: if selected {
                                ColorRole::SecondaryContainer
                            } else {
                                ColorRole::Surface
                            },
                            radius: 0.0,
                        },
                    )
                    .with_layout(Layout {
                        height: Some(row_h),
                        width: Some(sheet_width),
                        ..line.clone()
                    })
                    .with_children(cells.chain(self.medium.then(|| {
                        View::new(
                            format!("{base}.rule.{}", row.id),
                            Widget::Surface {
                                color: ColorRole::OutlineVariant,
                                radius: 0.,
                            },
                        )
                        .with_layout(Layout {
                            absolute: Some(ui_core::AbsolutePosition { left: 0., top: 0. }),
                            height: Some(1.),
                            ..sized(sheet_width)
                        })
                        .with_semantics_excluded()
                    })));
                    View::new(key, Widget::HitTarget { label })
                        .with_hit_target_style(HitTargetStyle::new(
                            ColorRole::OnSurface,
                            0.0,
                            0.08,
                            0.10,
                            0.10,
                        ))
                        .with_semantic_selected(selected)
                        .with_children([content])
                },
            )
            .with_layout(Layout {
                width: Some(sheet_width),
                height: Some(viewport),
                ..Default::default()
            });
        children.push(body);
        if self.medium {
            let top = if self.reorderable { moves_h } else { 0. };
            let bottom = (reserved + row_h * self.len() as f32 + border).min(height);
            children.push(
                View::new(
                    format!("{base}.outline"),
                    Widget::Surface {
                        color: ColorRole::Surface,
                        radius: 12.,
                    },
                )
                .with_surface_alpha(0.)
                .with_surface_border(ColorRole::OutlineVariant, 1., 1.)
                .with_input_excluded()
                .with_semantics_excluded()
                .with_layout(Layout {
                    absolute: Some(ui_core::AbsolutePosition { left: 0., top }),
                    width: Some(sheet_width),
                    height: Some((bottom - top).max(0.)),
                    ..Default::default()
                }),
            );
        }
        View::group(base, children)
            .with_layout(Layout {
                width: Some(sheet_width),
                height: Some(height),
                ..Default::default()
            })
            .with_hard_clip_rect()
    }
}
