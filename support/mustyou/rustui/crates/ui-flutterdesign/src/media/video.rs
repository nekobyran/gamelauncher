use std::time::Duration;

use ui_core::{Command, Direction, Layout, View};
use ui_render::{Color, Point, Rect, Scene};

use crate::controls::{AppSlider, SliderKey, StyledTextMeasure};

use super::common::*;

#[derive(Clone, Debug, PartialEq)]
pub struct AppVideoPlayerState {
    pub position: Duration,
    pub duration: Duration,
    pub playing: bool,
    pub volume: f64,
    pub muted: bool,
    pub playback_speed: f64,
    pub brightness: f64,
    pub contrast: f64,
    pub saturation: f64,
}
impl Default for AppVideoPlayerState {
    fn default() -> Self {
        Self {
            position: Duration::ZERO,
            duration: Duration::ZERO,
            playing: false,
            volume: 1.0,
            muted: false,
            playback_speed: 1.0,
            brightness: 0.0,
            contrast: 1.0,
            saturation: 1.0,
        }
    }
}
impl AppVideoPlayerState {
    pub fn validate(&self) -> Result<(), &'static str> {
        for (value, min, max, error) in [
            (self.volume, 0.0, 1.0, "volume must be in 0..=1"),
            (
                self.playback_speed,
                0.25,
                4.0,
                "playback speed must be in 0.25..=4",
            ),
            (self.brightness, -1.0, 1.0, "brightness must be in -1..=1"),
            (self.contrast, 0.0, 2.0, "contrast must be in 0..=2"),
            (self.saturation, 0.0, 2.0, "saturation must be in 0..=2"),
        ] {
            if !value.is_finite() || !(min..=max).contains(&value) {
                return Err(error);
            }
        }
        Ok(())
    }
    /// Row-major 4×5 color matrix in the Flutter `ColorFilter.matrix` format.
    pub fn color_matrix(&self) -> [f64; 20] {
        let inv = 1.0 - self.saturation;
        let (r, g, b) = (0.213 * inv, 0.715 * inv, 0.072 * inv);
        let offset = self.brightness * 255.0 + 128.0 * (1.0 - self.contrast);
        [
            (r + self.saturation) * self.contrast,
            g * self.contrast,
            b * self.contrast,
            0.0,
            offset,
            r * self.contrast,
            (g + self.saturation) * self.contrast,
            b * self.contrast,
            0.0,
            offset,
            r * self.contrast,
            g * self.contrast,
            (b + self.saturation) * self.contrast,
            0.0,
            offset,
            0.0,
            0.0,
            0.0,
            1.0,
            0.0,
        ]
    }
}

/// Applies the same matrix to host-owned, straight-alpha RGBA8 frames.
/// Native texture hosts may apply `color_matrix` directly in their renderer.
pub fn apply_video_color_matrix(rgba: &mut [u8], matrix: [f64; 20]) -> Result<(), &'static str> {
    if rgba.len() % 4 != 0 {
        return Err("video frame is not RGBA8");
    }
    for pixel in rgba.chunks_exact_mut(4) {
        let input = [
            pixel[0] as f64,
            pixel[1] as f64,
            pixel[2] as f64,
            pixel[3] as f64,
        ];
        for row in 0..4 {
            let i = row * 5;
            let value = matrix[i] * input[0]
                + matrix[i + 1] * input[1]
                + matrix[i + 2] * input[2]
                + matrix[i + 3] * input[3]
                + matrix[i + 4];
            pixel[row] = value.clamp(0.0, 255.0).round() as u8;
        }
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq)]
pub enum AppVideoEvent {
    PlayPause,
    Seek(Duration),
    VolumeChanged(f64),
    MuteChanged(bool),
    PlaybackSpeedChanged(f64),
    BrightnessChanged(f64),
    ContrastChanged(f64),
    SaturationChanged(f64),
    FullscreenRequested,
}
pub trait AppVideoPlaybackHost {
    type Error;
    fn dispatch(&mut self, event: AppVideoEvent) -> Result<(), Self::Error>;
}

#[derive(Clone, Debug)]
pub struct VideoLayout {
    pub bounds: Rect,
    pub preview: Rect,
    pub overlay_play: Rect,
    pub adjust_button: Option<Rect>,
    pub title: Option<Rect>,
    pub position: Rect,
    pub seek: Rect,
    pub duration: Rect,
    pub play: Rect,
    pub mute: Rect,
    pub volume: Rect,
    pub speed: Rect,
    pub fullscreen: Rect,
    pub adjustment_header: Option<Rect>,
    pub adjustment_rows: Vec<(MediaSlider, Rect)>,
    pub preferred_height: f64,
}

#[derive(Clone, Debug)]
pub struct VideoOverlayLayout {
    pub viewport: Rect,
    pub panel: Rect,
    pub close: Rect,
    pub rows: Vec<(MediaSlider, Rect)>,
    pub progress: f64,
}

impl VideoOverlayLayout {
    pub fn scrim_alpha(&self) -> f64 {
        ADJUSTMENT_SCRIM_ALPHA * self.progress
    }
}

#[derive(Clone, Debug)]
pub struct AppVideoPlayer {
    state: AppVideoPlayerState,
    pub preview: View,
    pub title: Option<String>,
    pub show_adjustments: bool,
    inline_expanded: bool,
    side_open: bool,
    panel_motion: crate::motion::AppMotionEffectController,
    speed_open: bool,
    speed_scroll: f64,
    dragging: Option<(MediaSlider, AppSlider)>,
}

impl AppVideoPlayer {
    pub(crate) const PREVIEW_RATIO: (f64, f64) = (16.0, 9.0);
    pub(crate) const PLAY_SIZE: f64 = 56.0;

    pub const SPEEDS: [f64; 6] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0];
    pub fn new(state: AppVideoPlayerState, preview: View) -> Result<Self, &'static str> {
        state.validate()?;
        Ok(Self {
            state,
            preview,
            title: None,
            show_adjustments: true,
            inline_expanded: false,
            side_open: false,
            panel_motion: crate::motion::AppMotionEffectController::new(
                crate::motion::AppMotionValues {
                    opacity: 0.0,
                    ..Default::default()
                },
                false,
            ),
            speed_open: false,
            speed_scroll: 0.0,
            dragging: None,
        })
    }
    pub fn state(&self) -> &AppVideoPlayerState {
        &self.state
    }
    pub fn set_state(&mut self, state: AppVideoPlayerState) -> Result<(), &'static str> {
        state.validate()?;
        if ms(state.duration) != ms(self.state.duration)
            && matches!(self.dragging, Some((MediaSlider::Seek, _)))
        {
            self.slider_up();
        }
        self.state = state;
        Ok(())
    }
    pub fn semantics_label(&self) -> String {
        self.title
            .as_ref()
            .map(|s| format!("视频播放器：{s}"))
            .unwrap_or_else(|| "视频播放器".into())
    }
    pub fn is_adjustment_panel_open(&self) -> bool {
        self.side_open
    }
    pub fn is_speed_menu_open(&self) -> bool {
        self.speed_open
    }
    pub fn inline_adjustments_expanded(&self) -> bool {
        self.inline_expanded
    }
    pub fn needs_animation(&self) -> bool {
        self.panel_motion.is_animating()
            || self.panel_motion.target().offset.0 != f64::from(self.side_open as u8)
    }
    pub fn advance(&mut self, elapsed: Duration, reduce_motion: bool) {
        advance_adjustment(
            &mut self.panel_motion,
            self.side_open,
            elapsed,
            reduce_motion,
        );
    }

    pub fn geometry(
        &self,
        bounds: Rect,
        options: MediaLayoutOptions,
        measure: &mut StyledTextMeasure<'_>,
    ) -> VideoLayout {
        let width = bounds.width().max(0.0);
        let preview_h = width * Self::PREVIEW_RATIO.1 / Self::PREVIEW_RATIO.0;
        let preview = Rect::new(bounds.x0, bounds.y0, bounds.x1, bounds.y0 + preview_h);
        let overlay_play =
            Rect::from_center_size(preview.center(), (Self::PLAY_SIZE, Self::PLAY_SIZE));
        let adjust_button = self.show_adjustments.then(|| {
            Rect::new(
                preview.x1 - 58.0,
                preview.y0 + 10.0,
                preview.x1 - 10.0,
                preview.y0 + 58.0,
            )
        });
        let title = self.title.as_ref().map(|_| {
            Rect::new(
                preview.x0 + 16.0,
                preview.y0 + 14.0,
                preview.x1 - 16.0,
                preview.y0 + 46.0,
            )
        });
        let left = bounds.x0 + 16.0;
        let right = (bounds.x1 - 16.0).max(left);
        let caption = scaled(options.typography.body_medium, options.text_scale);
        let available = (right - left).max(0.0);
        let left_w = measure(&format_video_duration(self.state.position), caption)
            .width
            .min(available / 2.0);
        let right_w = measure(&format_video_duration(self.state.duration), caption)
            .width
            .min(available - left_w);
        let slider_h = options.slider_hit_height.max(options.slider_track_height);
        let y = preview.y1 + 12.0;
        let position = Rect::new(left, y, left + left_w, y + slider_h);
        let duration = Rect::new((right - right_w).max(position.x1), y, right, y + slider_h);
        let seek_rect = Rect::new(position.x1, y, duration.x0.max(position.x1), y + slider_h);
        let mut x = left;
        let mut row_y = y + slider_h + 4.0;
        let row_h = slider_h.max(48.0);
        let speed_text = format_speed(self.state.playback_speed);
        let speed_w = 50.0 + measure(&speed_text, caption).width;
        let widths = [48.0, 48.0, 148.0, speed_w, 48.0];
        let mut rects = Vec::with_capacity(5);
        for raw_width in widths {
            let item_w = raw_width.min((right - left).max(0.0));
            if x > left && x + item_w > right {
                x = left;
                row_y += row_h + 8.0;
            }
            rects.push(Rect::new(
                x,
                row_y + (row_h - 48.0) / 2.0,
                x + item_w,
                row_y + (row_h + 48.0) / 2.0,
            ));
            x += item_w + 8.0;
        }
        let play = rects[0];
        let mute = rects[1];
        let volume = rects[2];
        let speed = rects[3];
        let fullscreen = rects[4];
        let mut bottom = row_y + row_h;
        let adjustment_header = self
            .show_adjustments
            .then(|| Rect::new(left, bottom + 8.0, right, bottom + 72.0));
        if adjustment_header.is_some() {
            bottom += 72.0;
        }
        let mut adjustment_rows = Vec::new();
        if self.show_adjustments && self.inline_expanded {
            for which in [
                MediaSlider::Brightness,
                MediaSlider::Contrast,
                MediaSlider::Saturation,
            ] {
                adjustment_rows.push((which, Rect::new(left, bottom, right, bottom + slider_h)));
                bottom += slider_h;
            }
        }
        let preferred_height = bottom + 8.0 - bounds.y0;
        VideoLayout {
            bounds,
            preview,
            overlay_play,
            adjust_button,
            title,
            position,
            seek: seek_rect,
            duration,
            play,
            mute,
            volume,
            speed,
            fullscreen,
            adjustment_header,
            adjustment_rows,
            preferred_height,
        }
    }

    pub fn overlay_geometry(
        &self,
        viewport: Rect,
        options: MediaLayoutOptions,
    ) -> Option<VideoOverlayLayout> {
        if !self.show_adjustments || (!self.side_open && !self.needs_animation()) {
            return None;
        }
        let width = ADJUSTMENT_WIDTH.min(viewport.width().max(0.0));
        let slider_h = options.slider_hit_height.max(options.slider_track_height);
        let height = 16.0 + 4.0 * slider_h + 24.0;
        let progress = self.panel_motion.value().offset.0;
        let left = viewport.x1 - width + adjustment_offset(viewport, progress);
        let top = viewport.y0 + (viewport.height() - height) / 2.0;
        let panel = Rect::new(left, top, left + width, top + height);
        let close = Rect::new(
            panel.x1 - 20.0 - slider_h,
            panel.y0 + 16.0,
            panel.x1 - 20.0,
            panel.y0 + 16.0 + slider_h,
        );
        let row_left = (panel.x0 + 20.0).min(panel.x1);
        let row_right = (panel.x1 - 20.0).max(row_left);
        let rows = [
            MediaSlider::Brightness,
            MediaSlider::Contrast,
            MediaSlider::Saturation,
        ]
        .into_iter()
        .enumerate()
        .map(|(i, which)| {
            (
                which,
                Rect::new(
                    row_left,
                    panel.y0 + 16.0 + slider_h + i as f64 * slider_h,
                    row_right,
                    panel.y0 + 16.0 + slider_h + (i + 1) as f64 * slider_h,
                ),
            )
        })
        .collect();
        Some(VideoOverlayLayout {
            viewport,
            panel,
            close,
            rows,
            progress: self.panel_motion.value().paint_opacity(),
        })
    }

    pub fn view(&self, base: &str, options: MediaLayoutOptions) -> View {
        let key = |suffix: &str| format!("{base}.{suffix}");
        let mut preview = vec![
            self.preview.clone(),
            button(
                key("overlay_play"),
                if self.state.playing {
                    "暂停"
                } else {
                    "播放"
                },
            ),
        ];
        if let Some(title) = &self.title {
            preview.push(View::text(key("title"), title.clone(), 16.0));
        }
        if self.show_adjustments {
            preview.push(button(key("adjust_panel"), "画面调整"));
        }
        let preview = View::group(key("preview"), preview);
        let actual_duration = ms(self.state.duration);
        let max = actual_duration.max(1.0);
        let mut seek = slider_view(
            key("seek"),
            "播放进度",
            ms(self.state.position).min(actual_duration),
            0.0,
            max,
            actual_duration > 0.0,
            options.slider_hit_height,
            options.rtl,
        );
        seek.layout.grow = 1.0;
        let time_row = View::group(
            key("time_row"),
            [
                View::text(
                    key("position"),
                    format_video_duration(self.state.position),
                    14.0,
                ),
                seek,
                View::text(
                    key("duration"),
                    format_video_duration(self.state.duration),
                    14.0,
                ),
            ],
        )
        .with_layout(Layout {
            direction: Direction::Row,
            ..Layout::default()
        });
        let toolbar = View::group(
            key("toolbar"),
            [
                button(
                    key("play"),
                    if self.state.playing {
                        "暂停"
                    } else {
                        "播放"
                    },
                ),
                button(
                    key("mute"),
                    if self.state.muted {
                        "取消静音"
                    } else {
                        "静音"
                    },
                ),
                slider_view(
                    key("volume"),
                    "音量",
                    self.state.volume,
                    0.0,
                    1.0,
                    true,
                    options.slider_hit_height,
                    options.rtl,
                ),
                button(key("speed"), &format_speed(self.state.playback_speed)),
                button(key("fullscreen"), "全屏"),
            ],
        )
        .with_layout(Layout {
            direction: Direction::Row,
            gap: 8.0,
            ..Layout::default()
        });
        let mut children = vec![preview, time_row, toolbar];
        if self.show_adjustments {
            children.push(button(key("adjustments"), "画面调整"));
            if self.inline_expanded {
                for which in [
                    MediaSlider::Brightness,
                    MediaSlider::Contrast,
                    MediaSlider::Saturation,
                ] {
                    children.push(self.adjustment_view(&key, which, options, "inline"));
                }
            }
        }
        View::group(base, children)
    }

    /// Positions the actual preview subtree and each actionable control in
    /// page coordinates. Hosts may use these instead of a single flow tree.
    pub fn interaction_slots(
        &self,
        base: &str,
        options: MediaLayoutOptions,
        layout: &VideoLayout,
    ) -> Vec<MediaViewSlot> {
        let key = |suffix: &str| format!("{base}.{suffix}");
        let slot = |view: View, bounds: Rect| MediaViewSlot::new(view, bounds);
        let duration = ms(self.state.duration);
        let mut slots = vec![
            slot(self.preview.clone(), layout.preview),
            slot(
                button(
                    key("overlay_play"),
                    if self.state.playing {
                        "暂停"
                    } else {
                        "播放"
                    },
                ),
                layout.overlay_play,
            ),
            slot(
                slider_view(
                    key("seek"),
                    "播放进度",
                    ms(self.state.position).min(duration),
                    0.0,
                    duration.max(1.0),
                    duration > 0.0,
                    options.slider_hit_height,
                    options.rtl,
                ),
                layout.seek,
            ),
            slot(
                button(
                    key("play"),
                    if self.state.playing {
                        "暂停"
                    } else {
                        "播放"
                    },
                ),
                layout.play,
            ),
            slot(
                button(
                    key("mute"),
                    if self.state.muted {
                        "取消静音"
                    } else {
                        "静音"
                    },
                ),
                layout.mute,
            ),
            slot(
                slider_view(
                    key("volume"),
                    "音量",
                    self.state.volume,
                    0.0,
                    1.0,
                    true,
                    options.slider_hit_height,
                    options.rtl,
                ),
                layout.volume,
            ),
            slot(
                button(key("speed"), &format_speed(self.state.playback_speed)),
                layout.speed,
            ),
            slot(button(key("fullscreen"), "全屏"), layout.fullscreen),
        ];
        if let Some(bounds) = layout.adjust_button {
            slots.push(slot(button(key("adjust_panel"), "画面调整"), bounds));
        }
        if let Some(bounds) = layout.adjustment_header {
            slots.push(slot(button(key("adjustments"), "画面调整"), bounds));
        }
        for (which, row) in &layout.adjustment_rows {
            let bounds = adjustment_slider_rect(*row);
            slots.push(slot(
                self.adjustment_view(&key, *which, options, "inline"),
                bounds,
            ));
        }
        slots
    }

    pub fn side_panel_slots(
        &self,
        base: &str,
        options: MediaLayoutOptions,
        layout: &VideoOverlayLayout,
    ) -> Vec<MediaViewSlot> {
        let key = |suffix: &str| format!("{base}.{suffix}");
        let mut slots = vec![MediaViewSlot::new(
            button(key("panel_close"), "关闭"),
            layout.close,
        )];
        for (which, row) in &layout.rows {
            slots.push(MediaViewSlot::new(
                self.adjustment_view(&key, *which, options, "panel"),
                adjustment_slider_rect(*row),
            ));
        }
        slots
    }

    /// Popup bounds and each speed item, suitable for a host overlay layer.
    pub fn speed_menu_slots(&self, base: &str, anchor: Rect, viewport: Rect) -> Vec<MediaViewSlot> {
        let Some(bounds) = self.speed_menu_bounds(anchor, viewport) else {
            return Vec::new();
        };
        Self::SPEEDS
            .into_iter()
            .enumerate()
            .map(|(i, speed)| {
                MediaViewSlot::new(
                    button(format!("{base}.speed.{i}"), &format_speed(speed)),
                    Rect::new(
                        bounds.x0,
                        bounds.y0 + i as f64 * 48.0 - self.speed_scroll,
                        bounds.x1,
                        bounds.y0 + (i + 1) as f64 * 48.0 - self.speed_scroll,
                    ),
                )
            })
            .collect()
    }
    pub fn speed_menu_bounds(&self, anchor: Rect, viewport: Rect) -> Option<Rect> {
        if !self.speed_open {
            return None;
        }
        let width = 120.0_f64.min(viewport.width().max(0.0));
        let height = (Self::SPEEDS.len() as f64 * 48.0).min(viewport.height().max(0.0));
        let x = anchor
            .x0
            .clamp(viewport.x0, (viewport.x1 - width).max(viewport.x0));
        let preferred = if anchor.y1 + height <= viewport.y1 {
            anchor.y1
        } else {
            anchor.y0 - height
        };
        let y = preferred.clamp(viewport.y0, (viewport.y1 - height).max(viewport.y0));
        Some(Rect::new(x, y, x + width, y + height))
    }

    pub fn dismiss_overlay(&mut self) -> bool {
        if self.speed_open {
            self.speed_open = false;
            true
        } else if self.side_open {
            self.side_open = false;
            true
        } else {
            false
        }
    }

    /// The host clips popup slots to `speed_menu_bounds` and forwards scroll
    /// deltas here when the viewport cannot display all six choices.
    pub fn scroll_speed_menu(&mut self, delta: f64, anchor: Rect, viewport: Rect) -> bool {
        let Some(bounds) = self.speed_menu_bounds(anchor, viewport) else {
            return false;
        };
        self.speed_scroll = (self.speed_scroll + delta).clamp(
            0.0,
            (Self::SPEEDS.len() as f64 * 48.0 - bounds.height()).max(0.0),
        );
        true
    }
    fn adjustment_view(
        &self,
        key: &impl Fn(&str) -> String,
        which: MediaSlider,
        options: MediaLayoutOptions,
        area: &str,
    ) -> View {
        let (suffix, label, value, min, max) = self.adjustment(which);
        slider_view(
            key(&format!("{area}.{suffix}")),
            label,
            value,
            min,
            max,
            true,
            options.slider_hit_height,
            options.rtl,
        )
    }
    pub fn side_panel_view(&self, base: &str, options: MediaLayoutOptions) -> Option<View> {
        if !self.show_adjustments || (!self.side_open && !self.needs_animation()) {
            return None;
        }
        let key = |suffix: &str| format!("{base}.{suffix}");
        let mut children = vec![
            View::text(key("panel_title"), "画面调整", 16.0),
            button(key("panel_close"), "关闭"),
        ];
        for which in [
            MediaSlider::Brightness,
            MediaSlider::Contrast,
            MediaSlider::Saturation,
        ] {
            children.push(self.adjustment_view(&key, which, options, "panel"));
        }
        Some(View::group(key("panel"), children))
    }
    pub fn speed_menu_view(&self, base: &str) -> Option<View> {
        if !self.speed_open {
            return None;
        }
        Some(View::group(
            format!("{base}.speed_menu"),
            Self::SPEEDS
                .into_iter()
                .enumerate()
                .map(|(i, speed)| button(format!("{base}.speed.{i}"), &format_speed(speed))),
        ))
    }

    pub fn handle_command(
        &mut self,
        base: &str,
        command: &Command,
    ) -> MediaResponse<AppVideoEvent> {
        let key = |suffix: &str| format!("{base}.{suffix}");
        if matches!(command, Command::Back) {
            return if self.dismiss_overlay() {
                MediaResponse::handled()
            } else {
                MediaResponse::ignored()
            };
        }
        match command {
            Command::Click { key: k } if *k == key("play") || *k == key("overlay_play") => {
                MediaResponse::event(AppVideoEvent::PlayPause)
            }
            Command::Click { key: k } if *k == key("mute") => {
                MediaResponse::event(AppVideoEvent::MuteChanged(!self.state.muted))
            }
            Command::Click { key: k } if *k == key("fullscreen") => {
                MediaResponse::event(AppVideoEvent::FullscreenRequested)
            }
            Command::Click { key: k } if *k == key("speed") => {
                self.speed_open = !self.speed_open;
                self.speed_scroll = 0.0;
                MediaResponse::handled()
            }
            Command::Click { key: k } if *k == key("adjust_panel") && self.show_adjustments => {
                self.side_open = true;
                MediaResponse::handled()
            }
            Command::Click { key: k } if *k == key("panel_close") && self.side_open => {
                self.side_open = false;
                MediaResponse::handled()
            }
            Command::Click { key: k } if *k == key("adjustments") && self.show_adjustments => {
                self.inline_expanded = !self.inline_expanded;
                MediaResponse::handled()
            }
            Command::Click { key: k } => {
                if self.speed_open {
                    if let Some(index) =
                        (0..Self::SPEEDS.len()).find(|i| *k == key(&format!("speed.{i}")))
                    {
                        self.speed_open = false;
                        return MediaResponse::event(AppVideoEvent::PlaybackSpeedChanged(
                            Self::SPEEDS[index],
                        ));
                    }
                }
                MediaResponse::ignored()
            }
            Command::ChangeNumber { key: k, value } if value.is_finite() => {
                if *k == key("seek") && ms(self.state.duration) > 0.0 {
                    return MediaResponse::event(AppVideoEvent::Seek(seek(
                        *value as f64,
                        self.state.duration,
                    )));
                }
                if *k == key("volume") {
                    return MediaResponse::event(AppVideoEvent::VolumeChanged(
                        (*value as f64).clamp(0.0, 1.0),
                    ));
                }
                if self.show_adjustments {
                    for which in [
                        MediaSlider::Brightness,
                        MediaSlider::Contrast,
                        MediaSlider::Saturation,
                    ] {
                        let (suffix, _, _, min, max) = self.adjustment(which);
                        if (self.inline_expanded && *k == key(&format!("inline.{suffix}")))
                            || (self.side_open && *k == key(&format!("panel.{suffix}")))
                        {
                            return MediaResponse::event(
                                self.changed(which, (*value as f64).clamp(min, max)),
                            );
                        }
                    }
                }
                MediaResponse::ignored()
            }
            _ => MediaResponse::ignored(),
        }
    }
    fn adjustment(&self, which: MediaSlider) -> (&'static str, &'static str, f64, f64, f64) {
        match which {
            MediaSlider::Brightness => ("brightness", "亮度", self.state.brightness, -1.0, 1.0),
            MediaSlider::Contrast => ("contrast", "对比度", self.state.contrast, 0.0, 2.0),
            MediaSlider::Saturation => ("saturation", "饱和度", self.state.saturation, 0.0, 2.0),
            _ => unreachable!(),
        }
    }
    fn current_slider(&self, which: MediaSlider, options: MediaLayoutOptions) -> AppSlider {
        match which {
            MediaSlider::Seek => slider(
                ms(self.state.position).min(ms(self.state.duration)),
                0.0,
                ms(self.state.duration).max(1.0),
                ms(self.state.duration) > 0.0,
                "播放进度",
                options,
            ),
            MediaSlider::Volume => slider(self.state.volume, 0.0, 1.0, true, "音量", options),
            _ => {
                let (_, label, value, min, max) = self.adjustment(which);
                slider(value, min, max, self.show_adjustments, label, options)
            }
        }
    }
    fn changed(&self, which: MediaSlider, value: f64) -> AppVideoEvent {
        match which {
            MediaSlider::Seek => AppVideoEvent::Seek(seek(value, self.state.duration)),
            MediaSlider::Volume => AppVideoEvent::VolumeChanged(value),
            MediaSlider::Brightness => AppVideoEvent::BrightnessChanged(value),
            MediaSlider::Contrast => AppVideoEvent::ContrastChanged(value),
            MediaSlider::Saturation => AppVideoEvent::SaturationChanged(value),
        }
    }
    pub fn slider_down(
        &mut self,
        which: MediaSlider,
        point: Point,
        bounds: Rect,
        options: MediaLayoutOptions,
    ) -> MediaResponse<AppVideoEvent> {
        let mut slider = self.current_slider(which, options);
        let out = slider.pointer_down(point.x, point.y, bounds);
        if !slider.is_dragging() {
            return MediaResponse::ignored();
        }
        self.dragging = Some((which, slider));
        out.changed.map_or_else(MediaResponse::handled, |v| {
            MediaResponse::event(self.changed(which, v))
        })
    }
    pub fn slider_move(&mut self, point: Point, bounds: Rect) -> MediaResponse<AppVideoEvent> {
        let Some((which, slider)) = &mut self.dragging else {
            return MediaResponse::ignored();
        };
        let which = *which;
        let value = slider.pointer_move(point.x, bounds).changed;
        value.map_or_else(MediaResponse::handled, |v| {
            MediaResponse::event(self.changed(which, v))
        })
    }
    pub fn slider_up(&mut self) -> bool {
        if let Some((_, mut slider)) = self.dragging.take() {
            slider.pointer_up();
            true
        } else {
            false
        }
    }
    pub fn slider_key(
        &self,
        which: MediaSlider,
        key: SliderKey,
        options: MediaLayoutOptions,
    ) -> MediaResponse<AppVideoEvent> {
        self.current_slider(which, options)
            .key(key)
            .map_or_else(MediaResponse::handled, |v| {
                MediaResponse::event(self.changed(which, v))
            })
    }

    /// The preview painter receives actual 16:9 bounds and the color matrix;
    /// native surface hosts can instead use those values with their compositor.
    pub fn paint(
        &self,
        scene: &mut Scene,
        layout: &VideoLayout,
        colors: &MediaColors,
        options: MediaLayoutOptions,
        measure: &mut StyledTextMeasure<'_>,
        mut preview: impl FnMut(&mut Scene, Rect, [f64; 20]),
        mut icon: impl FnMut(&mut Scene, MediaIcon, Rect, Color),
    ) {
        let caption = scaled(options.typography.body_medium, options.text_scale);
        scene.push_clip(layout.bounds);
        scene.fill_rect(layout.preview, 0.0, colors.inverse_surface);
        scene.push_clip(layout.preview);
        preview(scene, layout.preview, self.state.color_matrix());
        paint_icon_button(
            scene,
            layout.overlay_play,
            if self.state.playing {
                MediaIcon::Pause
            } else {
                MediaIcon::Play
            },
            colors.on_primary_container,
            Some(colors.primary_container),
            36.0,
            &mut icon,
        );
        if let Some(rect) = layout.adjust_button {
            paint_icon_button(
                scene,
                rect,
                MediaIcon::Tune,
                colors.on_primary_container,
                Some(colors.primary_container),
                24.0,
                &mut icon,
            );
        }
        if let (Some(rect), Some(title)) = (layout.title, self.title.as_deref()) {
            paint_text(
                scene,
                rect,
                title,
                scaled(options.typography.title_medium, options.text_scale),
                colors.on_inverse_surface,
                measure,
                0.0,
                true,
            );
        }
        scene.pop_clip();
        let duration = ms(self.state.duration);
        let position = ms(self.state.position).min(duration);
        paint_text(
            scene,
            layout.position,
            &format_video_duration(self.state.position),
            caption,
            colors.on_surface,
            measure,
            0.0,
            false,
        );
        paint_slider(
            scene,
            layout.seek,
            position,
            0.0,
            duration.max(1.0),
            duration > 0.0,
            "播放进度",
            &format_video_duration(seek(position, self.state.duration)),
            colors,
            options,
            measure,
        );
        paint_text(
            scene,
            layout.duration,
            &format_video_duration(self.state.duration),
            caption,
            colors.on_surface,
            measure,
            1.0,
            false,
        );
        paint_icon_button(
            scene,
            layout.play,
            if self.state.playing {
                MediaIcon::Pause
            } else {
                MediaIcon::Play
            },
            colors.on_primary_container,
            Some(colors.primary_container),
            24.0,
            &mut icon,
        );
        paint_icon_button(
            scene,
            layout.mute,
            if self.state.muted || self.state.volume == 0.0 {
                MediaIcon::VolumeOff
            } else {
                MediaIcon::VolumeUp
            },
            colors.on_surface,
            None,
            24.0,
            &mut icon,
        );
        paint_slider(
            scene,
            layout.volume,
            self.state.volume,
            0.0,
            1.0,
            true,
            "音量",
            &format!("{:.0}", (self.state.volume * 100.0).round()),
            colors,
            options,
            measure,
        );
        let speed_icon = Rect::new(
            layout.speed.x0 + 12.0,
            layout.speed.center().y - 10.0,
            layout.speed.x0 + 32.0,
            layout.speed.center().y + 10.0,
        );
        icon(scene, MediaIcon::Speed, speed_icon, colors.on_surface);
        paint_text(
            scene,
            Rect::new(
                speed_icon.x1 + 6.0,
                layout.speed.y0,
                layout.speed.x1 - 12.0,
                layout.speed.y1,
            ),
            &format_speed(self.state.playback_speed),
            caption,
            colors.on_surface,
            measure,
            0.0,
            false,
        );
        paint_icon_button(
            scene,
            layout.fullscreen,
            MediaIcon::Fullscreen,
            colors.on_surface,
            None,
            24.0,
            &mut icon,
        );
        if let Some(rect) = layout.adjustment_header {
            icon(
                scene,
                MediaIcon::Tune,
                Rect::new(
                    rect.x0,
                    rect.center().y - 12.0,
                    rect.x0 + 24.0,
                    rect.center().y + 12.0,
                ),
                colors.on_surface_variant,
            );
            let text = Rect::new(rect.x0 + 40.0, rect.y0, rect.x1, rect.y0 + 32.0);
            let subtitle = Rect::new(rect.x0 + 40.0, rect.y0 + 30.0, rect.x1, rect.y1);
            paint_text(
                scene,
                text,
                "画面调整",
                caption,
                colors.on_surface,
                measure,
                0.0,
                true,
            );
            paint_text(
                scene,
                subtitle,
                "亮度、对比度、饱和度",
                caption,
                colors.on_surface_variant,
                measure,
                0.0,
                true,
            );
        }
        self.paint_adjustment_rows(scene, &layout.adjustment_rows, colors, options, measure);
        scene.pop_clip();
    }
    fn paint_adjustment_rows(
        &self,
        scene: &mut Scene,
        rows: &[(MediaSlider, Rect)],
        colors: &MediaColors,
        options: MediaLayoutOptions,
        measure: &mut StyledTextMeasure<'_>,
    ) {
        let style = scaled(options.typography.body_medium, options.text_scale);
        for (which, rect) in rows {
            let (_, label, value, min, max) = self.adjustment(*which);
            let label_rect = Rect::new(rect.x0, rect.y0, (rect.x0 + 72.0).min(rect.x1), rect.y1);
            let value_rect = Rect::new(
                (rect.x1 - 52.0).max(label_rect.x1),
                rect.y0,
                rect.x1,
                rect.y1,
            );
            let slider_rect = Rect::new(
                label_rect.x1,
                rect.y0,
                value_rect.x0.max(label_rect.x1),
                rect.y1,
            );
            let display = format!("{:.0}%", (value * 100.0).round());
            paint_text(
                scene,
                label_rect,
                label,
                style,
                colors.on_surface,
                measure,
                0.0,
                false,
            );
            paint_slider(
                scene,
                slider_rect,
                value,
                min,
                max,
                true,
                label,
                &display,
                colors,
                options,
                measure,
            );
            paint_text(
                scene,
                value_rect,
                &display,
                style,
                colors.on_surface,
                measure,
                1.0,
                false,
            );
        }
    }
    pub fn paint_side_panel(
        &self,
        scene: &mut Scene,
        layout: &VideoOverlayLayout,
        colors: &MediaColors,
        options: MediaLayoutOptions,
        measure: &mut StyledTextMeasure<'_>,
        icon: impl FnMut(&mut Scene, MediaIcon, Rect, Color),
    ) {
        self.paint_side_panel_with_metrics(
            scene,
            layout,
            colors,
            options,
            Default::default(),
            measure,
            icon,
        );
    }

    pub fn paint_side_panel_with_metrics(
        &self,
        scene: &mut Scene,
        layout: &VideoOverlayLayout,
        colors: &MediaColors,
        options: MediaLayoutOptions,
        metrics: crate::consistent_size::AppConsistentSize,
        measure: &mut StyledTextMeasure<'_>,
        mut icon: impl FnMut(&mut Scene, MediaIcon, Rect, Color),
    ) {
        scene.push_clip(layout.viewport);
        scene.fill_rect(
            layout.viewport,
            0.0,
            Color::rgb(0, 0, 0).with_alpha(layout.scrim_alpha() as f32),
        );
        scene.fill_path(adjustment_outline(layout.panel), colors.surface);
        if layout.close.height() <= 32. {
            adjustment_text(
                scene,
                "画面调整",
                Point::new(layout.panel.x0 + 20., layout.close.center().y),
                true,
                options.text_scale,
                colors.on_surface,
            );
            paint_icon_button(
                scene,
                layout.close,
                MediaIcon::Close,
                colors.on_surface_variant,
                None,
                24.,
                &mut icon,
            );
            for (which, row) in &layout.rows {
                let (_, label, value, min, max) = self.adjustment(*which);
                let display = format!("{:.0}%", (value * 100.).round());
                adjustment_row(
                    scene,
                    layout.panel,
                    adjustment_slider_rect(*row),
                    slider(value, min, max, true, label, options),
                    &display,
                    &colors.slider,
                    colors.on_surface,
                    metrics,
                    options.text_scale,
                    measure,
                );
            }
        } else {
            let style = scaled(options.typography.title_medium, options.text_scale);
            let title = Rect::new(
                layout.panel.x0 + 20.0,
                layout.panel.y0 + 16.0,
                layout.close.x0,
                layout.close.y1,
            );
            paint_text(
                scene,
                title,
                "画面调整",
                style,
                colors.on_surface,
                measure,
                0.0,
                true,
            );
            paint_icon_button(
                scene,
                layout.close,
                MediaIcon::Close,
                colors.on_surface,
                None,
                24.0,
                &mut icon,
            );
            self.paint_adjustment_rows(scene, &layout.rows, colors, options, measure);
        }
        scene.pop_clip();
    }

    pub fn paint_speed_menu(
        &self,
        scene: &mut Scene,
        anchor: Rect,
        viewport: Rect,
        colors: &MediaColors,
        options: MediaLayoutOptions,
        measure: &mut StyledTextMeasure<'_>,
    ) {
        let Some(bounds) = self.speed_menu_bounds(anchor, viewport) else {
            return;
        };
        scene.shadow(bounds, 8.0, 6.0, Color::rgb(0, 0, 0).with_alpha(0.32));
        scene.fill_rect(bounds, 8.0, colors.surface);
        scene.push_clip(bounds);
        let style = scaled(options.typography.body_medium, options.text_scale);
        for (i, speed) in Self::SPEEDS.into_iter().enumerate() {
            let row_left = (bounds.x0 + 12.0).min(bounds.x1);
            let row_right = (bounds.x1 - 12.0).max(row_left);
            let row = Rect::new(
                row_left,
                bounds.y0 + i as f64 * 48.0 - self.speed_scroll,
                row_right,
                bounds.y0 + (i + 1) as f64 * 48.0 - self.speed_scroll,
            );
            paint_text(
                scene,
                row,
                &format_speed(speed),
                style,
                colors.on_surface,
                measure,
                0.0,
                false,
            );
        }
        scene.pop_clip();
    }
}

fn adjustment_slider_rect(row: Rect) -> Rect {
    let left = (row.x0 + 72.0).min(row.x1);
    let right = (row.x1 - 52.0).max(left);
    Rect::new(left, row.y0, right, row.y1)
}

fn format_speed(speed: f64) -> String {
    let mut value = format!("{speed:.2}");
    while value.ends_with('0') && !value.ends_with(".0") {
        value.pop();
    }
    format!("{value}×")
}

#[test]
fn adjustment_panel_survives_exit_overshoot() {
    let mut video = AppVideoPlayer::new(Default::default(), View::group("preview", [])).unwrap();
    let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
    let options = MediaLayoutOptions::default();
    video.side_open = true;
    video.advance(Duration::from_secs(1), false);
    video.side_open = false;
    video.advance(Duration::from_millis(260), false);
    let panel = video.overlay_geometry(viewport, options).unwrap();
    assert!(panel.panel.x0 > viewport.x1);
    assert!((0.0..=1.0).contains(&panel.progress));
    assert!(video.side_panel_view("video", options).is_some());
    video.advance(Duration::from_secs(1), false);
    assert!(video.overlay_geometry(viewport, options).is_none());
}
