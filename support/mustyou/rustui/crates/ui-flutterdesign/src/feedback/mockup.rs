//! Device geometry and fit rules from material_plus_ui 1.14 (MIT).
mod chrome;
use super::FeedbackSize;
use ui_core::{
    AbsolutePosition, ColorRole, CornerRadii, Layout, Size, View, Widget, model::VectorIcon,
};
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppMockupDevice {
    Desktop,
    Tablet,
    Mobile,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppMockupOs {
    Macos,
    Windows,
    Linux,
    Ios,
    Ipados,
    Android,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppMockupBezel {
    None,
    Thin,
    Standard,
    Thick,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppMockupFinish {
    Graphite,
    Silver,
    White,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppMockupHardware {
    Monitor,
    Laptop,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppMockupOrientation {
    Portrait,
    Landscape,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppMockupNotch {
    None,
    Notch,
    DynamicIsland,
    PunchHole,
}

#[derive(Clone)]
pub struct AppMockup {
    pub device: AppMockupDevice,
    pub os: Option<AppMockupOs>,
    pub hardware: AppMockupHardware,
    pub size: FeedbackSize,
    pub resolution: Option<Size>,
    pub orientation: AppMockupOrientation,
    pub bezel: AppMockupBezel,
    pub finish: AppMockupFinish,
    pub notch: Option<AppMockupNotch>,
    pub system_ui: bool,
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub child: Option<View>,
}

#[derive(Clone, Copy, Debug)]
pub struct AppMockupViewport {
    pub screen: Size,
    pub content: Size,
    pub os: AppMockupOs,
    pub notch: AppMockupNotch,
    pub inset_top: f32,
    pub inset_bottom: f32,
}

fn px(base: f32, ratio: f64) -> f32 {
    (f64::from(base) * ratio).round() as f32
}
fn at(mut view: View, left: f32, top: f32, width: f32, height: f32) -> View {
    view.layout.width = Some(width);
    view.layout.height = Some(height);
    view.layout.absolute = Some(AbsolutePosition { left, top });
    view
}
fn surface(key: String, color: ColorRole, radius: f32) -> View {
    View::new(key, Widget::Surface { color, radius })
        .with_input_excluded()
        .with_semantics_excluded()
}
fn vector(key: String, icon: VectorIcon, height: f32) -> View {
    View::new(
        key,
        Widget::VectorIcon {
            icon,
            size: height,
            alpha: 255,
            color: ColorRole::OnSurface,
        },
    )
    .with_semantics_excluded()
    .with_input_excluded()
}

impl AppMockup {
    pub fn new(device: AppMockupDevice) -> Self {
        Self {
            device,
            os: None,
            hardware: AppMockupHardware::Monitor,
            size: FeedbackSize::Md,
            resolution: None,
            orientation: AppMockupOrientation::Portrait,
            bezel: AppMockupBezel::Standard,
            finish: AppMockupFinish::Graphite,
            notch: None,
            system_ui: true,
            width: None,
            height: None,
            child: None,
        }
    }
    pub fn viewport(&self) -> AppMockupViewport {
        use AppMockupDevice::*;
        use AppMockupOs::*;
        let os = match (self.device, self.os) {
            (Desktop, Some(os @ (Windows | Linux))) => os,
            (Desktop, _) => Macos,
            (_, Some(Android)) => Android,
            (Tablet, _) => Ipados,
            (Mobile, _) => Ios,
        };
        let notch = self.notch.unwrap_or(match (self.device, os) {
            (Mobile, Ios) => AppMockupNotch::DynamicIsland,
            (Mobile, _) => AppMockupNotch::PunchHole,
            _ => AppMockupNotch::None,
        });
        let (w, h) = match self.device {
            Mobile => [(320, 568), (360, 780), (390, 844), (414, 896), (430, 932)],
            Tablet => [
                (744, 1133),
                (810, 1080),
                (820, 1180),
                (1024, 1366),
                (1032, 1376),
            ],
            Desktop => [
                (1024, 640),
                (1280, 800),
                (1440, 900),
                (1680, 1050),
                (1920, 1200),
            ],
        }[self.size as usize];
        let mut screen = self.resolution.unwrap_or(Size::new(w as f32, h as f32));
        if self.device != Desktop && self.orientation == AppMockupOrientation::Landscape {
            std::mem::swap(&mut screen.width, &mut screen.height);
        }
        let u = px(screen.width, 0.035).max(10.);
        let (inset_top, inset_bottom) = if !self.system_ui {
            (0., 0.)
        } else {
            match os {
                Macos => (px(u, 0.95), px(u, 2.1)),
                Windows => (0., px(u, 1.5)),
                Linux => (px(u, 1.5), 0.),
                _ => (
                    px(
                        u,
                        if notch == AppMockupNotch::None {
                            1.3
                        } else {
                            2.2
                        },
                    ),
                    px(u, if os == Android { 1.8 } else { 1.4 }),
                ),
            }
        };
        AppMockupViewport {
            screen,
            os,
            notch,
            inset_top,
            inset_bottom,
            content: Size::new(
                screen.width,
                (screen.height - inset_top - inset_bottom).max(0.),
            ),
        }
    }
    pub fn view(&self, key: &str, available: Size) -> View {
        self.view_with(key, available, |_| {
            self.child
                .clone()
                .unwrap_or_else(|| View::group(format!("{key}.empty"), []))
        })
    }
    /// Build responsive content before scaling the device to the host window.
    pub fn view_with(
        &self,
        key: &str,
        available: Size,
        build: impl FnOnce(AppMockupViewport) -> View,
    ) -> View {
        use AppMockupDevice::*;
        let v = self.viewport();
        let Size {
            width: w,
            height: h,
        } = v.screen;
        let [side, top, bottom, radius] = match self.device {
            Desktop => [
                [0., 0., 0., 8.],
                [10., 10., 10., 12.],
                [14., 14., 52., 16.],
                [20., 20., 72., 10.],
            ],
            Mobile => [
                [0., 0., 0., 44.],
                [10., 10., 10., 46.],
                [14., 14., 14., 52.],
                [12., 62., 82., 26.],
            ],
            Tablet => [
                [0., 0., 0., 26.],
                [14., 14., 14., 28.],
                [22., 22., 22., 36.],
                [20., 58., 58., 22.],
            ],
        }[self.bezel as usize];
        let (bw, bh) = (w + 2. * side, h + top + bottom);
        let desktop = self.device == Desktop && side > 0.;
        let laptop = desktop && self.hardware == AppMockupHardware::Laptop;
        let fw = if laptop { px(bw, 1.14) } else { bw };
        let neck = px(bh, 0.11);
        let foot = px(bh, 0.018).max(8.);
        let extra = if laptop {
            px(bh, 0.028) + 12.
        } else if desktop {
            neck + foot
        } else {
            0.
        };
        let fh = bh + extra;
        let mut frame = Vec::new();
        let (face, edge) = match self.finish {
            AppMockupFinish::Graphite => ([47, 48, 51], [19, 20, 22]),
            AppMockupFinish::Silver => ([216, 217, 221], [163, 165, 170]),
            AppMockupFinish::White => ([243, 243, 245], [200, 201, 206]),
        };
        let shell = |part: &str, y: f32, width: f32, height: f32, r: u8| {
            at(
                vector(
                    format!("{key}.{part}"),
                    VectorIcon::DeviceShell {
                        face,
                        edge,
                        radius: r,
                    },
                    height,
                ),
                (fw - width) / 2.,
                y,
                width,
                height,
            )
        };
        if side > 0. {
            frame.push(shell("body", 0., bw, bh, radius as u8));
        }
        if laptop {
            frame.push(at(
                vector(
                    format!("{key}.base"),
                    VectorIcon::LaptopBase {
                        face,
                        edge,
                        lip: px(bw, 0.12) as u32,
                    },
                    extra,
                ),
                0.,
                bh,
                fw,
                extra,
            ));
        } else if desktop {
            frame.push(shell("neck", bh, px(bw, 0.16), neck, 0));
            frame.push(shell("foot", bh + neck, px(bw, 0.42), foot, foot as u8));
        }
        let mut screen = vec![at(
            surface(format!("{key}.background"), ColorRole::Surface, 0.),
            0.,
            0.,
            w,
            h,
        )];
        screen.push(at(build(v), 0., v.inset_top, w, v.content.height).with_hard_clip_rect());
        chrome::append(&mut screen, key, v);
        let r = (radius - side).max(2.);
        let display = View::group(format!("{key}.screen"), screen).with_clip_radii(CornerRadii {
            top_left: r,
            top_right: r,
            bottom_left: r,
            bottom_right: r,
        });
        frame.push(at(display, (fw - bw) / 2. + side, top, w, h));
        let fit = (available.width / fw).min(available.height / fh);
        let (width, height) = match (self.width, self.height) {
            (Some(x), Some(y)) => (x, y),
            (Some(x), None) => (x, x * fh / fw),
            (None, Some(y)) => (y * fw / fh, y),
            _ => (fw * fit, fh * fit),
        };
        let width = width.min(available.width);
        let height = height.min(available.height);
        let scale = (width / fw).min(height / fh);
        let group = at(
            View::group(format!("{key}.frame"), frame),
            (width - fw * scale) / 2.,
            (height - fh * scale) / 2.,
            fw,
            fh,
        );
        View::group(key.to_owned(), [group.with_scale(scale, scale, 0., 0.)]).with_layout(Layout {
            width: Some(width),
            height: Some(height),
            ..Default::default()
        })
    }
}
