//! Interactive Gallery scene using the same two channels as the host.
use super::{
    AppMotionController, AppMotionCurve, AppMotionRole, AppMotionScene, AppMotionScenes,
    AppMotionSpec, AppMotionSpeed, AppMotionTokens, MorphProgress,
};
use std::time::Duration;
use ui_core::{ColorRole, Layout, MaterialIcon, PhysicalShadow, View, Widget};

const DESCRIPTIONS: [&str; 8] = [
    "从触发源连接展开，效果与空间进度分层。",
    "同一导航状态跨横竖屏切换，高亮轨迹连续且可中断。",
    "出现、聚焦、悬停和启动应用复用可中断曲线。",
    "窗口开合、移动、缩放与工作区共享场景进度。",
    "连接弹窗与交错内容使用统一场景。",
    "缩略图位移、选中态与背景渐变。",
    "页面、标签、启动和空状态使用稳定容器。",
    "窗口分离与接回保持会话身份和连续进度。",
];

fn format_scene_motion(role: AppMotionRole, spec: AppMotionSpec) -> String {
    let speed = [
        AppMotionSpeed::Fast,
        AppMotionSpeed::Standard,
        AppMotionSpeed::Slow,
    ]
    .into_iter()
    .find(|&speed| AppMotionTokens::for_role(role, speed) == spec);
    let role = match speed {
        Some(speed) => format!("{role:?} · {speed:?}"),
        None => format!("{role:?}"),
    };
    let duration = spec.duration.as_millis();
    match spec.curve {
        AppMotionCurve::Spring {
            stiffness,
            damping_ratio,
            ..
        } => format!("{role} · 弹簧 {duration} 毫秒 · 刚度 {stiffness} · 阻尼比 {damping_ratio}"),
        AppMotionCurve::Cubic(x1, y1, x2, y2) => {
            format!("{role} · 三次贝塞尔 {duration} 毫秒 · ({x1}, {y1}, {x2}, {y2})")
        }
    }
}

/// Keep this object with the scene key. Call toggle on activation and
/// advance with the elapsed frame time until both channels have settled.
#[derive(Clone, Debug)]
pub struct AppMotionSceneDemo {
    scene: AppMotionScene,
    open: bool,
    spatial: AppMotionController,
    effects: AppMotionController,
}

impl AppMotionSceneDemo {
    pub fn new(scene: AppMotionScene, initially_open: bool) -> Self {
        let initial = if initially_open { 1.0 } else { 0.0 };
        Self {
            scene,
            open: initially_open,
            spatial: AppMotionController::new(AppMotionScenes::of(scene).spec, initial, false),
            effects: AppMotionController::new(
                AppMotionTokens::fade_for(AppMotionSpeed::Standard),
                initial,
                false,
            ),
        }
    }

    pub fn toggle(&mut self) {
        self.open = !self.open;
        let target = if self.open { 1.0 } else { 0.0 };
        self.spatial.retarget(target);
        self.effects.retarget(target);
    }

    pub fn spatial_progress(&self) -> MorphProgress {
        self.spatial.progress()
    }

    pub fn effects_progress(&self) -> MorphProgress {
        self.effects.channels().effects
    }

    pub fn is_animating(&self) -> bool {
        self.spatial.is_animating() || self.effects.is_animating()
    }

    pub fn advance(&mut self, elapsed: Duration, reduced: bool) -> bool {
        let changed = self.is_animating();
        for controller in [&mut self.spatial, &mut self.effects] {
            controller.set_reduce_motion(reduced);
            controller.advance(elapsed);
        }
        changed
    }

    pub fn view(&self, key: &str, width: f32) -> View {
        let definition = AppMotionScenes::of(self.scene);
        let travel = self.spatial_progress();
        let progress = self.effects_progress().value as f32;
        let scale = travel.lerp(definition.enter_scale, 1.0) as f32;
        let offset = travel.lerp_offset(definition.enter_offset, (0.0, 0.0));
        let visual = View::new(
            format!("{key}.surface"),
            Widget::Surface {
                color: ColorRole::SurfaceContainer,
                radius: travel.lerp(28.0, 18.0).max(0.0) as f32,
            },
        )
        .with_layout(Layout {
            padding: 14.0,
            gap: 4.0,
            min_height: 78.0,
            ..Layout::default()
        })
        .with_opacity(0.62 + 0.38 * progress)
        .with_translation(offset.0 as f32, offset.1 as f32)
        .with_scale(scale, scale, width / 2.0, 39.0)
        .with_physical_shadow(PhysicalShadow {
            elevation: 10.0 * progress,
            color: ColorRole::Shadow,
            alpha: 0.14,
            transparent_occluder: false,
        })
        .with_children([
            View::new(
                format!("{key}.icon"),
                Widget::Icon {
                    icon: MaterialIcon::AnimationRounded,
                    size: 24.0,
                    color: ColorRole::OnSurface,
                },
            ),
            View::text(format!("{key}.title"), definition.title, 15.0),
            View::text(
                format!("{key}.description"),
                DESCRIPTIONS[AppMotionScenes::ALL
                    .iter()
                    .position(|s| *s == self.scene)
                    .expect("registered scene")],
                13.0,
            ),
            View::text(
                format!("{key}.motion"),
                format_scene_motion(AppMotionRole::Spatial, self.spatial.spec),
                12.0,
            ),
            View::text(
                format!("{key}.effects"),
                format_scene_motion(AppMotionRole::Effects, self.effects.spec),
                12.0,
            ),
        ]);
        View::new(
            key,
            Widget::HitTarget {
                label: definition.title.into(),
            },
        )
        .with_semantic_expanded(self.open)
        .with_children([visual])
    }
}
