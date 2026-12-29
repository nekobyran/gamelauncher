//! Material Icons font subset from the Flutter 3.47.8 SDK, CC BY 4.0.
//! See assets/MaterialIcons-NOTICE.txt and MaterialIcons-LICENSE.txt.

use std::sync::OnceLock;
use ui_core::MaterialIcon;
use ui_render::{Affine, Color, Font, Rect, Scene};

/// Paint a bundled Material glyph inside a host-owned scene slot.
pub fn draw(
    scene: &mut Scene,
    bounds: Rect,
    icon: MaterialIcon,
    size: f32,
    color: Color,
    rtl: bool,
) {
    static FONT: OnceLock<Font> = OnceLock::new();
    let font = FONT.get_or_init(|| {
        Font::from_bytes(
            include_bytes!("../assets/MaterialIcons-Subset.otf").to_vec(),
            0,
        )
        .expect("bundled Material Icons font")
    });
    let glyph = font
        .glyph_id(codepoint(icon))
        .expect("bundled Material Icons glyph");
    let size = f64::from(size).min(bounds.width()).min(bounds.height());
    if size <= 0.0 {
        return;
    }
    let origin = bounds.center() - (size * 0.5, size * 0.5);
    let ascent = f64::from(font.ascent(size as f32));
    if rtl
        && matches!(
            icon,
            MaterialIcon::ArrowBackRounded | MaterialIcon::ArrowBack
        )
    {
        scene.push_transform(
            Affine::translate((origin.x + size, origin.y)) * Affine::scale_non_uniform(-1.0, 1.0),
        );
        scene.glyph(font, glyph, (0.0, ascent).into(), size as f32, color);
        scene.pop_transform();
    } else {
        scene.glyph(
            font,
            glyph,
            (origin.x, origin.y + ascent).into(),
            size as f32,
            color,
        );
    }
}

// Geometry adapted from material_plus_ui 1.14.0, MPBlockquote (MIT).
// See main/docs/third-party/material-plus-ui-LICENSE.txt.
mod device;
mod expressive;
mod picker;

pub(crate) fn draw_vector(
    scene: &mut Scene,
    bounds: Rect,
    icon: ui_core::model::VectorIcon,
    size: f32,
    color: Color,
) {
    use ui_core::model::VectorIcon;
    match icon {
        VectorIcon::RingSpinner => {
            let unit = bounds.width().min(bounds.height()) / 16.;
            let center = bounds.center();
            let radius = 6.5 * unit;
            let stroke = 2. * unit;
            scene.stroke_circle(
                center,
                radius,
                color.with_alpha(color.alpha() * 0.25),
                stroke,
            );
            let quarter = std::f64::consts::FRAC_PI_2;
            let arc = ui_render::Path::circular_arc(center, radius, -quarter, quarter);
            scene.stroke_path_round(arc, color, stroke);
            return;
        }
        VectorIcon::PopupWedge { side } => {
            let Rect { x0, y0, x1, y1 } = bounds;
            let (cx, cy) = ((x0 + x1) * 0.5, (y0 + y1) * 0.5);
            let [a, b, c] = match side {
                0 => [(x0, y0), (x1, y0), (cx, y1)],
                1 => [(x1, y0), (x1, y1), (x0, cy)],
                2 => [(x0, y1), (x1, y1), (cx, y0)],
                _ => [(x0, y0), (x0, y1), (x1, cy)],
            };
            let mut triangle = ui_render::BezPath::new();
            triangle.move_to(a);
            triangle.line_to(b);
            triangle.line_to(c);
            triangle.close_path();
            scene.fill_path(triangle, color);
            return;
        }
        VectorIcon::SidebarMenu => {
            let unit = bounds.width().min(bounds.height()) / 24.;
            for row in [6., 12., 18.] {
                let y = bounds.y0 + row * unit;
                let mut line = ui_render::BezPath::new();
                line.move_to((bounds.x0 + 3. * unit, y));
                line.line_to((bounds.x0 + 21. * unit, y));
                scene.stroke_path_round(line, color, 2. * unit);
            }
            return;
        }
        VectorIcon::PickerCalendar
        | VectorIcon::PickerClock
        | VectorIcon::PickerRange { .. }
        | VectorIcon::PickerClear
        | VectorIcon::PickerOutline { .. } => {
            return picker::draw(scene, bounds, icon, color);
        }
        VectorIcon::CarouselChevron { right, disabled } => {
            // Material Plus MPGlyph chevron, 16 dp viewport, round joins.
            let scale = bounds.width().min(bounds.height()) / 16.;
            let center = bounds.center();
            let direction = if right { 1. } else { -1. };
            let point = |x: f64, y: f64| {
                (
                    center.x + direction * (y - 8.) * scale,
                    center.y - direction * (x - 8.) * scale,
                )
            };
            let mut path = ui_render::BezPath::new();
            path.move_to(point(4.5, 6.5));
            path.line_to(point(8., 10.));
            path.line_to(point(11.5, 6.5));
            let ink = if disabled {
                color.with_alpha(0.38)
            } else {
                color
            };
            scene.stroke_path_rounded(path, ink, 1.3 * scale);
            return;
        }
        VectorIcon::MaterialShape { shape, squash_bits } => {
            return expressive::shape(scene, bounds, shape, f64::from_bits(squash_bits), color);
        }
        VectorIcon::LoadingIndicator {
            morph,
            progress_bits,
            rotation_bits,
        } => {
            return expressive::loading(
                scene,
                bounds,
                morph,
                f64::from_bits(progress_bits),
                f64::from_bits(rotation_bits),
                color,
            );
        }
        _ => {}
    }
    // MPAvatar silhouette, material_plus_ui 1.14.0 (MIT).
    if icon == ui_core::model::VectorIcon::AvatarSilhouette {
        let scale = bounds.width().min(bounds.height()) / 24.;
        scene.push_transform(Affine::translate(bounds.origin().to_vec2()) * Affine::scale(scale));
        scene.fill_circle(ui_render::Point::new(12., 7.5), 4.5, color);
        let mut shoulders = ui_render::BezPath::new();
        shoulders.move_to((12., 14.25));
        shoulders.curve_to((7.72, 14.25), (4.25, 16.67), (4.25, 19.65));
        shoulders.curve_to((4.25, 20.4), (4.85, 21.), (5.6, 21.));
        shoulders.line_to((18.4, 21.));
        shoulders.curve_to((19.15, 21.), (19.75, 20.4), (19.75, 19.65));
        shoulders.curve_to((19.75, 16.67), (16.28, 14.25), (12., 14.25));
        shoulders.close_path();
        scene.fill_path(shoulders, color);
        scene.pop_transform();
        return;
    }
    if icon != ui_core::model::VectorIcon::OpeningQuote {
        return device::draw(scene, bounds, icon, color);
    }
    let side = f64::from(size).min(bounds.width()).min(bounds.height());
    let origin = bounds.center() - (side * 0.5, side * 0.5);
    scene.push_transform(Affine::translate(origin.to_vec2()) * Affine::scale(side / 16.));
    for dx in [0., 6.9] {
        let mut comma = ui_render::BezPath::new();
        comma.move_to((6.4 + dx, 3.6));
        for [x1, y1, x2, y2, x, y] in [
            [4.1, 4.5, 2.7, 6.4, 2.7, 8.7],
            [2.7, 10.7, 3.9, 12., 5.5, 12.],
            [6.9, 12., 8., 11., 8., 9.6],
            [8., 8.3, 7.1, 7.4, 5.9, 7.4],
            [5.7, 7.4, 5.5, 7.4, 5.3, 7.5],
            [5.6, 6.5, 6.4, 5.7, 7.5, 5.2],
        ] {
            comma.curve_to((x1 + dx, y1), (x2 + dx, y2), (x + dx, y));
        }
        comma.close_path();
        scene.fill_path(comma, color);
    }
    scene.pop_transform();
}

fn codepoint(icon: MaterialIcon) -> char {
    match icon {
        MaterialIcon::HourglassEmptyRounded => '\u{f7fe}', // hourglass_empty_rounded
        MaterialIcon::TravelExploreRounded => '\u{f0251}', // travel_explore_rounded
        MaterialIcon::DownloadRounded => '\u{f6df}',       // download_rounded
        MaterialIcon::PauseCircleOutlineRounded => '\u{f0053}', // pause_circle_outline_rounded
        MaterialIcon::FactCheckOutlined => '\u{f045}',     // fact_check_outlined
        MaterialIcon::CheckCircleOutlineRounded => '\u{f634}', // check_circle_outline_rounded
        MaterialIcon::ErrorOutlineRounded => '\u{f712}',   // error_outline_rounded
        MaterialIcon::BlockRounded => '\u{f5be}',          // block_rounded
        MaterialIcon::WarningAmberRounded => '\u{f02a0}',  // warning_amber_rounded
        MaterialIcon::CropSquareRounded => '\u{f68a}',     // crop_square_rounded
        MaterialIcon::WidthNormalRounded => '\u{f082e}',   // width_normal_rounded
        MaterialIcon::HorizontalRuleRounded => '\u{f7f8}', // horizontal_rule_rounded
        MaterialIcon::InterestsRounded => '\u{f033a}',     // interests_rounded
        MaterialIcon::ViewSidebarRounded => '\u{f028d}',   // view_sidebar_rounded
        MaterialIcon::AnchorRounded => '\u{f562}',         // anchor_rounded
        MaterialIcon::ViewAgendaRounded => '\u{f0281}',    // view_agenda_rounded
        MaterialIcon::SwipeRounded => '\u{f01fe}',         // swipe_rounded
        MaterialIcon::VisibilityOffRounded => '\u{f0292}', // visibility_off_rounded
        MaterialIcon::LayersRounded => '\u{f847}',         // layers_rounded
        MaterialIcon::ViewTimelineRounded => '\u{f03b0}',  // view_timeline_rounded
        MaterialIcon::WidgetsOutlined => '\u{f4c7}',       // widgets_outlined
        MaterialIcon::WidgetsRounded => '\u{f02b9}',       // widgets_rounded
        MaterialIcon::WebAssetOutlined => '\u{f4c0}',      // web_asset_outlined
        MaterialIcon::WebAssetRounded => '\u{f02b2}',      // web_asset_rounded
        MaterialIcon::AnimationOutlined => '\u{ee77}',     // animation_outlined
        MaterialIcon::AnimationRounded => '\u{f564}',      // animation_rounded
        MaterialIcon::ExtensionOutlined => '\u{f03f}',     // extension_outlined
        MaterialIcon::ExtensionRounded => '\u{f72c}',      // extension_rounded
        MaterialIcon::RuleFolderOutlined => '\u{f32a}',    // rule_folder_outlined
        MaterialIcon::RuleFolderRounded => '\u{f011c}',    // rule_folder_rounded
        MaterialIcon::SearchRounded => '\u{f013d}',        // search_rounded
        MaterialIcon::FirstPageRounded => '\u{f765}',      // first_page_rounded
        MaterialIcon::ChevronLeftRounded => '\u{f63a}',    // chevron_left_rounded
        MaterialIcon::ChevronRightRounded => '\u{f63b}',   // chevron_right_rounded
        MaterialIcon::LastPageRounded => '\u{f844}',       // last_page_rounded
        MaterialIcon::ChecklistRounded => '\u{f637}',      // checklist_rounded
        MaterialIcon::SelectAllRounded => '\u{f0143}',     // select_all_rounded
        MaterialIcon::DeselectRounded => '\u{f0305}',      // deselect_rounded
        MaterialIcon::ArrowForwardRounded => '\u{f57a}',   // arrow_forward_rounded
        MaterialIcon::ArrowDropDown => '\u{e098}',         // arrow_drop_down
        MaterialIcon::Check => '\u{e156}',                 // check
        MaterialIcon::TabRounded => '\u{f020d}',           // tab_rounded
        MaterialIcon::OpenInNewRounded => '\u{f0034}',     // open_in_new_rounded
        MaterialIcon::CloseRounded => '\u{f647}',          // close_rounded
        MaterialIcon::AddRounded => '\u{f537}',            // add_rounded
        MaterialIcon::FolderOpenRounded => '\u{f77d}',     // folder_open_rounded
        MaterialIcon::ArrowUpwardRounded => '\u{f57e}',    // arrow_upward_rounded
        MaterialIcon::RefreshRounded => '\u{f00e9}',       // refresh_rounded
        MaterialIcon::StorageRounded => '\u{f01de}',       // storage_rounded
        MaterialIcon::FolderOutlined => '\u{f091}',        // folder_outlined
        MaterialIcon::LockOutlineRounded => '\u{f888}',    // lock_outline_rounded
        MaterialIcon::FolderRounded => '\u{f77e}',         // folder_rounded
        MaterialIcon::CheckCircleRounded => '\u{f635}',    // check_circle_rounded
        MaterialIcon::ImageOutlined => '\u{f120}',         // image_outlined
        MaterialIcon::MovieOutlined => '\u{f1f5}',         // movie_outlined
        MaterialIcon::AudioFileOutlined => '\u{f05bf}',    // audio_file_outlined
        MaterialIcon::ArchiveOutlined => '\u{ee82}',       // archive_outlined
        MaterialIcon::DescriptionOutlined => '\u{efae}',   // description_outlined
        MaterialIcon::InsertDriveFileOutlined => '\u{f12d}', // insert_drive_file_outlined
        MaterialIcon::ArrowBackRounded => '\u{f572}',      // arrow_back_rounded
        MaterialIcon::ContentCopyRounded => '\u{f66c}',    // content_copy_rounded
        MaterialIcon::ShareOutlined => '\u{f378}',         // share_outlined
        MaterialIcon::IosShareRounded => '\u{f826}',       // ios_share_rounded
        MaterialIcon::AndroidRounded => '\u{f563}',        // android_rounded
        MaterialIcon::PlayCircleOutlineRounded => '\u{f00a2}', // play_circle_outline_rounded
        MaterialIcon::CancelOutlined => '\u{ef28}',        // cancel_outlined
        MaterialIcon::DeleteSweepOutlined => '\u{efab}',   // delete_sweep_outlined
        MaterialIcon::DeleteForeverOutlined => '\u{efa8}', // delete_forever_outlined
        MaterialIcon::VerifiedOutlined => '\u{f47c}',      // verified_outlined
        MaterialIcon::SaveOutlined => '\u{f334}',          // save_outlined
        MaterialIcon::RestartAltRounded => '\u{f0106}',    // restart_alt_rounded
        MaterialIcon::AddCircleOutlineRounded => '\u{f52c}', // add_circle_outline_rounded
        MaterialIcon::AppsRounded => '\u{f56d}',           // apps_rounded
        MaterialIcon::ArticleOutlined => '\u{ee93}',       // article_outlined
        MaterialIcon::AutoAwesomeMotionRounded => '\u{f595}', // auto_awesome_motion_rounded
        MaterialIcon::AutoAwesomeRounded => '\u{f596}',    // auto_awesome_rounded
        MaterialIcon::AutoAwesomeOutlined => '\u{eea9}',   // auto_awesome_outlined
        MaterialIcon::DevicesOutlined => '\u{efbb}',       // devices_outlined
        MaterialIcon::ReplayRounded => '\u{f00fc}',        // replay_rounded
        MaterialIcon::CheckRounded => '\u{f636}',          // check_rounded
        MaterialIcon::AutoStoriesOutlined => '\u{eeaf}',   // auto_stories_outlined
        MaterialIcon::BlurOnRounded => '\u{f5c9}',         // blur_on_rounded
        MaterialIcon::BoltRounded => '\u{f5ca}',           // bolt_rounded
        MaterialIcon::BugReportOutlined => '\u{ef04}',     // bug_report_outlined
        MaterialIcon::BuildCircleOutlined => '\u{ef05}',   // build_circle_outlined
        MaterialIcon::ChatBubbleOutlineRounded => '\u{f62f}', // chat_bubble_outline_rounded
        MaterialIcon::CheckBoxRounded => '\u{f633}', // check_box_rounded
        MaterialIcon::ListAltRounded => '\u{f85d}', // list_alt_rounded
        MaterialIcon::CheckBoxOutlined => '\u{ef46}',      // check_box_outlined
        MaterialIcon::CodeRounded => '\u{f653}',           // code_rounded
        MaterialIcon::Crop169Rounded => '\u{f67f}',        // crop_16_9_rounded
        MaterialIcon::DownloadOutlined => '\u{eff2}',      // download_outlined
        MaterialIcon::EditNoteRounded => '\u{f030f}',      // edit_note_rounded
        MaterialIcon::FavoriteOutlineRounded => '\u{f737}', // favorite_outline_rounded
        MaterialIcon::FilterAltOutlined => '\u{f068}',     // filter_alt_outlined
        MaterialIcon::ForumOutlined => '\u{f0b0}',         // forum_outlined
        MaterialIcon::GridViewRounded => '\u{f7c4}',       // grid_view_rounded
        MaterialIcon::Inventory2Outlined => '\u{f134}',    // inventory_2_outlined
        MaterialIcon::LanguageRounded => '\u{f83f}',       // language_rounded
        MaterialIcon::LayersOutlined => '\u{f157}',        // layers_outlined
        MaterialIcon::LibraryMusicOutlined => '\u{f161}',  // library_music_outlined
        MaterialIcon::MenuOpenRounded => '\u{f8b5}',       // menu_open_rounded
        MaterialIcon::NavigationRounded => '\u{f8f6}',     // navigation_rounded
        MaterialIcon::NotificationsActiveOutlined => '\u{f234}', // notifications_active_outlined
        MaterialIcon::OndemandVideoRounded => '\u{f002e}', // ondemand_video_rounded
        MaterialIcon::PaletteOutlined => '\u{f24f}',       // palette_outlined
        MaterialIcon::Colorize => '\u{e17d}',              // colorize
        MaterialIcon::PhotoLibraryOutlined => '\u{f29d}',  // photo_library_outlined
        MaterialIcon::PieChartOutlineRounded => '\u{f0099}', // pie_chart_outline_rounded
        MaterialIcon::PinchRounded => '\u{f0363}',         // pinch_rounded
        MaterialIcon::RadioButtonChecked => '\u{e503}',    // radio_button_checked
        MaterialIcon::RadioButtonCheckedRounded => '\u{f00d7}', // radio_button_checked_rounded
        MaterialIcon::ReportProblemOutlined => '\u{f310}', // report_problem_outlined
        MaterialIcon::RocketLaunchOutlined => '\u{f0653}', // rocket_launch_outlined
        MaterialIcon::SensorsRounded => '\u{f014c}',       // sensors_rounded
        MaterialIcon::SettingsOutlined => '\u{f36e}',      // settings_outlined
        MaterialIcon::SmartButtonRounded => '\u{f0197}',   // smart_button_rounded
        MaterialIcon::SpeedRounded => '\u{f01b5}',         // speed_rounded
        MaterialIcon::StraightenRounded => '\u{f01e3}',    // straighten_rounded
        MaterialIcon::SwapHorizRounded => '\u{f01fa}',     // swap_horiz_rounded
        MaterialIcon::SwipeRightAltRounded => '\u{f038e}', // swipe_right_alt_rounded
        MaterialIcon::TextFieldsRounded => '\u{f021e}',    // text_fields_rounded
        MaterialIcon::TitleRounded => '\u{f023d}',         // title_rounded
        MaterialIcon::ToggleOnOutlined => '\u{f44f}',      // toggle_on_outlined
        MaterialIcon::TuneRounded => '\u{f0258}',          // tune_rounded
        MaterialIcon::UnfoldMoreRounded => '\u{f0263}',    // unfold_more_rounded
        MaterialIcon::VerticalAlignBottomRounded => '\u{f0270}', // vertical_align_bottom_rounded
        MaterialIcon::VerticalSplitRounded => '\u{f0274}', // vertical_split_rounded
        MaterialIcon::ViewDayOutlined => '\u{f495}',       // view_day_outlined
        MaterialIcon::ViewListOutlined => '\u{f498}',      // view_list_outlined
        MaterialIcon::ViewQuiltOutlined => '\u{f49a}',     // view_quilt_outlined
        MaterialIcon::ViewSidebarOutlined => '\u{f49b}',   // view_sidebar_outlined
        MaterialIcon::ViewWeekOutlined => '\u{f49d}',      // view_week_outlined
        MaterialIcon::WaterDropOutlined => '\u{f0695}',    // water_drop_outlined
        MaterialIcon::WavesRounded => '\u{f02a8}',         // waves_rounded
        MaterialIcon::WorkspacesOutline => '\u{e6f7}',     // workspaces_outline
        MaterialIcon::CreateNewFolderOutlined => '\u{ef8c}', // create_new_folder_outlined
        MaterialIcon::PlayArrowRounded => '\u{f00a0}',     // play_arrow_rounded
        MaterialIcon::HomeOutlined => '\u{f107}',          // home_outlined
        MaterialIcon::HomeRounded => '\u{f7f5}',           // home_rounded
        MaterialIcon::SettingsRounded => '\u{f0164}',      // settings_rounded
        MaterialIcon::FileDownloadOutlined => '\u{f05b}',  // file_download_outlined
        MaterialIcon::CheckCircleOutline => '\u{e15a}',    // check_circle_outline
        MaterialIcon::InfoOutlineRounded => '\u{f815}',    // info_outline_rounded
        MaterialIcon::AccessibilityNewRounded => '\u{f51b}', // accessibility_new_rounded
        MaterialIcon::ArrowBack => '\u{e092}',             // arrow_back
        MaterialIcon::Search => '\u{e567}',                // search
        MaterialIcon::ArrowDropDownRounded => '\u{f577}',  // arrow_drop_down_rounded
        MaterialIcon::DriveFileRenameOutline => '\u{e20b}', // drive_file_rename_outline
        MaterialIcon::PushPinOutlined => '\u{f2d7}',       // push_pin_outlined
        MaterialIcon::ArrowBackIosNew => '\u{e094}',       // arrow_back_ios_new
        MaterialIcon::ArrowForwardIos => '\u{e09c}',       // arrow_forward_ios
        MaterialIcon::Autorenew => '\u{e0c1}',             // autorenew
        MaterialIcon::Brightness6Outlined => '\u{eef9}',   // brightness_6_outlined
        MaterialIcon::ChevronRight => '\u{e15f}',          // chevron_right
        MaterialIcon::Circle => '\u{e163}',                // circle
        MaterialIcon::Close => '\u{e16a}',                 // close
        MaterialIcon::CloseFullscreen => '\u{e16b}',       // close_fullscreen
        MaterialIcon::CopyOutlined => '\u{ef7f}',          // copy_outlined
        MaterialIcon::ErrorOutline => '\u{e238}',          // error_outline
        MaterialIcon::Fullscreen => '\u{e2cb}',            // fullscreen
        MaterialIcon::FullscreenExit => '\u{e2cc}',        // fullscreen_exit
        MaterialIcon::Home => '\u{e318}',                  // home
        MaterialIcon::MonitorHeart => '\u{f053d}',         // monitor_heart
        MaterialIcon::Opacity => '\u{e459}',               // opacity
        MaterialIcon::OpenInNew => '\u{e45c}',             // open_in_new
        MaterialIcon::PlaylistPlayRounded => '\u{f00a9}',  // playlist_play_rounded
        MaterialIcon::QueryStatsOutlined => '\u{f2dc}',    // query_stats_outlined
        MaterialIcon::Refresh => '\u{e514}',               // refresh
        MaterialIcon::ScreenshotMonitor => '\u{f07c0}',    // screenshot_monitor
        MaterialIcon::SettingsBackupRestore => '\u{e582}', // settings_backup_restore
        MaterialIcon::Speed => '\u{e5e0}',                 // speed
        MaterialIcon::SportsEsports => '\u{e5e8}',         // sports_esports
        MaterialIcon::StopCircle => '\u{e607}',            // stop_circle
        MaterialIcon::TouchApp => '\u{e670}',              // touch_app
        MaterialIcon::Translate => '\u{e67b}',             // translate
        MaterialIcon::ViewAgendaOutlined => '\u{f48f}',    // view_agenda_outlined
        MaterialIcon::ViewList => '\u{e6b5}',              // view_list
        MaterialIcon::VolumeOffOutlined => '\u{f4a7}',     // volume_off_outlined
        MaterialIcon::VolumeUpOutlined => '\u{f4a8}',      // volume_up_outlined
        MaterialIcon::AccountTreeOutlined => '\u{ee36}',   // account_tree_outlined
        MaterialIcon::Add => '\u{e047}',                   // add
        MaterialIcon::AddCircleOutline => '\u{e050}',      // add_circle_outline
        MaterialIcon::AirlineSeatReclineNormalOutlined => '\u{ee5d}', // airline_seat_recline_normal_outlined
        MaterialIcon::Android => '\u{e085}',                          // android
        MaterialIcon::AppsOutlined => '\u{ee80}',                     // apps_outlined
        MaterialIcon::ArrowDownward => '\u{e097}',                    // arrow_downward
        MaterialIcon::ArrowForward => '\u{e09b}',                     // arrow_forward
        MaterialIcon::ArrowUpward => '\u{e0a0}',                      // arrow_upward
        MaterialIcon::AspectRatioOutlined => '\u{ee94}',              // aspect_ratio_outlined
        MaterialIcon::AutoAwesome => '\u{e0b7}',                      // auto_awesome
        MaterialIcon::AvTimerOutlined => '\u{eeb2}',                  // av_timer_outlined
        MaterialIcon::BackpackOutlined => '\u{eeb4}',                 // backpack_outlined
        MaterialIcon::BackupOutlined => '\u{eeb6}',                   // backup_outlined
        MaterialIcon::BadgeOutlined => '\u{eeb8}',                    // badge_outlined
        MaterialIcon::BlockOutlined => '\u{eed1}',                    // block_outlined
        MaterialIcon::BlurCircular => '\u{e0ea}',                     // blur_circular
        MaterialIcon::BlurOnOutlined => '\u{eedc}',                   // blur_on_outlined
        MaterialIcon::BoltOutlined => '\u{eedd}',                     // bolt_outlined
        MaterialIcon::BookmarksOutlined => '\u{eee5}',                // bookmarks_outlined
        MaterialIcon::BrightnessAutoRounded => '\u{f5e8}',            // brightness_auto_rounded
        MaterialIcon::BrokenImageOutlined => '\u{eeff}',              // broken_image_outlined
        MaterialIcon::BusinessOutlined => '\u{ef0b}',                 // business_outlined
        MaterialIcon::CameraAlt => '\u{e130}',                        // camera_alt
        MaterialIcon::CasinoOutlined => '\u{ef32}',                   // casino_outlined
        MaterialIcon::CenterFocusStrongOutlined => '\u{ef3a}', // center_focus_strong_outlined
        MaterialIcon::CheckCircle => '\u{e159}',               // check_circle
        MaterialIcon::CircleOutlined => '\u{ef53}',            // circle_outlined
        MaterialIcon::CleaningServicesOutlined => '\u{ef56}',  // cleaning_services_outlined
        MaterialIcon::Clear => '\u{e168}',                     // clear
        MaterialIcon::CloudDownloadOutlined => '\u{ef60}',     // cloud_download_outlined
        MaterialIcon::CloudDownloadRounded => '\u{f64d}',      // cloud_download_rounded
        MaterialIcon::CloudOff => '\u{e173}',                  // cloud_off
        MaterialIcon::CloudOutlined => '\u{ef62}',             // cloud_outlined
        MaterialIcon::Code => '\u{e176}',                      // code
        MaterialIcon::CodeOutlined => '\u{ef66}',              // code_outlined
        MaterialIcon::CollectionsBookmarkOutlined => '\u{ef69}', // collections_bookmark_outlined
        MaterialIcon::ColorLensOutlined => '\u{ef6b}',         // color_lens_outlined
        MaterialIcon::ComputerOutlined => '\u{ef74}',          // computer_outlined
        MaterialIcon::ControlCameraOutlined => '\u{ef83}',     // control_camera_outlined
        MaterialIcon::DashboardCustomizeOutlined => '\u{efa0}', // dashboard_customize_outlined
        MaterialIcon::DataObject => '\u{f04e6}',               // data_object
        MaterialIcon::DataObjectOutlined => '\u{f05e0}',       // data_object_outlined
        MaterialIcon::DeleteOutline => '\u{e1bb}',             // delete_outline
        MaterialIcon::DensityMedium => '\u{f04ea}',            // density_medium
        MaterialIcon::DesktopWindows => '\u{e1c3}',            // desktop_windows
        MaterialIcon::DesktopWindowsOutlined => '\u{efb2}',    // desktop_windows_outlined
        MaterialIcon::DeveloperBoard => '\u{e1c5}',            // developer_board
        MaterialIcon::DeveloperBoardOutlined => '\u{efb5}',    // developer_board_outlined
        MaterialIcon::DeveloperModeOutlined => '\u{efb6}',     // developer_mode_outlined
        MaterialIcon::DirectionsRun => '\u{e1dc}',             // directions_run
        MaterialIcon::DirectionsRunOutlined => '\u{efcb}',     // directions_run_outlined
        MaterialIcon::DisplaySettings => '\u{f04f1}',          // display_settings
        MaterialIcon::DnsOutlined => '\u{efd4}',               // dns_outlined
        MaterialIcon::DockOutlined => '\u{efe0}',              // dock_outlined
        MaterialIcon::Download => '\u{e201}',                  // download
        MaterialIcon::DownloadDone => '\u{e202}',              // download_done
        MaterialIcon::Downloading => '\u{e204}',               // downloading
        MaterialIcon::DownloadingOutlined => '\u{eff3}',       // downloading_outlined
        MaterialIcon::DragIndicator => '\u{e207}',             // drag_indicator
        MaterialIcon::DriveFileMoveOutline => '\u{e20a}',      // drive_file_move_outline
        MaterialIcon::EditOutlined => '\u{f00d}',              // edit_outlined
        MaterialIcon::Error => '\u{e237}',                     // error
        MaterialIcon::EventOutlined => '\u{f02f}',             // event_outlined
        MaterialIcon::ExitToApp => '\u{e243}',                 // exit_to_app
        MaterialIcon::ExpandLess => '\u{e245}',                // expand_less
        MaterialIcon::ExpandMore => '\u{e246}',                // expand_more
        MaterialIcon::Fingerprint => '\u{e287}',               // fingerprint
        MaterialIcon::FitScreen => '\u{e28c}',                 // fit_screen
        MaterialIcon::FolderOffOutlined => '\u{f0601}',        // folder_off_outlined
        MaterialIcon::FolderOpen => '\u{e2a4}',                // folder_open
        MaterialIcon::FolderOpenOutlined => '\u{f090}',        // folder_open_outlined
        MaterialIcon::FolderZipOutlined => '\u{f0602}',        // folder_zip_outlined
        MaterialIcon::Gamepad => '\u{e2d0}',                   // gamepad
        MaterialIcon::GamepadOutlined => '\u{f0bd}',           // gamepad_outlined
        MaterialIcon::GavelOutlined => '\u{f0c0}',             // gavel_outlined
        MaterialIcon::GestureOutlined => '\u{f0c1}',           // gesture_outlined
        MaterialIcon::HdrOnOutlined => '\u{f0e7}',             // hdr_on_outlined
        MaterialIcon::HealthAndSafetyOutlined => '\u{f0f2}',   // health_and_safety_outlined
        MaterialIcon::HideImageOutlined => '\u{f0fa}',         // hide_image_outlined
        MaterialIcon::History => '\u{e314}',                   // history
        MaterialIcon::HourglassEmpty => '\u{e325}',            // hourglass_empty
        MaterialIcon::HourglassTopRounded => '\u{f800}',       // hourglass_top_rounded
        MaterialIcon::HubOutlined => '\u{f0616}',              // hub_outlined
        MaterialIcon::ImageNotSupportedOutlined => '\u{f11f}', // image_not_supported_outlined
        MaterialIcon::ImageSearch => '\u{e335}',               // image_search
        MaterialIcon::ImageSearchOutlined => '\u{f121}',       // image_search_outlined
        MaterialIcon::InfoOutline => '\u{e33d}',               // info_outline
        MaterialIcon::Inventory2 => '\u{e34a}',                // inventory_2
        MaterialIcon::Inventory2Rounded => '\u{f822}',         // inventory_2_rounded
        MaterialIcon::IosShareOutlined => '\u{f138}',          // ios_share_outlined
        MaterialIcon::JoinInner => '\u{f0527}',                // join_inner
        MaterialIcon::KeyOffOutlined => '\u{f0623}',           // key_off_outlined
        MaterialIcon::KeyOutlined => '\u{f0624}',              // key_outlined
        MaterialIcon::KeyboardArrowDown => '\u{e353}',         // keyboard_arrow_down
        MaterialIcon::KeyboardArrowUp => '\u{e356}',           // keyboard_arrow_up
        MaterialIcon::KeyboardOutlined => '\u{f144}',          // keyboard_outlined
        MaterialIcon::LanguageOutlined => '\u{f14f}',          // language_outlined
        MaterialIcon::Layers => '\u{e36d}',                    // layers
        MaterialIcon::LibraryAddOutlined => '\u{f15f}',        // library_add_outlined
        MaterialIcon::Link => '\u{e380}',                      // link
        MaterialIcon::LocalFireDepartmentOutlined => '\u{f17a}', // local_fire_department_outlined
        MaterialIcon::LockOutline => '\u{e3b1}',               // lock_outline
        MaterialIcon::Logout => '\u{e3b3}',                    // logout
        MaterialIcon::ManageSearch => '\u{e3c7}',              // manage_search
        MaterialIcon::ManageSearchOutlined => '\u{f1ad}',      // manage_search_outlined
        MaterialIcon::MapOutlined => '\u{f1ae}',               // map_outlined
        MaterialIcon::Memory => '\u{e3db}',                    // memory
        MaterialIcon::MemoryOutlined => '\u{f1c1}',            // memory_outlined
        MaterialIcon::MenuBookOutlined => '\u{f1c2}',          // menu_book_outlined
        MaterialIcon::MenuOpen => '\u{e3de}',                  // menu_open
        MaterialIcon::MonitorHeartOutlined => '\u{f0635}',     // monitor_heart_outlined
        MaterialIcon::MoreVert => '\u{e404}',                  // more_vert
        MaterialIcon::MotionPhotosOffOutlined => '\u{f1ec}',   // motion_photos_off_outlined
        MaterialIcon::MouseOutlined => '\u{f1f1}',             // mouse_outlined
        MaterialIcon::NetworkCheckOutlined => '\u{f20a}',      // network_check_outlined
        MaterialIcon::Notes => '\u{e44c}',                     // notes
        MaterialIcon::OpacityOutlined => '\u{f23e}',           // opacity_outlined
        MaterialIcon::OpenInBrowser => '\u{e45a}',             // open_in_browser
        MaterialIcon::OpenInFullOutlined => '\u{f240}',        // open_in_full_outlined
        MaterialIcon::OpenInNewOutlined => '\u{f242}',         // open_in_new_outlined
        MaterialIcon::Pause => '\u{e47c}',                     // pause
        MaterialIcon::PeopleOutline => '\u{e488}',             // people_outline
        MaterialIcon::PhoneAndroid => '\u{e4a3}',              // phone_android
        MaterialIcon::PhotoLibrary => '\u{e4ba}',              // photo_library
        MaterialIcon::PlayArrow => '\u{e4cb}',                 // play_arrow
        MaterialIcon::PlayArrowOutlined => '\u{f2ae}',         // play_arrow_outlined
        MaterialIcon::PlayCircle => '\u{e4cc}',                // play_circle
        MaterialIcon::PlayCircleOutline => '\u{e4ce}',         // play_circle_outline
        MaterialIcon::PlaylistRemove => '\u{f0551}',           // playlist_remove
        MaterialIcon::PolicyOutlined => '\u{f2bc}',            // policy_outlined
        MaterialIcon::PsychologyOutlined => '\u{f2d2}',        // psychology_outlined
        MaterialIcon::Public => '\u{e4f0}',                    // public
        MaterialIcon::PublicOffOutlined => '\u{f2d3}',         // public_off_outlined
        MaterialIcon::RadioButtonOff => '\u{e504}',            // radio_button_off
        MaterialIcon::RadioButtonUnchecked => '\u{e504}',      // radio_button_unchecked
        MaterialIcon::Redo => '\u{e512}',                      // redo
        MaterialIcon::RemoveCircleOutline => '\u{e518}',       // remove_circle_outline
        MaterialIcon::RestartAlt => '\u{e531}',                // restart_alt
        MaterialIcon::RestoreOutlined => '\u{f318}',           // restore_outlined
        MaterialIcon::RuleOutlined => '\u{f32b}',              // rule_outlined
        MaterialIcon::Schedule => '\u{e556}',                  // schedule
        MaterialIcon::ScheduleOutlined => '\u{f339}',          // schedule_outlined
        MaterialIcon::ScienceOutlined => '\u{f33d}',           // science_outlined
        MaterialIcon::ScreenRotationAlt => '\u{f07bf}',        // screen_rotation_alt
        MaterialIcon::ScreenRotationAltOutlined => '\u{f070f}', // screen_rotation_alt_outlined
        MaterialIcon::SdStorageOutlined => '\u{f349}',         // sd_storage_outlined
        MaterialIcon::SearchOff => '\u{e568}',                 // search_off
        MaterialIcon::SearchOffOutlined => '\u{f34a}',         // search_off_outlined
        MaterialIcon::SecurityOutlined => '\u{f34c}',          // security_outlined
        MaterialIcon::SellOutlined => '\u{f353}',              // sell_outlined
        MaterialIcon::SettingsBackupRestoreOutlined => '\u{f364}', // settings_backup_restore_outlined
        MaterialIcon::SlowMotionVideo => '\u{e5c1}',               // slow_motion_video
        MaterialIcon::SourceOutlined => '\u{f3b7}',                // source_outlined
        MaterialIcon::SpeedOutlined => '\u{f3c3}',                 // speed_outlined
        MaterialIcon::SportsEsportsOutlined => '\u{f3ca}',         // sports_esports_outlined
        MaterialIcon::SportsMartialArtsOutlined => '\u{f0665}',    // sports_martial_arts_outlined
        MaterialIcon::Star => '\u{e5f9}',                          // star
        MaterialIcon::StarOutline => '\u{e5fd}',                   // star_outline
        MaterialIcon::Stop => '\u{e606}',                          // stop
        MaterialIcon::StorageOutlined => '\u{f3ec}',               // storage_outlined
        MaterialIcon::SwipeOutlined => '\u{f40c}',                 // swipe_outlined
        MaterialIcon::Sync => '\u{e62f}',                          // sync
        MaterialIcon::SyncAlt => '\u{e630}',                       // sync_alt
        MaterialIcon::SystemUpdateAlt => '\u{e637}',               // system_update_alt
        MaterialIcon::Terminal => '\u{f0589}',                     // terminal
        MaterialIcon::TerminalOutlined => '\u{f067d}',             // terminal_outlined
        MaterialIcon::TimerOffOutlined => '\u{f449}',              // timer_off_outlined
        MaterialIcon::TimerOutlined => '\u{f44a}',                 // timer_outlined
        MaterialIcon::TouchAppOutlined => '\u{f453}',              // touch_app_outlined
        MaterialIcon::TranslateOutlined => '\u{f45e}',             // translate_outlined
        MaterialIcon::TravelExplore => '\u{e67c}',                 // travel_explore
        MaterialIcon::Tune => '\u{e683}',                          // tune
        MaterialIcon::TuneOutlined => '\u{f466}',                  // tune_outlined
        MaterialIcon::TvOutlined => '\u{f46b}',                    // tv_outlined
        MaterialIcon::UnarchiveOutlined => '\u{f46e}',             // unarchive_outlined
        MaterialIcon::Undo => '\u{e68c}',                          // undo
        MaterialIcon::UploadFile => '\u{e696}',                    // upload_file
        MaterialIcon::UploadFileOutlined => '\u{f478}',            // upload_file_outlined
        MaterialIcon::VerifiedUserOutlined => '\u{f47d}',          // verified_user_outlined
        MaterialIcon::VerticalAlignTop => '\u{e69d}',              // vertical_align_top
        MaterialIcon::VideoFileOutlined => '\u{f068c}',            // video_file_outlined
        MaterialIcon::VideoLibraryOutlined => '\u{f488}',          // video_library_outlined
        MaterialIcon::VideogameAsset => '\u{e6aa}',                // videogame_asset
        MaterialIcon::ViewCarouselOutlined => '\u{f491}',          // view_carousel_outlined
        MaterialIcon::ViewInArOutlined => '\u{f497}',              // view_in_ar_outlined
        MaterialIcon::Visibility => '\u{e6bd}',                    // visibility
        MaterialIcon::VisibilityOff => '\u{e6be}',                 // visibility_off
        MaterialIcon::VisibilityOffOutlined => '\u{f4a0}',         // visibility_off_outlined
        MaterialIcon::VisibilityOutlined => '\u{f4a1}',            // visibility_outlined
        MaterialIcon::WarningAmberOutlined => '\u{f4ae}',          // warning_amber_outlined
        MaterialIcon::WifiTethering => '\u{e6ed}',                 // wifi_tethering
        MaterialIcon::WindowOutlined => '\u{f4d1}',                // window_outlined
        MaterialIcon::WineBarOutlined => '\u{f4d2}',               // wine_bar_outlined
        MaterialIcon::ZoomOutMap => '\u{e6ff}',                    // zoom_out_map
        MaterialIcon::ZoomOutMapOutlined => '\u{f4dd}',            // zoom_out_map_outlined
        MaterialIcon::Menu => '\u{e3dc}',                          // menu
        MaterialIcon::Sort => '\u{e5d2}',                          // sort
        MaterialIcon::ContentCut => '\u{e191}',                    // content_cut
        MaterialIcon::ContentCopy => '\u{e190}',                   // content_copy
        MaterialIcon::ContentPaste => '\u{e192}',                  // content_paste
        MaterialIcon::CheckBox => '\u{e157}',                      // check_box
        MaterialIcon::CheckBoxOutlineBlank => '\u{e158}',          // check_box_outline_blank
        MaterialIcon::FolderSharedOutlined => '\u{f092}',          // folder_shared_outlined
        MaterialIcon::Smartphone => '\u{e5c6}',                    // smartphone
        MaterialIcon::TabletAndroid => '\u{e63e}',                 // tablet_android
        MaterialIcon::MusicNoteOutlined => '\u{f1fb}',             // music_note_outlined
        MaterialIcon::CameraAltOutlined => '\u{ef1e}',             // camera_alt_outlined
        MaterialIcon::HelpOutline => '\u{e30b}',                   // help_outline
        MaterialIcon::AutoAwesomeMotion => '\u{e0b9}',      // auto_awesome_motion
        MaterialIcon::AutoStories => '\u{e0bf}',            // auto_stories
        MaterialIcon::Extension => '\u{e250}',              // extension
        MaterialIcon::GridView => '\u{e2ea}',               // grid_view
        MaterialIcon::KeyboardCommandKey => '\u{f052d}',    // keyboard_command_key
        MaterialIcon::Map => '\u{e3c8}',                    // map
        MaterialIcon::MenuBook => '\u{e3dd}',               // menu_book
        MaterialIcon::TheaterComedy => '\u{e654}',          // theater_comedy
        MaterialIcon::ViewInAr => '\u{e6b4}',               // view_in_ar
    }
}
