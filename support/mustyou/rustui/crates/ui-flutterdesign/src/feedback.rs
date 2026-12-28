//! Content-feedback extension batch: empty/error states, statistics, meters,
//! ratings and skeletons. These compose existing material primitives and keep
//! stable keys; hosts own data and business actions.

mod mockup;
pub use mockup::*;
mod calendar;
mod date_locale;
mod picker;
pub mod picker_dates;
pub use picker::{
    AppDatePicker, AppDateRange, AppDateRangePicker, AppDateRangePreset, AppDateTimePicker,
    AppPicker, AppPickerEvent, AppPickerKind, AppTimePicker,
};
pub use picker_dates::{PickerMessages as AppPickerMessages, PickerTimeUnit as AppTimeUnit};
mod date_math;
pub use calendar::{
    AppCalendar, AppCalendarEvent, AppCalendarVariant, AppDatePrecision, AppPickerColor, Date,
    DateLocale, Month, PrimitiveDateTime, Time, Weekday,
};
mod page;
pub use page::{
    AppPageCollapse, AppPageEvent, AppPageLayout, AppPageSidebar, AppPageSpan, AppSidebarSide,
    AppSidebarTrigger,
};
mod spoiler;
pub use spoiler::AppSpoiler;
mod tooltip;
pub use tooltip::{
    AppTooltip, AppTooltipInput, AppTooltipPlacement, AppTooltipProvider, AppTooltipSide,
};
mod scroll_zone;
pub use scroll_zone::{
    AppScrollZone, AppScrollZoneButtonPlacement, AppScrollZoneButtons, AppScrollZoneMode,
};
mod anchor;
pub use anchor::{AppAnchor, AppAnchorEvent, AppAnchorItem};
mod pill;
pub use pill::AppPill;
mod stack;
pub use stack::{AppStack, AppStackDirection, AppStackFront, AppStackOverflow, AppStackTransition};
mod surface;
pub use surface::{
    AppBox, AppContainer, AppContainerWidths, AppDivider, AppIcon, AppSurfaceAlign,
    AppSurfaceColor, AppSurfaceOrientation, AppSurfaceVariant,
};
mod icon_button;
pub use icon_button::AppIconButton;
mod carousel;
pub use carousel::{AppCarousel, AppCarouselColor, AppCarouselVariant};
mod form;
pub use form::{AppForm, AppFormField, AppFormSubmission, AppFormValidationMode};
mod expressive_selection;
pub use expressive_selection::{AppCheckbox, AppChoiceLabel, AppRadio, AppRadioGroup};
mod expressive_dismiss;
pub use expressive_dismiss::{AppDismissController, AppDismissValue, AppSwipeToDismiss};
mod expressive_marks;
pub use expressive_marks::{
    AppExpressiveBadge, AppExpressiveBadgeAlignment, AppExpressiveDivider,
    AppExpressiveDividerInset,
};
mod expressive;
pub use expressive::{AppLoadingIndicator, AppMaterialShape, AppMaterialShapeKind};
mod badge;
pub use badge::*;
mod avatar;
pub use avatar::*;
mod logo;
pub use logo::{AppLogo, AppLogoColor, AppLogoShape, AppLogoVariant};
mod blockquote;
pub use blockquote::{AppBlockquote, AppQuoteColor, AppQuoteVariant};
mod footer;
pub use footer::{AppFooter, AppFooterVariant, AppFooterWidths};
mod slots;
pub use slots::{AppFieldset, EmptySlots, FeedbackSize, StatisticSlots};
mod rating;
pub use rating::{RatingFrame, RatingSize};
mod meter;
pub use meter::MeterFrame;
mod skeleton;
pub use skeleton::{SkeletonFrame, SkeletonShape, SkeletonSize};
mod stepper;
mod tour;
pub use stepper::{AppStep, AppStepper};
pub use tour::{AppTour, AppTourEvent, AppTourStep};

use ui_core::{
    ButtonStyle, ColorRole, Command, Direction, Key, KeyInput, Layout, MaterialIcon, View, Widget,
};

#[derive(Clone, Debug)]
pub struct AppEmptyState {
    pub icon: MaterialIcon,
    pub title: String,
    pub message: String,
    pub action: Option<View>,
}

impl AppEmptyState {
    pub fn new(title: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            icon: MaterialIcon::HourglassEmptyRounded,
            title: title.into(),
            message: message.into(),
            action: None,
        }
    }

    pub fn icon(mut self, icon: MaterialIcon) -> Self {
        self.icon = icon;
        self
    }

    pub fn action(mut self, action: View) -> Self {
        self.action = Some(action);
        self
    }

    pub fn view(self, key: &str) -> View {
        let mut children = vec![
            View::new(
                format!("{key}.icon"),
                Widget::Icon {
                    icon: self.icon,
                    size: 48.0,
                    color: ColorRole::OnSurfaceVariant,
                },
            ),
            View::new(
                format!("{key}.title"),
                Widget::Text {
                    text: self.title,
                    size: 20.0,
                    color: ColorRole::OnSurface,
                    heading: true,
                },
            ),
            View::new(
                format!("{key}.message"),
                Widget::Text {
                    text: self.message,
                    size: 14.0,
                    color: ColorRole::OnSurfaceVariant,
                    heading: false,
                },
            ),
        ];
        if let Some(action) = self.action {
            children.push(action);
        }
        View::group(key.to_owned(), children).with_layout(Layout {
            padding: 24.0,
            gap: 12.0,
            min_height: 220.0,
            ..Layout::default()
        })
    }
}

#[derive(Clone, Debug)]
pub struct AppErrorState {
    pub title: String,
    pub message: String,
    pub retry_key: Option<String>,
}

impl AppErrorState {
    pub fn new(title: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            message: message.into(),
            retry_key: None,
        }
    }

    pub fn retry(mut self, key: impl Into<String>) -> Self {
        self.retry_key = Some(key.into());
        self
    }

    pub fn view(self, key: &str) -> View {
        let mut children = vec![
            View::new(
                format!("{key}.icon"),
                Widget::Icon {
                    icon: MaterialIcon::ErrorOutlineRounded,
                    size: 48.0,
                    color: ColorRole::Error,
                },
            ),
            View::new(
                format!("{key}.title"),
                Widget::Text {
                    text: self.title,
                    size: 20.0,
                    color: ColorRole::Error,
                    heading: true,
                },
            ),
            View::new(
                format!("{key}.message"),
                Widget::Text {
                    text: self.message,
                    size: 14.0,
                    color: ColorRole::OnSurfaceVariant,
                    heading: false,
                },
            ),
        ];
        if let Some(retry) = self.retry_key {
            children.push(View::button(retry, "重试", ButtonStyle::Tonal));
        }
        View::group(key.to_owned(), children).with_layout(Layout {
            padding: 24.0,
            gap: 12.0,
            min_height: 220.0,
            ..Layout::default()
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppStatisticTrend {
    Neutral,
    Up,
    Down,
}

#[derive(Clone, Debug)]
pub struct AppStatistic {
    pub label: String,
    pub value: String,
    pub delta: Option<String>,
    pub trend: AppStatisticTrend,
}

impl AppStatistic {
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            delta: None,
            trend: AppStatisticTrend::Neutral,
        }
    }

    pub fn delta(mut self, delta: impl Into<String>, trend: AppStatisticTrend) -> Self {
        self.delta = Some(delta.into());
        self.trend = trend;
        self
    }

    pub fn view(self, key: &str) -> View {
        let color = match self.trend {
            AppStatisticTrend::Neutral => ColorRole::OnSurfaceVariant,
            AppStatisticTrend::Up => ColorRole::Primary,
            AppStatisticTrend::Down => ColorRole::Error,
        };
        let mut children = vec![
            View::new(
                format!("{key}.label"),
                Widget::Text {
                    text: self.label,
                    size: 13.0,
                    color: ColorRole::OnSurfaceVariant,
                    heading: false,
                },
            ),
            View::new(
                format!("{key}.value"),
                Widget::Text {
                    text: self.value,
                    size: 28.0,
                    color: ColorRole::OnSurface,
                    heading: true,
                },
            ),
        ];
        if let Some(delta) = self.delta {
            children.push(View::new(
                format!("{key}.delta"),
                Widget::Text {
                    text: delta,
                    size: 13.0,
                    color,
                    heading: false,
                },
            ));
        }
        View::group(key.to_owned(), children).with_layout(Layout {
            padding: 16.0,
            gap: 4.0,
            ..Layout::default()
        })
    }
}

#[derive(Clone, Debug)]
pub struct AppMeter {
    pub label: String,
    pub value: f32,
    pub min: f32,
    pub max: f32,
}

impl AppMeter {
    pub fn new(label: impl Into<String>, value: f32) -> Self {
        Self {
            label: label.into(),
            value,
            min: 0.0,
            max: 1.0,
        }
    }

    pub fn range(mut self, min: f32, max: f32) -> Self {
        self.min = min;
        self.max = max;
        self
    }

    pub fn view(self, key: &str) -> View {
        let ratio = self.fraction();
        let percent = (ratio * 100.0).round();
        View::group(
            key.to_owned(),
            [View::new(
                format!("{key}.bar"),
                Widget::Progress {
                    label: format!("{}  {percent:.0}%", self.label),
                    value: ratio,
                },
            )],
        )
        .with_layout(Layout {
            padding: 12.0,
            gap: 8.0,
            ..Layout::default()
        })
    }
}

#[derive(Clone, Debug)]
pub struct AppRating {
    pub label: String,
    pub value: u8,
    pub max: u8,
    pub read_only: bool,
}

impl AppRating {
    pub fn new(label: impl Into<String>, value: u8) -> Self {
        Self {
            label: label.into(),
            value,
            max: 5,
            read_only: false,
        }
    }

    pub fn max(mut self, max: u8) -> Self {
        self.max = max.max(1);
        self
    }

    pub fn read_only(mut self, read_only: bool) -> Self {
        self.read_only = read_only;
        self
    }

    /// A pointer selecting the current score clears it. Arrow and boundary
    /// keys change the score directly and never toggle an endpoint off.
    pub fn event(&self, base: &str, command: &Command) -> Option<AppRatingEvent> {
        if self.read_only {
            return None;
        }
        let AppRatingEvent::Selected { key, value } = AppRatingEvent::from_command(base, command)?;
        if value > self.max {
            return None;
        }
        let value = if value == self.value.min(self.max) {
            0
        } else {
            value
        };
        Some(AppRatingEvent::Selected { key, value })
    }

    pub fn key(&self, base: &str, input: KeyInput, rtl: bool) -> Option<AppRatingEvent> {
        if self.read_only {
            return None;
        }
        let current = self.value.min(self.max);
        let value = match (input, rtl) {
            (KeyInput::Home, _) => 0,
            (KeyInput::End, _) => self.max,
            (KeyInput::Up, _) | (KeyInput::Left, true) | (KeyInput::Right, false) => {
                current.saturating_add(1).min(self.max)
            }
            (KeyInput::Down, _) | (KeyInput::Left, false) | (KeyInput::Right, true) => {
                current.saturating_sub(1)
            }
            _ => return None,
        };
        (current != value).then(|| AppRatingEvent::Selected {
            key: base.into(),
            value,
        })
    }

    pub fn view(self, key: &str) -> View {
        self.view_with_direction(key, false)
    }

    pub fn view_with_direction(self, key: &str, rtl: bool) -> View {
        let value = self.value.min(self.max);
        let stars = (1..=self.max).map(|star| {
            let filled = star <= self.value;
            let label = if filled { "★" } else { "☆" };
            let star_key = format!("{key}.star.{star}");
            let view = if self.read_only {
                View::new(
                    star_key,
                    Widget::Text {
                        text: label.to_owned(),
                        size: 22.0,
                        color: if filled {
                            ColorRole::Primary
                        } else {
                            ColorRole::Outline
                        },
                        heading: false,
                    },
                )
            } else {
                View::new(
                    star_key,
                    Widget::Button {
                        label: label.to_owned(),
                        style: ButtonStyle::Text,
                    },
                )
            };
            view.with_semantic_selected(star == value)
                .with_semantic_value(format!("{}，{} / {}", self.label, star, self.max))
                .with_layout(Layout {
                    width: Some(40.0),
                    height: Some(40.0),
                    ..Layout::default()
                })
        });
        View::group(
            key.to_owned(),
            [
                View::new(
                    format!("{key}.label"),
                    Widget::Text {
                        text: self.label.clone(),
                        size: 14.0,
                        color: ColorRole::OnSurface,
                        heading: false,
                    },
                ),
                View::group(format!("{key}.stars"), stars).with_layout(Layout {
                    direction: Direction::Row,
                    rtl,
                    gap: 2.0,
                    ..Layout::default()
                }),
            ],
        )
        .with_layout(Layout {
            padding: 12.0,
            gap: 6.0,
            ..Layout::default()
        })
    }
}

#[derive(Clone, Debug)]
pub struct AppSkeleton {
    pub lines: usize,
    pub line_height: f32,
}

impl AppSkeleton {
    pub fn new(lines: usize) -> Self {
        Self {
            lines: lines.max(1),
            line_height: 14.0,
        }
    }

    pub fn view(self, key: &str) -> View {
        let lines = (0..self.lines).map(|line| {
            let max_width = (line + 1 == self.lines).then_some(180.0);
            View::new(
                format!("{key}.line.{line}"),
                Widget::Surface {
                    color: ColorRole::SurfaceContainerHigh,
                    radius: self.line_height / 2.0,
                },
            )
            .with_layout(Layout {
                height: Some(self.line_height),
                max_width,
                ..Layout::default()
            })
        });
        View::group(key.to_owned(), lines).with_layout(Layout {
            padding: 16.0,
            gap: 10.0,
            ..Layout::default()
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum AppRatingEvent {
    Selected { key: Key, value: u8 },
}

impl AppRatingEvent {
    /// Map a click on `<base>.star.<n>` to the one-based rating value.
    pub fn from_command(base: &str, command: &Command) -> Option<Self> {
        let Command::Click { key } = command else {
            return None;
        };
        let prefix = format!("{base}.star.");
        let star = key.strip_prefix(&prefix)?.parse::<u8>().ok()?;
        if star == 0 {
            return None;
        }
        Some(Self::Selected {
            key: base.to_owned(),
            value: star,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find<'a>(view: &'a View, key: &str) -> Option<&'a View> {
        if view.key == key {
            return Some(view);
        }
        view.children.iter().find_map(|child| find(child, key))
    }

    #[test]
    fn rating_matches_direction_boundaries_and_read_only_behavior() {
        let rating = AppRating::new("质量", 2);
        let click = |n| Command::Click {
            key: format!("rating.star.{n}"),
        };
        let selected = |value| {
            Some(AppRatingEvent::Selected {
                key: "rating".into(),
                value,
            })
        };
        assert_eq!(rating.event("rating", &click(2)), selected(0));
        assert_eq!(rating.event("rating", &click(6)), None);
        assert_eq!(rating.event("rating", &click(0)), None);
        assert_eq!(rating.key("rating", KeyInput::Right, true), selected(1));
        assert_eq!(rating.key("rating", KeyInput::Right, false), selected(3));
        assert_eq!(rating.key("rating", KeyInput::Home, false), selected(0));
        assert_eq!(rating.key("rating", KeyInput::End, false), selected(5));
        let view = rating.clone().view_with_direction("rating", true);
        assert!(find(&view, "rating.stars").unwrap().layout.rtl);
        assert_eq!(
            find(&view, "rating.star.2").unwrap().semantic_selected,
            Some(true)
        );
        let read_only = rating.read_only(true);
        assert_eq!(read_only.event("rating", &click(3)), None);
        assert_eq!(read_only.key("rating", KeyInput::End, false), None);
    }

    #[test]
    fn feedback_extensions_keep_real_nodes_and_rating_events() {
        let empty = AppEmptyState::new("No results", "Try another filter")
            .icon(MaterialIcon::SearchRounded)
            .view("empty");
        assert!(find(&empty, "empty.icon").is_some());
        assert!(matches!(
            find(&empty, "empty.title").map(|view| &view.widget),
            Some(Widget::Text { heading: true, .. })
        ));

        let error = AppErrorState::new("Failed", "Network is offline")
            .retry("error.retry")
            .view("error");
        assert!(matches!(
            find(&error, "error.retry").map(|view| &view.widget),
            Some(Widget::Button { .. })
        ));

        let statistic = AppStatistic::new("Downloads", "12,480")
            .delta("+8%", AppStatisticTrend::Up)
            .view("downloads");
        assert!(matches!(
            find(&statistic, "downloads.delta").map(|view| &view.widget),
            Some(Widget::Text {
                color: ColorRole::Primary,
                ..
            })
        ));

        let meter = AppMeter::new("Storage", 0.68).view("storage");
        assert!(matches!(
            find(&meter, "storage.bar").map(|view| &view.widget),
            Some(Widget::Progress { label, value: 0.68, .. }) if label.contains("68%")
        ));

        let rating = AppRating::new("Quality", 2).view("quality");
        assert!(find(&rating, "quality.star.4").is_some());
        assert_eq!(
            AppRatingEvent::from_command(
                "quality",
                &Command::Click {
                    key: "quality.star.4".to_owned()
                }
            ),
            Some(AppRatingEvent::Selected {
                key: "quality".to_owned(),
                value: 4
            })
        );

        let skeleton = AppSkeleton::new(3).view("loading");
        assert!(find(&skeleton, "loading.line.2").is_some());
    }
}
