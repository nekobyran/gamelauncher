use std::time::Duration;

use ui_core::{ColorRole, Command, Direction, Layout, View, Widget};
use ui_render::{Point, Rect, Scene, Shape};

use crate::controls::{AppSlider, AppSwitch, SliderKey, StyledTextMeasure};

use super::common::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AppMusicRepeatMode {
    #[default]
    Off,
    All,
    One,
}
impl AppMusicRepeatMode {
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Off,
        }
    }
    pub fn tooltip(self) -> &'static str {
        match self {
            Self::Off => "循环关闭",
            Self::All => "列表循环",
            Self::One => "单曲循环",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AppMusicPlayerState {
    pub title: String,
    pub artist: String,
    pub position: Duration,
    pub duration: Duration,
    pub playing: bool,
    pub volume: f64,
    pub shuffle: bool,
    pub repeat_mode: AppMusicRepeatMode,
}
impl AppMusicPlayerState {
    pub fn new(title: impl Into<String>, artist: impl Into<String>, duration: Duration) -> Self {
        Self {
            title: title.into(),
            artist: artist.into(),
            position: Duration::ZERO,
            duration,
            playing: false,
            volume: 1.0,
            shuffle: false,
            repeat_mode: AppMusicRepeatMode::Off,
        }
    }
    pub fn validate(&self) -> Result<(), &'static str> {
        if !self.volume.is_finite() || !(0.0..=1.0).contains(&self.volume) {
            return Err("volume must be in 0..=1");
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum AppMusicEvent {
    PlayPause,
    Previous,
    Next,
    Seek(Duration),
    VolumeChanged(f64),
    ShuffleChanged(bool),
    RepeatModeChanged(AppMusicRepeatMode),
    OpenPlaylist,
}

/// A host implementation dispatches only explicit user events and returns
/// playback errors directly; state snapshots are fed back through `set_state`.
pub trait AppMusicPlaybackHost {
    type Error;
    fn dispatch(&mut self, event: AppMusicEvent) -> Result<(), Self::Error>;
}

#[derive(Clone, Debug)]
pub struct MusicLayout {
    pub bounds: Rect,
    pub cover: Rect,
    pub controls: Rect,
    pub title: Rect,
    pub artist: Rect,
    pub seek: Rect,
    pub position: Rect,
    pub duration: Rect,
    pub shuffle: Rect,
    pub previous: Rect,
    pub play: Rect,
    pub next: Rect,
    pub repeat: Rect,
    pub volume_down: Rect,
    pub volume: Rect,
    pub volume_up: Rect,
    pub playlist: Option<Rect>,
    pub horizontal: bool,
    pub preferred_height: f64,
}

#[derive(Clone, Debug)]
pub struct AppMusicPlayer {
    state: AppMusicPlayerState,
    pub cover: View,
    pub playlist_enabled: bool,
    dragging: Option<(MediaSlider, AppSlider)>,
}

impl AppMusicPlayer {
    pub(crate) const ROW_MIN_INNER_WIDTH: f64 = 680.0;
    pub(crate) const ROW_COVER_SIZE: f64 = 220.0;
    pub(crate) const COLUMN_COVER_MAX_SIZE: f64 = 320.0;

    pub fn new(state: AppMusicPlayerState, cover: View) -> Result<Self, &'static str> {
        state.validate()?;
        Ok(Self {
            state,
            cover,
            playlist_enabled: false,
            dragging: None,
        })
    }
    pub fn state(&self) -> &AppMusicPlayerState {
        &self.state
    }
    pub fn set_state(&mut self, state: AppMusicPlayerState) -> Result<(), &'static str> {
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
        format!("音乐播放器：{}，{}", self.state.title, self.state.artist)
    }

    pub fn geometry(
        &self,
        bounds: Rect,
        options: MediaLayoutOptions,
        measure: &mut StyledTextMeasure<'_>,
    ) -> MusicLayout {
        let inner_width = (bounds.width() - 36.0).max(0.0);
        let horizontal = inner_width >= Self::ROW_MIN_INNER_WIDTH;
        let title_style = scaled(options.typography.headline_small, options.text_scale);
        let artist_style = scaled(options.typography.body_large, options.text_scale);
        let caption_style = scaled(options.typography.body_medium, options.text_scale);
        let title_h = measure(&self.state.title, title_style).height;
        let artist_h = measure(&self.state.artist, artist_style).height;
        let time_h = measure("00:00", caption_style).height;
        let slider_h = options.slider_hit_height.max(options.slider_track_height);
        let controls_h = title_h
            + 4.0
            + artist_h
            + 18.0
            + slider_h
            + time_h
            + 12.0
            + 48.0
            + 14.0
            + slider_h.max(48.0);
        let cover_side = if horizontal {
            Self::ROW_COVER_SIZE
        } else {
            inner_width.min(Self::COLUMN_COVER_MAX_SIZE)
        };
        let content_h = if horizontal {
            controls_h.max(cover_side)
        } else {
            cover_side + 18.0 + controls_h
        };
        let preferred_height = content_h + 36.0;
        let top = bounds.y0 + 18.0;
        let (cover, controls_x, controls_width, controls_y) = if horizontal {
            (
                Rect::new(
                    bounds.x0 + 18.0,
                    top + (content_h - cover_side) / 2.0,
                    bounds.x0 + 18.0 + cover_side,
                    top + (content_h + cover_side) / 2.0,
                ),
                bounds.x0 + 18.0 + cover_side + 24.0,
                (inner_width - cover_side - 24.0).max(0.0),
                top + (content_h - controls_h) / 2.0,
            )
        } else {
            let x = bounds.x0 + (bounds.width() - cover_side) / 2.0;
            (
                Rect::new(x, top, x + cover_side, top + cover_side),
                bounds.x0 + 18.0,
                inner_width,
                top + cover_side + 18.0,
            )
        };
        let controls = Rect::new(
            controls_x,
            controls_y,
            controls_x + controls_width,
            controls_y + controls_h,
        );
        let mut y = controls_y;
        let title = Rect::new(controls_x, y, controls.x1, y + title_h);
        y += title_h + 4.0;
        let artist = Rect::new(controls_x, y, controls.x1, y + artist_h);
        y += artist_h + 18.0;
        let seek_rect = Rect::new(controls_x, y, controls.x1, y + slider_h);
        y += slider_h;
        let caption_left = (controls_x + 8.0).min(controls.x1);
        let caption_right = (controls.x1 - 8.0).max(caption_left);
        let position = Rect::new(caption_left, y, caption_right, y + time_h);
        let duration = position;
        y += time_h + 12.0;
        let x = (controls.x0 + controls.x1 - 252.0) / 2.0;
        let make = |x: f64| Rect::new(x, y, x + 48.0, y + 48.0);
        let shuffle = make(x);
        let previous = make(x + 48.0);
        let play = make(x + 102.0);
        let next = make(x + 156.0);
        let repeat = make(x + 204.0);
        y += 48.0 + 14.0;
        let row_h = slider_h.max(48.0);
        let row_y = y + (row_h - 24.0) / 2.0;
        let volume_down = Rect::new(
            controls.x0,
            row_y,
            (controls.x0 + 24.0).min(controls.x1),
            row_y + 24.0,
        );
        let playlist = self.playlist_enabled.then(|| {
            Rect::new(
                (controls.x1 - 48.0).max(controls.x0),
                y + (row_h - 48.0) / 2.0,
                controls.x1,
                y + (row_h + 48.0) / 2.0,
            )
        });
        let right = if self.playlist_enabled {
            (controls.x1 - 56.0).max(controls.x0)
        } else {
            controls.x1
        };
        let volume_up = Rect::new((right - 24.0).max(controls.x0), row_y, right, row_y + 24.0);
        let volume = Rect::new(
            volume_down.x1,
            y + (row_h - slider_h) / 2.0,
            volume_up.x0.max(volume_down.x1),
            y + (row_h + slider_h) / 2.0,
        );
        MusicLayout {
            bounds,
            cover,
            controls,
            title,
            artist,
            seek: seek_rect,
            position,
            duration,
            shuffle,
            previous,
            play,
            next,
            repeat,
            volume_down,
            volume,
            volume_up,
            playlist,
            horizontal,
            preferred_height,
        }
    }

    /// Measure the text with the host renderer before building the semantic tree.
    pub fn view_measured(
        &self,
        base: &str,
        bounds: Rect,
        options: MediaLayoutOptions,
        measure: &mut StyledTextMeasure<'_>,
    ) -> View {
        let geometry = self.geometry(bounds, options, measure);
        self.view(base, options, &geometry)
    }

    /// Semantic tree. The host positions the outer view using `geometry` and
    /// mounts `cover` as the actual user-provided artwork subtree.
    pub fn view(&self, base: &str, options: MediaLayoutOptions, geometry: &MusicLayout) -> View {
        let key = |suffix: &str| format!("{base}.{suffix}");
        let actual_duration = ms(self.state.duration);
        let seek_max = actual_duration.max(1.0);
        let seek_view = slider_view(
            key("seek"),
            "播放进度",
            ms(self.state.position).min(actual_duration),
            0.0,
            seek_max,
            actual_duration > 0.0,
            options.slider_hit_height,
            options.rtl,
        );
        let captions = View::group(
            key("times"),
            [
                View::text(
                    key("position"),
                    format_music_duration(self.state.position),
                    14.0,
                ),
                View::text(
                    key("duration"),
                    format_music_duration(self.state.duration),
                    14.0,
                ),
            ],
        )
        .with_layout(Layout {
            direction: Direction::Row,
            ..Layout::default()
        });
        let shuffle = AppSwitch::new("随机播放", self.state.shuffle).labeled_view(key("shuffle"));
        let buttons = View::group(
            key("buttons"),
            [
                shuffle,
                button(key("previous"), "上一首"),
                button(
                    key("play"),
                    if self.state.playing {
                        "暂停"
                    } else {
                        "播放"
                    },
                ),
                button(key("next"), "下一首"),
                button(key("repeat"), self.state.repeat_mode.tooltip()),
            ],
        )
        .with_layout(Layout {
            direction: Direction::Row,
            ..Layout::default()
        });
        let mut volume_slider = slider_view(
            key("volume"),
            "音量",
            self.state.volume,
            0.0,
            1.0,
            true,
            options.slider_hit_height,
            options.rtl,
        );
        volume_slider.layout.grow = 1.0;
        let mut volume = vec![volume_slider];
        if self.playlist_enabled {
            volume.push(button(key("playlist"), "播放列表"));
        }
        let controls = View::group(
            key("controls"),
            [
                View::text(key("title"), self.state.title.clone(), 24.0),
                View::text(key("artist"), self.state.artist.clone(), 16.0),
                seek_view,
                captions,
                buttons,
                View::group(key("volume_row"), volume).with_layout(Layout {
                    direction: Direction::Row,
                    ..Layout::default()
                }),
            ],
        )
        .with_layout(Layout {
            grow: 1.0,
            ..Layout::default()
        });
        let cover = View::group(key("cover"), [self.cover.clone()]).with_layout(Layout {
            width: Some(geometry.cover.width() as f32),
            height: Some(geometry.cover.height() as f32),
            ..Layout::default()
        });
        View::new(
            base,
            Widget::Surface {
                color: ColorRole::SurfaceContainerLow,
                radius: 20.0,
            },
        )
        .with_layout(Layout {
            padding: 18.0,
            direction: if geometry.horizontal {
                Direction::Row
            } else {
                Direction::Column
            },
            gap: if geometry.horizontal { 24.0 } else { 18.0 },
            ..Layout::default()
        })
        .with_children([cover, controls])
    }

    /// Independently mount these nodes at their bounds when the host needs
    /// exact hit targets or a native artwork surface over a custom Scene.
    pub fn interaction_slots(
        &self,
        base: &str,
        options: MediaLayoutOptions,
        layout: &MusicLayout,
    ) -> Vec<MediaViewSlot> {
        let key = |suffix: &str| format!("{base}.{suffix}");
        let slot = |view: View, bounds: Rect| MediaViewSlot::new(view, bounds);
        let duration = ms(self.state.duration);
        let mut slots = vec![
            slot(self.cover.clone(), layout.cover),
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
                AppSwitch::new("随机播放", self.state.shuffle).labeled_view(key("shuffle")),
                layout.shuffle,
            ),
            slot(button(key("previous"), "上一首"), layout.previous),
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
            slot(button(key("next"), "下一首"), layout.next),
            slot(
                button(key("repeat"), self.state.repeat_mode.tooltip()),
                layout.repeat,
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
        ];
        if let Some(bounds) = layout.playlist {
            slots.push(slot(button(key("playlist"), "播放列表"), bounds));
        }
        slots
    }

    pub fn handle_command(
        &mut self,
        base: &str,
        command: &Command,
    ) -> MediaResponse<AppMusicEvent> {
        let key = |suffix: &str| format!("{base}.{suffix}");
        match command {
            Command::Click { key: k } if *k == key("play") => {
                MediaResponse::event(AppMusicEvent::PlayPause)
            }
            Command::Click { key: k } if *k == key("previous") => {
                MediaResponse::event(AppMusicEvent::Previous)
            }
            Command::Click { key: k } if *k == key("next") => {
                MediaResponse::event(AppMusicEvent::Next)
            }
            Command::Click { key: k } if *k == key("shuffle") => {
                MediaResponse::event(AppMusicEvent::ShuffleChanged(!self.state.shuffle))
            }
            Command::ChangeBool { key: k, value } if *k == key("shuffle") => {
                MediaResponse::event(AppMusicEvent::ShuffleChanged(*value))
            }
            Command::Click { key: k } if *k == key("repeat") => MediaResponse::event(
                AppMusicEvent::RepeatModeChanged(self.state.repeat_mode.next()),
            ),
            Command::Click { key: k } if *k == key("playlist") && self.playlist_enabled => {
                MediaResponse::event(AppMusicEvent::OpenPlaylist)
            }
            Command::ChangeNumber { key: k, value }
                if *k == key("seek") && ms(self.state.duration) > 0.0 && value.is_finite() =>
            {
                MediaResponse::event(AppMusicEvent::Seek(seek(
                    *value as f64,
                    self.state.duration,
                )))
            }
            Command::ChangeNumber { key: k, value } if *k == key("volume") && value.is_finite() => {
                MediaResponse::event(AppMusicEvent::VolumeChanged(
                    (*value as f64).clamp(0.0, 1.0),
                ))
            }
            _ => MediaResponse::ignored(),
        }
    }
    fn current_slider(&self, which: MediaSlider, options: MediaLayoutOptions) -> Option<AppSlider> {
        match which {
            MediaSlider::Seek => Some(slider(
                ms(self.state.position).min(ms(self.state.duration)),
                0.0,
                ms(self.state.duration).max(1.0),
                ms(self.state.duration) > 0.0,
                "播放进度",
                options,
            )),
            MediaSlider::Volume => Some(slider(self.state.volume, 0.0, 1.0, true, "音量", options)),
            _ => None,
        }
    }
    fn changed(&self, which: MediaSlider, value: f64) -> AppMusicEvent {
        match which {
            MediaSlider::Seek => AppMusicEvent::Seek(seek(value, self.state.duration)),
            MediaSlider::Volume => AppMusicEvent::VolumeChanged(value),
            _ => unreachable!(),
        }
    }
    /// Optional precise AppSlider pointer routing for hosts using the custom
    /// paint path. Do not also route the same gesture through `UiTree`.
    pub fn slider_down(
        &mut self,
        which: MediaSlider,
        point: Point,
        bounds: Rect,
        options: MediaLayoutOptions,
    ) -> MediaResponse<AppMusicEvent> {
        let Some(mut slider) = self.current_slider(which, options) else {
            return MediaResponse::ignored();
        };
        let out = slider.pointer_down(point.x, point.y, bounds);
        if !slider.is_dragging() {
            return MediaResponse::ignored();
        }
        self.dragging = Some((which, slider));
        out.changed.map_or_else(MediaResponse::handled, |value| {
            MediaResponse::event(self.changed(which, value))
        })
    }
    pub fn slider_move(&mut self, point: Point, bounds: Rect) -> MediaResponse<AppMusicEvent> {
        let Some((which, slider)) = &mut self.dragging else {
            return MediaResponse::ignored();
        };
        let which = *which;
        let changed = slider.pointer_move(point.x, bounds).changed;
        changed.map_or_else(MediaResponse::handled, |value| {
            MediaResponse::event(self.changed(which, value))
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
    ) -> MediaResponse<AppMusicEvent> {
        let Some(mut slider) = self.current_slider(which, options) else {
            return MediaResponse::ignored();
        };
        slider
            .key(key)
            .map_or_else(MediaResponse::handled, |value| {
                MediaResponse::event(self.changed(which, value))
            })
    }

    /// User artwork and icon painters receive real slot bounds; they are never
    /// replaced with a fabricated image or icon.
    pub fn paint(
        &self,
        scene: &mut Scene,
        layout: &MusicLayout,
        colors: &MediaColors,
        options: MediaLayoutOptions,
        measure: &mut StyledTextMeasure<'_>,
        mut cover: impl FnMut(&mut Scene, Rect),
        mut icon: impl FnMut(&mut Scene, MediaIcon, Rect, ui_render::Color),
    ) {
        scene.fill_rect(layout.bounds, 20.0, colors.surface_low);
        scene.push_clip_path(layout.bounds.to_rounded_rect(20.0).to_path(0.1));
        scene.push_clip_path(layout.cover.to_rounded_rect(16.0).to_path(0.1));
        cover(scene, layout.cover);
        scene.pop_clip();
        let headline = scaled(options.typography.headline_small, options.text_scale);
        let body = scaled(options.typography.body_large, options.text_scale);
        let caption = scaled(options.typography.body_medium, options.text_scale);
        paint_text(
            scene,
            layout.title,
            &self.state.title,
            headline,
            colors.on_surface,
            measure,
            0.0,
            true,
        );
        paint_text(
            scene,
            layout.artist,
            &self.state.artist,
            body,
            colors.on_surface_variant,
            measure,
            0.0,
            true,
        );
        let duration = ms(self.state.duration);
        let position = ms(self.state.position).min(duration);
        let display = format_music_duration(seek(position, self.state.duration));
        paint_slider(
            scene,
            layout.seek,
            position,
            0.0,
            duration.max(1.0),
            duration > 0.0,
            "播放进度",
            &display,
            colors,
            options,
            measure,
        );
        paint_text(
            scene,
            layout.position,
            &format_music_duration(self.state.position),
            caption,
            colors.on_surface,
            measure,
            0.0,
            false,
        );
        paint_text(
            scene,
            layout.duration,
            &format_music_duration(self.state.duration),
            caption,
            colors.on_surface,
            measure,
            1.0,
            false,
        );
        paint_icon_button(
            scene,
            layout.shuffle,
            if self.state.shuffle {
                MediaIcon::ShuffleSelected
            } else {
                MediaIcon::Shuffle
            },
            if self.state.shuffle {
                colors.primary
            } else {
                colors.on_surface_variant
            },
            None,
            24.0,
            &mut icon,
        );
        paint_icon_button(
            scene,
            layout.previous,
            MediaIcon::Previous,
            colors.on_surface,
            None,
            30.0,
            &mut icon,
        );
        paint_icon_button(
            scene,
            layout.play,
            if self.state.playing {
                MediaIcon::Pause
            } else {
                MediaIcon::Play
            },
            colors.on_primary,
            Some(colors.primary),
            36.0,
            &mut icon,
        );
        paint_icon_button(
            scene,
            layout.next,
            MediaIcon::Next,
            colors.on_surface,
            None,
            30.0,
            &mut icon,
        );
        paint_icon_button(
            scene,
            layout.repeat,
            if self.state.repeat_mode == AppMusicRepeatMode::One {
                MediaIcon::RepeatOne
            } else {
                MediaIcon::Repeat
            },
            if self.state.repeat_mode == AppMusicRepeatMode::Off {
                colors.on_surface_variant
            } else {
                colors.primary
            },
            None,
            24.0,
            &mut icon,
        );
        icon(
            scene,
            MediaIcon::VolumeDown,
            layout.volume_down,
            colors.on_surface_variant,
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
        icon(
            scene,
            MediaIcon::VolumeUp,
            layout.volume_up,
            colors.on_surface_variant,
        );
        if let Some(rect) = layout.playlist {
            paint_icon_button(
                scene,
                rect,
                MediaIcon::Playlist,
                colors.on_surface,
                None,
                24.0,
                &mut icon,
            );
        }
        scene.pop_clip();
    }
}
