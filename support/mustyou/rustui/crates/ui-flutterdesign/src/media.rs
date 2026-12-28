//! Controlled music and video player views, independently expressed from the
//! current local FlutterDesign source. That local source reserves all rights;
//! the published <https://github.com/nekobyran/flutter-design> revision
//! `9f282bf034600a51b8f2a01bbfef5c231a0c6e96` is Apache-2.0. Playback,
//! decoding, source selection, errors and media-session lifetime belong to the
//! host. These views never open a network connection or assume playback worked.

mod common;
mod music;
mod video;

pub use common::*;
pub use music::*;
pub use video::*;

#[test]
fn player_seek_uses_whole_milliseconds_and_releases_invalid_drag() {
    use std::time::Duration;
    use ui_core::{Command, View};
    use ui_render::{Point, Rect};
    let duration = Duration::from_micros(10_999_999);
    let mut music = AppMusicPlayer::new(
        AppMusicPlayerState::new("曲目", "演奏者", duration),
        View::group("cover", []),
    )
    .unwrap();
    let mut video = AppVideoPlayer::new(
        AppVideoPlayerState {
            duration,
            ..Default::default()
        },
        View::group("preview", []),
    )
    .unwrap();
    let command = Command::ChangeNumber {
        key: "player.seek".into(),
        value: 11_000.0,
    };
    let end = Duration::from_millis(10_999);
    assert_eq!(
        music.handle_command("player", &command).event,
        Some(AppMusicEvent::Seek(end))
    );
    assert_eq!(
        video.handle_command("player", &command).event,
        Some(AppVideoEvent::Seek(end))
    );
    let bounds = Rect::new(0.0, 0.0, 240.0, 48.0);
    let point = Point::new(80.0, 24.0);
    let options = MediaLayoutOptions::default();
    assert!(
        music
            .slider_down(MediaSlider::Seek, point, bounds, options)
            .handled
    );
    assert!(
        video
            .slider_down(MediaSlider::Seek, point, bounds, options)
            .handled
    );
    let short = Duration::from_micros(999);
    music
        .set_state(AppMusicPlayerState::new("下一曲", "演奏者", short))
        .unwrap();
    video
        .set_state(AppVideoPlayerState {
            duration: short,
            ..Default::default()
        })
        .unwrap();
    assert!(!music.slider_move(Point::new(220.0, 24.0), bounds).handled);
    assert!(!video.slider_move(Point::new(220.0, 24.0), bounds).handled);
    assert!(!music.handle_command("player", &command).handled);
    assert!(!video.handle_command("player", &command).handled);
}
