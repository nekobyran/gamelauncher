//! Calendar geometry for Material Plus 1.14.0. See main/docs/third-party/material-plus-ui-LICENSE.txt.
use super::*;

#[derive(Clone, Copy)]
struct Typography {
    size: f32,
    height: f32,
    tracking: f32,
    weight: f32,
}
impl Typography {
    fn body(size: FeedbackSize) -> Self {
        if matches!(size, FeedbackSize::Xs | FeedbackSize::Sm) {
            Self {
                size: 14.,
                height: 20.,
                tracking: 0.25,
                weight: 400.,
            }
        } else {
            Self {
                size: 16.,
                height: 24.,
                tracking: 0.5,
                weight: 400.,
            }
        }
    }
    const WEEK: Self = Self {
        size: 12.,
        height: 16.,
        tracking: 0.4,
        weight: 400.,
    };
    const LABEL: Self = Self {
        size: 14.,
        height: 20.,
        tracking: 0.1,
        weight: 500.,
    };
    fn width(self, font: &mut CpuRenderer, text: &str, scale: f32, rtl: bool) -> f32 {
        font.measure_styled_text_in_direction(
            text,
            TextStyle {
                size: self.size * scale,
                weight: self.weight,
                letter_spacing: self.tracking,
                line_height: Some(self.height / self.size),
            },
            None,
            if rtl {
                TextDirection::RightToLeft
            } else {
                TextDirection::LeftToRight
            },
        )
        .width
    }
}

fn at(mut view: View, left: f32, top: f32, width: f32, height: f32) -> View {
    view.layout.absolute = Some(AbsolutePosition { left, top });
    view.layout.width = Some(width);
    view.layout.height = Some(height);
    view
}

fn button(key: &str, label: String, ink: ColorRole, height: f32) -> View {
    View::new(key.to_owned(), Widget::HitTarget { label }).with_hit_target_style(
        HitTargetStyle::new(ink, height / 2., 0.08, 0.1, 0.1).with_keyboard_focus_only(),
    )
}

fn arrow(key: String, size: f32, color: ColorRole, right: bool) -> View {
    View::new(
        key,
        Widget::VectorIcon {
            icon: VectorIcon::CarouselChevron {
                right,
                disabled: false,
            },
            size,
            color,
            alpha: 255,
        },
    )
    .with_semantics_excluded()
    .with_input_excluded()
}

#[derive(Clone, Copy)]
struct Geometry {
    side: f32,
    step: f32,
    icon: f32,
    pad: f32,
    header: f32,
    width: f32,
    month: f32,
    year: f32,
    height: f32,
}

impl AppCalendar {
    fn geometry(&self, font: &mut CpuRenderer) -> Geometry {
        let i = self.size as usize;
        let side = [28., 32., 40., 44., 48.][i];
        let step: [f32; 5] = [32., 32., 40., 40., 56.];
        let step = step[i];
        let icon = [16., 16., 18., 18., 20.][i];
        let pad = if self.variant == AppCalendarVariant::Text {
            0.
        } else {
            [6., 8., 10., 12., 14.][i]
        };
        let mut measure =
            |label: &str| Typography::LABEL.width(font, label, self.text_scale, self.rtl);
        let extra = if i == 4 {
            2. * 16. + 8. + icon
        } else {
            2. * 12. + 6. + icon
        };
        let month = extra + measure(self.locale.months[u8::from(self.month.month()) as usize - 1]);
        let reserve = self
            .locale
            .months
            .iter()
            .map(|m| measure(m))
            .fold(0., f32::max);
        let year = extra + measure(&self.month.year().to_string());
        let middle = match self.panel {
            Day => reserve + extra + 4. + year,
            ByMonth => year,
            Year => Typography::body(self.size).width(
                font,
                &self.year_title(),
                self.text_scale,
                self.rtl,
            ),
        };
        let left = if self.previous { step } else { side };
        let right = if self.next { step } else { side };
        let header = if self.next || self.previous {
            step.max(side)
        } else {
            side
        };
        let width = (left + right + 8. + middle).max(side * 7.);
        Geometry {
            side,
            step,
            icon,
            pad,
            header,
            width,
            month,
            year,
            height: header + 4. + side * 7.,
        }
    }
    fn year_title(&self) -> String {
        let first = self.month.year().div_euclid(12) * 12;
        format!("{first}–{}", first + 11)
    }
    fn text(
        &self,
        key: String,
        content: &str,
        ty: Typography,
        ink: ColorRole,
        width: f32,
        font: &mut CpuRenderer,
    ) -> View {
        let w = ty
            .width(font, content, self.text_scale, self.rtl)
            .min(width);
        View::new(
            key,
            Widget::Text {
                text: content.into(),
                size: ty.size,
                color: ink,
                heading: false,
            },
        )
        .with_text_format(TextFormat {
            weight: ty.weight,
            letter_spacing: ty.tracking,
            line_height: Some(ty.height / ty.size),
            rtl: Some(self.rtl),
            platform_even_leading: true,
            ..Default::default()
        })
        .with_layout(Layout {
            width: Some(w),
            height: Some((ty.height * self.text_scale).round()),
            ..Default::default()
        })
        .with_input_excluded()
        .with_semantics_excluded()
    }

    fn header(&self, key: &str, g: Geometry, font: &mut CpuRenderer) -> View {
        let ink = self.color.roles()[0];
        let mut items = Vec::new();
        for next in [false, true] {
            if !(if next { self.next } else { self.previous }) {
                continue;
            }
            let right = next != self.rtl;
            let label = match (self.panel, next) {
                (Day, false) => self.labels.previous_month,
                (Day, true) => self.labels.next_month,
                (ByMonth, false) => self.labels.previous_year,
                (ByMonth, true) => self.labels.next_year,
                (Year, false) => self.labels.previous_years,
                (Year, true) => self.labels.next_years,
            };
            let id = format!("{key}.{}", if next { "next" } else { "previous" });
            let inset = (g.step - g.icon) / 2.;
            let chevron = at(
                arrow(format!("{id}.arrow"), g.icon, ink, right),
                inset,
                inset,
                g.icon,
                g.icon,
            );
            let control = button(&id, label.into(), ink, g.step).with_children([chevron]);
            items.push(at(
                control,
                if right { g.width - g.step } else { 0. },
                (g.header - g.step) / 2.,
                g.step,
                g.step,
            ));
        }
        let start = if self.previous { g.step } else { g.side };
        let end = if self.next { g.step } else { g.side };
        let center = (g.width + if self.rtl { end - start } else { start - end }) / 2.;
        if self.panel == Year {
            let text = self.text(
                format!("{key}.years"),
                &self.year_title(),
                Typography::body(self.size),
                ColorRole::OnSurface,
                g.width,
                font,
            );
            let (w, h) = dimensions(&text);
            items.push(at(text, center - w / 2., (g.header - h) / 2., w, h));
        } else {
            let show_month = self.panel == Day;
            let combined = g.year + if show_month { g.month + 4. } else { 0. };
            let mut x = center - combined / 2.;
            let left_month = self.locale.month_before_year != self.rtl;
            for month in [left_month, !left_month] {
                if month && !show_month {
                    continue;
                }
                let (part, text, width, label) = if month {
                    (
                        "month",
                        self.locale.months[u8::from(self.month.month()) as usize - 1].to_owned(),
                        g.month,
                        self.labels.choose_month,
                    )
                } else {
                    (
                        "year",
                        self.month.year().to_string(),
                        g.year,
                        self.labels.choose_year,
                    )
                };
                let id = format!("{key}.{part}");
                let height = (if matches!(self.size, FeedbackSize::Xl) {
                    40_f32
                } else {
                    32.
                })
                .min(g.header);
                let title = self.text(
                    format!("{id}.text"),
                    &text,
                    Typography::LABEL,
                    ink,
                    width,
                    font,
                );
                let (tw, th) = dimensions(&title);
                let gap = if matches!(self.size, FeedbackSize::Xl) {
                    8.
                } else {
                    6.
                };
                let start = (width - tw - gap - g.icon) / 2.;
                let (tx, ix) = if self.rtl {
                    (start + gap + g.icon, start)
                } else {
                    (start, start + tw + gap)
                };
                let chevron = arrow(format!("{id}.arrow"), g.icon, ink, true).with_rotation(
                    std::f64::consts::FRAC_PI_2,
                    g.icon / 2.,
                    g.icon / 2.,
                );
                let control = button(&id, label.into(), ink, height).with_children([
                    at(title, tx, (height - th) / 2., tw, th),
                    at(chevron, ix, (height - g.icon) / 2., g.icon, g.icon),
                ]);
                items.push(at(control, x, (g.header - height) / 2., width, height));
                x += width + 4.;
            }
        }
        at(
            View::group(format!("{key}.header"), items),
            g.pad,
            g.pad,
            g.width,
            g.header,
        )
    }

    fn cell(
        &self,
        key: &str,
        date: Date,
        name: String,
        label: &str,
        width: f32,
        g: Geometry,
        font: &mut CpuRenderer,
    ) -> View {
        let height = g.side;
        let ref_date = start_of_unit(date, self.panel);
        let current = start_of_unit(self.today, self.panel) == ref_date;
        let muted = self.panel == Day && first_of_month(date) != self.month;
        let disabled = !self.enabled(date);
        let (first, last) = self
            .range
            .map(|(a, b)| (a.min(b), a.max(b)))
            .unwrap_or((date, date));
        let inside = self.range.is_some() && self.panel == Day && date >= first && date <= last;
        let selected = if self.range.is_some() {
            [first, last]
                .iter()
                .any(|&x| start_of_unit(x, self.panel) == ref_date)
        } else {
            self.value
                .is_some_and(|v| start_of_unit(v.date(), self.panel) == ref_date)
        };
        let [primary, on_primary, container, on_container] = self.color.roles();
        let role = if disabled {
            ColorRole::OnSurface
        } else if selected {
            on_primary
        } else if inside {
            on_container
        } else if current {
            primary
        } else if muted {
            ColorRole::OnSurfaceVariant
        } else {
            ColorRole::OnSurface
        };
        let id = format!("{key}.cell.{}", date.to_julian_day());
        let mut layers = Vec::new();
        if !disabled && (selected || inside || current) {
            let mut fill = View::new(
                format!("{id}.face"),
                Widget::Surface {
                    color: if selected { primary } else { container },
                    radius: height / 2.,
                },
            )
            .with_semantics_excluded()
            .with_input_excluded();
            if inside && first != last {
                let (l, r) = if self.rtl {
                    (last, first)
                } else {
                    (first, last)
                };
                let left = if date == l { height / 2. } else { 0. };
                let right = if date == r { height / 2. } else { 0. };
                fill = fill.with_surface_radii(CornerRadii {
                    top_left: left,
                    bottom_left: left,
                    top_right: right,
                    bottom_right: right,
                });
            } else if !selected && !inside && current {
                fill = fill
                    .with_surface_alpha(0.)
                    .with_surface_border(primary, 1., 1.);
            }
            layers.push(at(fill, 0., 0., width, height));
        }
        let target = button(&id, name, role, height)
            .with_semantic_selected(selected)
            .disabled(disabled);
        layers.push(at(target, 0., 0., width, height));
        let text = self
            .text(
                format!("{id}.label"),
                label,
                Typography::body(self.size),
                role,
                width,
                font,
            )
            .disabled(disabled);
        let (tw, th) = dimensions(&text);
        layers.push(at(text, (width - tw) / 2., (height - th) / 2., tw, th));
        View::group(format!("{id}.slot"), layers)
    }
    fn grid(&self, key: &str, g: Geometry, font: &mut CpuRenderer) -> View {
        let side = g.side;
        let mut cells = Vec::new();
        let mut body = Vec::new();
        let start = self.week_starts_on.unwrap_or(self.locale.first_day);
        if self.panel == Day {
            for i in 0..7 {
                let day = (usize::from(start.number_days_from_sunday()) + i) % 7;
                let col = if self.rtl { 6 - i } else { i };
                let label = self.locale.weekdays_narrow[day];
                let text = self.text(
                    format!("{key}.weekday.{i}.text"),
                    label,
                    Typography::WEEK,
                    ColorRole::OnSurfaceVariant,
                    side,
                    font,
                );
                let (w, h) = dimensions(&text);
                let block = View::group(
                    format!("{key}.weekday.{i}"),
                    [at(text, (side - w) / 2., (side - h) / 2., w, h)],
                )
                .with_semantic_role(Role::Text)
                .with_semantic_value(self.locale.weekdays[day]);
                body.push(at(block, col as f32 * side, 0., side, side));
            }
            if let Some(days) = grid_days(self.month, start) {
                for (i, date) in days.enumerate() {
                    if !self.show_outside_days && first_of_month(date) != self.month {
                        continue;
                    }
                    let col = if self.rtl { 6 - i % 7 } else { i % 7 };
                    let child = self.cell(
                        key,
                        date,
                        self.locale.full_date(date),
                        &date.day().to_string(),
                        side,
                        g,
                        font,
                    );
                    cells.push(at(
                        child,
                        col as f32 * side,
                        (i / 7) as f32 * side,
                        side,
                        side,
                    ));
                }
            }
            let mut page = View::group(format!("{key}.days"), cells);
            let t = self.page.progress().clamped() as f32;
            if t < 1. {
                let from = if self.rtl {
                    -self.page_sign
                } else {
                    self.page_sign
                };
                page = page
                    .with_translation(from * side * (1. - t), 0.)
                    .with_opacity((t * 255.).round() / 255.);
            }
            body.push(at(page, 0., side, side * 7., side * 6.));
        } else {
            let months = self.panel == ByMonth;
            let columns = if months { 3 } else { 4 };
            let rows = 12 / columns;
            let width = (side * 7. - 4. * (columns - 1) as f32) / columns as f32;
            let vgap = side * (7 - rows) as f32 / (rows + 1) as f32;
            for i in 0..12 {
                let (date, shown, name) = if months {
                    let d = Date::from_calendar_date(
                        self.month.year(),
                        Month::try_from(i as u8 + 1).unwrap(),
                        1,
                    )
                    .unwrap();
                    (
                        d,
                        self.locale.months_short[i].to_owned(),
                        self.locale.year_month(d),
                    )
                } else {
                    let year = self.month.year().div_euclid(12) * 12 + i as i32;
                    let Ok(d) = Date::from_calendar_date(year, Month::January, 1) else {
                        continue;
                    };
                    (d, year.to_string(), self.locale.year(d))
                };
                let col = if self.rtl {
                    columns - 1 - i % columns
                } else {
                    i % columns
                };
                let y = vgap + (i / columns) as f32 * (side + vgap);
                let cell = self.cell(key, date, name, &shown, width, g, font);
                body.push(at(cell, col as f32 * (width + 4.), y, width, side));
            }
        }
        let view = View::group(format!("{key}.grid"), body)
            .with_semantic_value(self.locale.year_month(self.month));
        at(
            view,
            g.pad + (g.width - side * 7.) / 2.,
            g.pad + g.header + 4.,
            side * 7.,
            side * 7.,
        )
    }
    pub fn view(&self, key: &str, font: &mut CpuRenderer) -> View {
        let g = self.geometry(font);
        let children = [self.header(key, g, font), self.grid(key, g, font)];
        let surface = match self.variant {
            AppCalendarVariant::Text => View::group(key.to_owned(), children),
            variant => {
                let fill = match variant {
                    AppCalendarVariant::Elevated => ColorRole::SurfaceContainerLow,
                    AppCalendarVariant::Filled => ColorRole::SurfaceContainerHighest,
                    AppCalendarVariant::Tonal => ColorRole::SurfaceContainer,
                    _ => ColorRole::Surface,
                };
                let mut panel = View::new(
                    key.to_owned(),
                    Widget::Surface {
                        color: fill,
                        radius: 12.,
                    },
                )
                .with_children(children);
                if variant == AppCalendarVariant::Outlined {
                    panel = panel.with_surface_alpha(0.).with_surface_border(
                        ColorRole::OutlineVariant,
                        1.,
                        1.,
                    );
                } else if variant == AppCalendarVariant::Elevated {
                    panel = panel.with_box_shadows(footer::shadows(1));
                }
                panel
            }
        };
        surface
            .with_layout(Layout {
                width: Some(g.width + 2. * g.pad),
                height: Some(g.height + 2. * g.pad),
                ..Default::default()
            })
            .with_semantic_role(Role::Region)
            .with_semantic_value(self.iso_value())
    }
}

fn dimensions(view: &View) -> (f32, f32) {
    (view.layout.width.unwrap(), view.layout.height.unwrap())
}
