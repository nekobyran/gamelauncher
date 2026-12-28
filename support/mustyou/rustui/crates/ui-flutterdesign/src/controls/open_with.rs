//! Reference: current `verification/nav-motion-rebased/lib/src/shared/widgets/app_open_with.dart`. Platform contract:
//! `app_open_with_platform.dart`, Apache-2.0 upstream revision
//! 9f282bf034600a51b8f2a01bbfef5c231a0c6e96.
use super::file_picker::AppPlatformError;
use super::geometry::{TextMeasure, ellipsize};
use crate::layouts::{AppResponsiveGrid, AppResponsiveGridConfig, GridPadding};
use ui_render::{BezPath, Color, Image, Point, Rect, RenderError, Scene};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppOpenWithIcon {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

impl AppOpenWithIcon {
    fn is_valid(&self) -> bool {
        self.width > 0
            && self.height > 0
            && (self.width as usize)
                .checked_mul(self.height as usize)
                .and_then(|size| size.checked_mul(4))
                == Some(self.rgba.len())
    }

    pub fn image(&self) -> Result<Image, RenderError> {
        Image::from_rgba(self.width, self.height, self.rgba.clone())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppOpenWithEntry {
    pub id: String,
    pub label: String,
    pub detail: Option<String>,
    pub icon: Option<AppOpenWithIcon>,
}

pub trait AppOpenWithPlatform {
    fn query_handlers(&mut self, path: &str) -> Result<Vec<AppOpenWithEntry>, AppPlatformError>;
    fn open_with(&mut self, path: &str, handler: &AppOpenWithEntry)
    -> Result<(), AppPlatformError>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenWithRequest {
    Query {
        id: u64,
        path: String,
    },
    Open {
        id: u64,
        path: String,
        handler: AppOpenWithEntry,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenWithResponse {
    Query {
        id: u64,
        result: Result<Vec<AppOpenWithEntry>, AppPlatformError>,
    },
    Open {
        id: u64,
        result: Result<(), AppPlatformError>,
    },
}

impl OpenWithRequest {
    pub fn execute(self, platform: &mut impl AppOpenWithPlatform) -> OpenWithResponse {
        match self {
            Self::Query { id, path } => OpenWithResponse::Query {
                id,
                result: platform.query_handlers(&path),
            },
            Self::Open { id, path, handler } => OpenWithResponse::Open {
                id,
                result: platform.open_with(&path, &handler),
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenWithOutput {
    Choose,
    Opened(AppOpenWithEntry),
    Error(AppPlatformError),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenWithStage {
    Idle,
    Querying,
    Choosing,
    Opening,
}

#[derive(Clone, Copy, Debug)]
pub struct OpenWithColors {
    pub surface: Color,
    pub surface_low: Color,
    pub on_surface: Color,
    pub on_surface_variant: Color,
    pub primary: Color,
    pub outline: Color,
    pub disabled: Color,
}

#[derive(Clone, Debug)]
pub struct OpenWithLayout {
    pub header: Rect,
    pub file: Rect,
    pub grid: Rect,
    pub footer: Rect,
    pub cards: Vec<Rect>,
    pub compact: bool,
}

#[derive(Clone, Debug)]
pub struct AppMoreWaysToOpenButton {
    pub path: String,
    pub label: String,
    pub empty_label: String,
    pub cancel_label: String,
    pub enabled: bool,
    pub handlers: Vec<AppOpenWithEntry>,
    pub stage: OpenWithStage,
    pub error: Option<AppPlatformError>,
    pub scroll_offset: f64,
    request_id: u64,
    selected: Option<AppOpenWithEntry>,
    grid: Option<AppResponsiveGrid>,
    dense_grid: bool,
}

impl AppMoreWaysToOpenButton {
    pub(crate) const DENSE_MIN_WIDTH: f64 = 620.0;
    pub(crate) const DENSE_MIN_HEIGHT: f64 = 560.0;

    pub(crate) fn grid_config(dense: bool) -> AppResponsiveGridConfig {
        AppResponsiveGridConfig {
            min_item_width: if dense { 96.0 } else { 112.0 },
            max_item_width: if dense { 128.0 } else { 148.0 },
            min_columns: 2,
            max_columns: if dense { 10 } else { 6 },
            cross_axis_spacing: if dense { 8.0 } else { 10.0 },
            main_axis_spacing: if dense { 8.0 } else { 10.0 },
            item_extent: if dense { 128.0 } else { 132.0 },
            padding: GridPadding::new(16.0, 16.0, 16.0, 16.0),
            ..Default::default()
        }
    }

    pub fn new(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            label: "更多方式打开".into(),
            empty_label: "没有找到可打开此文件的应用".into(),
            cancel_label: "取消".into(),
            enabled: true,
            handlers: Vec::new(),
            stage: OpenWithStage::Idle,
            error: None,
            scroll_offset: 0.0,
            request_id: 0,
            selected: None,
            grid: None,
            dense_grid: false,
        }
    }

    /// Keep the request sequence across file changes so an old reply cannot
    /// populate the chooser for the new file.
    pub fn set_path(&mut self, path: String) {
        self.cancel();
        self.path = path;
        self.handlers.clear();
        self.scroll_offset = 0.0;
        self.error = None;
    }

    pub fn start(&mut self) -> Option<OpenWithRequest> {
        if !self.enabled || self.stage != OpenWithStage::Idle {
            return None;
        }
        self.request_id += 1;
        self.stage = OpenWithStage::Querying;
        self.error = None;
        Some(OpenWithRequest::Query {
            id: self.request_id,
            path: self.path.clone(),
        })
    }

    pub fn choose(&mut self, index: usize) -> Option<OpenWithRequest> {
        if self.stage != OpenWithStage::Choosing {
            return None;
        }
        let handler = self.handlers.get(index)?.clone();
        self.selected = Some(handler.clone());
        self.stage = OpenWithStage::Opening;
        Some(OpenWithRequest::Open {
            id: self.request_id,
            path: self.path.clone(),
            handler,
        })
    }

    pub fn cancel(&mut self) {
        self.request_id += 1;
        self.stage = OpenWithStage::Idle;
        self.selected = None;
    }

    pub fn apply(&mut self, response: OpenWithResponse) -> Option<OpenWithOutput> {
        match response {
            OpenWithResponse::Query { id, result }
                if id == self.request_id && self.stage == OpenWithStage::Querying =>
            {
                match result {
                    Ok(handlers)
                        if handlers.iter().any(|entry| {
                            entry.id.is_empty()
                                || entry.label.is_empty()
                                || entry.icon.as_ref().is_some_and(|icon| !icon.is_valid())
                        }) =>
                    {
                        let error = AppPlatformError {
                            code: "INVALID_HANDLER".into(),
                            message: "打开方式数据无效".into(),
                        };
                        self.stage = OpenWithStage::Idle;
                        self.error = Some(error.clone());
                        Some(OpenWithOutput::Error(error))
                    }
                    Ok(handlers) => {
                        self.handlers = handlers;
                        self.stage = OpenWithStage::Choosing;
                        self.scroll_offset = 0.0;
                        Some(OpenWithOutput::Choose)
                    }
                    Err(error) => {
                        self.stage = OpenWithStage::Idle;
                        self.error = Some(error.clone());
                        Some(OpenWithOutput::Error(error))
                    }
                }
            }
            OpenWithResponse::Open { id, result }
                if id == self.request_id && self.stage == OpenWithStage::Opening =>
            {
                self.stage = OpenWithStage::Idle;
                match result {
                    Ok(()) => self.selected.take().map(OpenWithOutput::Opened),
                    Err(error) => {
                        self.selected = None;
                        self.error = Some(error.clone());
                        Some(OpenWithOutput::Error(error))
                    }
                }
            }
            _ => None,
        }
    }

    pub fn paint_button(
        &self,
        scene: &mut Scene,
        bounds: Rect,
        colors: OpenWithColors,
        icon: impl FnOnce(&mut Scene, Rect, bool, bool),
    ) {
        let enabled = self.enabled && self.stage == OpenWithStage::Idle;
        scene.stroke_rect(
            bounds,
            bounds.height() / 2.0,
            if enabled {
                colors.outline
            } else {
                colors.disabled
            },
            1.0,
        );
        icon(
            scene,
            Rect::new(
                bounds.x0 + 16.0,
                (bounds.y0 + bounds.y1) / 2.0 - 9.0,
                bounds.x0 + 34.0,
                (bounds.y0 + bounds.y1) / 2.0 + 9.0,
            ),
            self.stage != OpenWithStage::Idle,
            enabled,
        );
        scene.text(
            Point::new(bounds.x0 + 42.0, (bounds.y0 + bounds.y1) / 2.0 - 7.0),
            &self.label,
            14.0,
            if enabled {
                colors.primary
            } else {
                colors.disabled
            },
        );
    }

    pub fn layout(
        &mut self,
        bounds: Rect,
        viewport: Rect,
        desktop: bool,
        rtl: bool,
        reduced_motion: bool,
    ) -> OpenWithLayout {
        let compact =
            viewport.width() < Self::DENSE_MIN_WIDTH || viewport.height() < Self::DENSE_MIN_HEIGHT;
        let dense = desktop && !compact;
        if self.grid.is_none() || dense != self.dense_grid {
            self.dense_grid = dense;
            let config = Self::grid_config(dense);
            self.grid = Some(AppResponsiveGrid::new(config));
        }
        let header = Rect::new(bounds.x0, bounds.y0, bounds.x1, bounds.y0 + 64.0);
        let file = Rect::new(bounds.x0, header.y1, bounds.x1, header.y1 + 70.0);
        let footer = Rect::new(bounds.x0, bounds.y1 - 60.0, bounds.x1, bounds.y1);
        let grid = Rect::new(bounds.x0, file.y1 + 1.0, bounds.x1, footer.y0);
        let layout = self.grid.as_mut().unwrap().layout(
            grid.width(),
            self.handlers.len(),
            None,
            1.0,
            rtl,
            reduced_motion,
        );
        let max_scroll = (layout.scroll_extent + 32.0 - grid.height()).max(0.0);
        self.scroll_offset = self.scroll_offset.clamp(0.0, max_scroll);
        let cards = layout
            .item_rects
            .iter()
            .map(|rect| {
                Rect::new(
                    grid.x0 + 16.0 + rect.left,
                    grid.y0 + 16.0 + rect.top - self.scroll_offset,
                    grid.x0 + 16.0 + rect.left + rect.width,
                    grid.y0 + 16.0 + rect.top + rect.height - self.scroll_offset,
                )
            })
            .collect();
        OpenWithLayout {
            header,
            file,
            grid,
            footer,
            cards,
            compact,
        }
    }

    pub fn card_at(&self, point: Point, layout: &OpenWithLayout) -> Option<usize> {
        if point.x < layout.grid.x0
            || point.x > layout.grid.x1
            || point.y < layout.grid.y0
            || point.y > layout.grid.y1
        {
            return None;
        }
        layout
            .cards
            .iter()
            .position(|r| point.x >= r.x0 && point.x <= r.x1 && point.y >= r.y0 && point.y <= r.y1)
    }

    pub fn scroll(&mut self, delta: f64, layout: &OpenWithLayout) {
        let bottom = layout
            .cards
            .iter()
            .map(|rect| rect.y1)
            .fold(layout.grid.y0, f64::max);
        let max = (bottom + self.scroll_offset + 16.0 - layout.grid.y1).max(0.0);
        self.scroll_offset = (self.scroll_offset + delta).clamp(0.0, max);
    }

    pub fn paint_chooser(
        &self,
        scene: &mut Scene,
        bounds: Rect,
        layout: &OpenWithLayout,
        colors: OpenWithColors,
        measure: &mut TextMeasure<'_>,
        mut icon: impl FnMut(&mut Scene, &AppOpenWithEntry, Rect),
    ) {
        scene.fill_rect(bounds, 0.0, colors.surface);
        scene.text(
            Point::new(bounds.x0 + 56.0, bounds.y0 + 20.0),
            &self.label,
            20.0,
            colors.on_surface,
        );
        let filename = self
            .path
            .trim_end_matches(|ch| ch == '/' || ch == '\\')
            .rsplit(|ch| ch == '/' || ch == '\\')
            .next()
            .unwrap_or(&self.path);
        let name = ellipsize(filename, (bounds.width() - 72.0).max(0.0), 14.0, measure);
        let path = ellipsize(&self.path, (bounds.width() - 72.0).max(0.0), 12.0, measure);
        scene.text(
            Point::new(bounds.x0 + 52.0, layout.file.y0 + 8.0),
            &name,
            14.0,
            colors.on_surface,
        );
        scene.text(
            Point::new(bounds.x0 + 52.0, layout.file.y0 + 31.0),
            &path,
            12.0,
            colors.on_surface_variant,
        );
        scene.fill_rect(
            Rect::new(bounds.x0, layout.file.y1, bounds.x1, layout.file.y1 + 1.0),
            0.0,
            colors.outline,
        );
        scene.push_clip(layout.grid);
        if self.handlers.is_empty() {
            let available = (layout.grid.width() - 48.0).max(0.0);
            let lines = super::toast::two_lines(&self.empty_label, available, 14.0, measure);
            let height = measure("Ag", 14.0).height;
            for (index, line) in lines.iter().enumerate() {
                let width = measure(line, 14.0).width;
                scene.text(
                    Point::new(
                        layout.grid.center().x - width / 2.0,
                        layout.grid.center().y - height * lines.len() as f64 / 2.0
                            + height * index as f64,
                    ),
                    line,
                    14.0,
                    colors.on_surface_variant,
                );
            }
        }
        for (entry, card) in self.handlers.iter().zip(layout.cards.iter()) {
            if card.y1 < layout.grid.y0 || card.y0 > layout.grid.y1 {
                continue;
            }
            scene.fill_rect(*card, 14.0, colors.surface_low);
            let cx = (card.x0 + card.x1) / 2.0;
            let icon_bounds = Rect::new(cx - 18.0, card.y0 + 18.0, cx + 18.0, card.y0 + 54.0);
            if entry.icon.is_none() {
                // 上游在平台未提供图标时显示通用打开图标，而不是空白卡片。
                scene.fill_circle(icon_bounds.center(), 18.0, colors.primary.with_alpha(0.12));
                let center = icon_bounds.center();
                let mut glyph = BezPath::new();
                glyph.move_to((center.x + 1.0, center.y - 7.0));
                glyph.line_to((center.x + 7.0, center.y - 7.0));
                glyph.line_to((center.x + 7.0, center.y - 1.0));
                glyph.move_to((center.x + 6.5, center.y - 6.5));
                glyph.line_to((center.x - 1.0, center.y + 1.0));
                glyph.move_to((center.x + 3.0, center.y + 2.0));
                glyph.line_to((center.x + 3.0, center.y + 6.0));
                glyph.line_to((center.x - 7.0, center.y + 6.0));
                glyph.line_to((center.x - 7.0, center.y - 4.0));
                glyph.line_to((center.x - 3.0, center.y - 4.0));
                scene.stroke_path_round(glyph, colors.primary, 2.0);
            }
            icon(scene, entry, icon_bounds);
            let lines = super::toast::two_lines(
                &entry.label,
                (card.width() - 16.0).max(0.0),
                14.0,
                measure,
            );
            let line_height = measure("Ag", 14.0).height;
            for (index, label) in lines.iter().enumerate() {
                let width = measure(label, 14.0).width;
                scene.text(
                    Point::new(
                        cx - width / 2.0,
                        card.y0 + 61.0 + index as f64 * line_height,
                    ),
                    label,
                    14.0,
                    colors.on_surface,
                );
            }
            if let Some(detail) = &entry.detail {
                let detail = ellipsize(detail, (card.width() - 16.0).max(0.0), 11.0, measure);
                let width = measure(&detail, 11.0).width;
                scene.text(
                    Point::new(
                        cx - width / 2.0,
                        card.y0 + 64.0 + lines.len() as f64 * line_height,
                    ),
                    &detail,
                    11.0,
                    colors.on_surface_variant,
                );
            }
        }
        scene.pop_clip();
        scene.text(
            Point::new(bounds.x1 - 64.0, layout.footer.y0 + 20.0),
            &self.cancel_label,
            14.0,
            colors.primary,
        );
    }
}
