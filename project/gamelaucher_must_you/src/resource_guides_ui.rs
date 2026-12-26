//! Composition for the Flutter `ResourceGuides` section.

use rustui::core::{
    ButtonStyle, ColorRole, Command, Direction, Layout, MaterialIcon, TextFormat, View, Widget,
};
use rustui::material::AppExpressiveButton;

use crate::{
    resource_catalog_service::{ResourceGuide, ResourceGuideRoute},
    resource_guides::ResourceGuidesController,
};

pub fn view(controller: &ResourceGuidesController, width: f32, prefix: &str) -> View {
    let width = width.max(1.0);
    let mut children = vec![
        text(
            &format!("{prefix}.title"),
            "攻略",
            22.0,
            ColorRole::OnSurface,
            true,
        )
        .with_text_format(TextFormat {
            weight: 400.0,
            line_height: Some(28.0 / 22.0),
            platform_even_leading: true,
            ..TextFormat::default()
        }),
    ];
    if controller.loading() || controller.detail_loading() {
        children.push(
            View::new(
                format!("{prefix}.progress"),
                Widget::ProgressBar {
                    label: "正在加载攻略".into(),
                    value: None,
                    track: ColorRole::SurfaceContainerHighest,
                    thickness: 4.0,
                },
            )
            .with_layout(Layout {
                width: Some(width),
                height: Some(4.0),
                ..Layout::default()
            }),
        );
    }
    if let Some(error) = controller.error() {
        children.push(
            View::group(
                format!("{prefix}.error"),
                [
                    text(
                        &format!("{prefix}.error.text"),
                        error,
                        14.0,
                        ColorRole::Error,
                        false,
                    )
                    .with_layout(Layout {
                        grow: 1.0,
                        ..Layout::default()
                    }),
                    View::button(
                        format!("{prefix}.retry"),
                        "重试",
                        ButtonStyle::Text,
                    ),
                ],
            )
            .with_layout(Layout {
                width: Some(width),
                direction: Direction::Row,
                gap: 8.0,
                ..Layout::default()
            }),
        );
    }
    if !controller.loading() && controller.items().is_empty() && controller.error().is_none() {
        children.push(
            text(
                &format!("{prefix}.empty"),
                "暂无攻略。",
                14.0,
                ColorRole::OnSurface,
                false,
            )
            .with_layout(Layout {
                padding: 12.0,
                ..Layout::default()
            }),
        );
    }
    let selected_id = controller.selected().map(|guide| guide.id.as_str());
    for guide in controller.items() {
        children.push(guide_card(
            guide,
            width,
            prefix,
            selected_id == Some(guide.id.as_str()),
        ));
    }
    if controller.has_more() && !controller.loading() {
        children.push(View::button(
            format!("{prefix}.more"),
            "加载更多攻略",
            ButtonStyle::Text,
        ));
    }
    if let Some(selected) = controller.selected()
        && !controller.detail_loading()
    {
        if crate::browser_ui::is_browsable_url(&selected.source_url) {
            children.push(
                AppExpressiveButton::new("查看攻略来源", ButtonStyle::Text)
                    .icon(MaterialIcon::OpenInNewRounded)
                    .view(format!("{prefix}.source")),
            );
        }
        for (route_index, route) in selected.routes.iter().enumerate() {
            children.push(route_card(
                route,
                route_index,
                width - 32.0,
                prefix,
            ));
        }
    }
    View::group(prefix, children).with_layout(Layout {
        width: Some(width),
        gap: 8.0,
        stretch_children: true,
        ..Layout::default()
    })
}

pub fn handle_command(
    controller: &mut ResourceGuidesController,
    command: &Command,
    prefix: &str,
) -> bool {
    let Command::Click { key } = command else {
        return false;
    };
    if key == &format!("{prefix}.retry") {
        if controller.error().is_some() {
            controller.retry();
            return true;
        }
        return false;
    }
    if key == &format!("{prefix}.more") {
        if controller.has_more() && !controller.loading() {
            controller.load_more();
            return true;
        }
        return false;
    }
    let Some(id) = key.strip_prefix(&format!("{prefix}.guide.")) else {
        return false;
    };
    let Some(guide) = controller.items().iter().find(|guide| guide.id == id).cloned() else {
        return false;
    };
    controller.select(guide);
    true
}

fn guide_card(guide: &ResourceGuide, width: f32, prefix: &str, selected: bool) -> View {
    let key = format!("{prefix}.guide.{}", guide.id);
    let title = if guide.source.is_empty() {
        format!("攻略 {}", guide.id)
    } else {
        guide.source.clone()
    };
    let subtitle = format!(
        "{} · {} 个结局 · {} 个存档",
        guide.language, guide.ending_count, guide.save_count
    );
    let color = if selected {
        ColorRole::Primary
    } else {
        ColorRole::OnSurface
    };
    let labels = View::group(
        format!("{key}.labels"),
        [
            text(
                &format!("{key}.title"),
                &title,
                16.0,
                color,
                false,
            )
            .with_text_format(TextFormat {
                weight: 500.0,
                line_height: Some(24.0 / 16.0),
                platform_even_leading: true,
                ..TextFormat::default()
            }),
            text(
                &format!("{key}.subtitle"),
                &subtitle,
                14.0,
                ColorRole::OnSurfaceVariant,
                false,
            )
            .with_text_format(TextFormat {
                weight: 400.0,
                line_height: Some(20.0 / 14.0),
                platform_even_leading: true,
                ..TextFormat::default()
            }),
        ],
    )
    .with_layout(Layout {
        grow: 1.0,
        gap: 0.0,
        ..Layout::default()
    });
    let chevron = View::new(
        format!("{key}.chevron"),
        Widget::Icon {
            icon: MaterialIcon::ChevronRightRounded,
            size: 24.0,
            color,
        },
    )
    .with_layout(Layout {
        width: Some(24.0),
        height: Some(24.0),
        ..Layout::default()
    })
    .with_semantics_excluded();
    let surface = View::new(
        format!("{key}.surface"),
        Widget::Surface {
            color: ColorRole::SurfaceContainerLow,
            radius: 12.0,
        },
    )
    .with_layout(Layout {
        width: Some(width),
        direction: Direction::Row,
        padding: 12.0,
        gap: 16.0,
        ..Layout::default()
    })
    .with_children([labels, chevron]);
    View::new(
        key,
        Widget::HitTarget {
            label: format!("选择 {title}"),
        },
    )
    .with_layout(Layout {
        width: Some(width),
        ..Layout::default()
    })
    .with_children([surface])
}

fn route_card(route: &ResourceGuideRoute, index: usize, width: f32, prefix: &str) -> View {
    let key = format!("{prefix}.route.{index}");
    let outer_width = width.max(1.0);
    let width = (outer_width - 32.0).max(1.0);
    let mut children = vec![
        text(
            &format!("{key}.title"),
            if route.title.is_empty() {
                "路线"
            } else {
                &route.title
            },
            16.0,
            ColorRole::OnSurface,
            false,
        )
        .with_text_format(TextFormat {
            weight: 500.0,
            line_height: Some(24.0 / 16.0),
            platform_even_leading: true,
            ..TextFormat::default()
        }),
    ];
    for (segment_index, segment) in route.segments.iter().enumerate() {
        let segment_key = format!("{key}.segment.{segment_index}");
        let mut parts = Vec::new();
        if !segment.from.is_empty() || !segment.to.is_empty() {
            let mut labels = Vec::new();
            if !segment.from.is_empty() {
                labels.push(segment.from.as_str());
            }
            if !segment.to.is_empty() {
                labels.push(segment.to.as_str());
            }
            parts.push(
                text(
                    &format!("{segment_key}.nodes"),
                    &labels.join(" → "),
                    14.0,
                    ColorRole::OnSurface,
                    false,
                )
                .with_text_format(TextFormat {
                    weight: 500.0,
                    line_height: Some(20.0 / 14.0),
                    platform_even_leading: true,
                    ..TextFormat::default()
                })
                .with_layout(Layout {
                    width: Some(width),
                    ..Layout::default()
                }),
            );
        }
        if !segment.condition.is_empty() {
            parts.push(
                text(
                    &format!("{segment_key}.condition"),
                    &format!("条件：{}", segment.condition),
                    14.0,
                    ColorRole::OnSurface,
                    false,
                )
                .with_layout(Layout {
                    width: Some(width),
                    ..Layout::default()
                }),
            );
        }
        for (step_index, step) in segment.steps.iter().enumerate() {
            let step_key = format!("{segment_key}.step.{step_index}");
            let prefix_text = if step.kind.is_empty() {
                String::new()
            } else {
                format!("【{}】", step_label(&step.kind))
            };
            let mut step_children = vec![
                text(
                    &format!("{step_key}.text"),
                    &format!("{prefix_text}{}", step.text),
                    14.0,
                    ColorRole::OnSurface,
                    false,
                )
                .with_layout(Layout {
                    width: Some(width),
                    ..Layout::default()
                }),
            ];
            if let Some(remark) = &step.remark {
                step_children.push(
                    text(
                        &format!("{step_key}.remark"),
                        remark,
                        12.0,
                        ColorRole::OnSurfaceVariant,
                        false,
                    )
                    .with_layout(Layout {
                        width: Some(width),
                        ..Layout::default()
                    }),
                );
            }
            if !step.alternatives.is_empty() {
                step_children.push(
                    text(
                        &format!("{step_key}.alternatives"),
                        &format!("可选：{}", step.alternatives.join(" / ")),
                        12.0,
                        ColorRole::OnSurfaceVariant,
                        false,
                    )
                    .with_layout(Layout {
                        width: Some(width),
                        ..Layout::default()
                    }),
                );
            }
            parts.push(
                View::group(step_key, step_children).with_layout(Layout {
                    width: Some(width),
                    gap: 0.0,
                    ..Layout::default()
                }),
            );
        }
        children.push(
            View::group(segment_key, parts).with_layout(Layout {
                width: Some(width),
                gap: 4.0,
                ..Layout::default()
            }),
        );
    }
    View::new(
        format!("{key}.surface"),
        Widget::Surface {
            color: ColorRole::SurfaceContainerLow,
            radius: 12.0,
        },
    )
    .with_layout(Layout {
        width: Some(outer_width),
        padding: 16.0,
        gap: 4.0,
        stretch_children: true,
        ..Layout::default()
    })
    .with_children(children)
}

fn step_label(kind: &str) -> &str {
    match kind {
        "choice" => "选择",
        "save" => "存档",
        "heading" => "章节",
        "ending" => "结局",
        other => other,
    }
}

fn text(key: &str, value: &str, size: f32, color: ColorRole, heading: bool) -> View {
    View::new(
        key,
        Widget::Text {
            text: value.into(),
            size,
            color,
            heading,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource_catalog_service::CatalogService;
    use rustui::{
        core::Size,
        material::{Theme, ThemeConfig, measure_styled},
        render::CpuRenderer,
    };
    use serde_json::{Value, json};
    use std::{thread, time::Duration};

    fn settle(controller: &mut ResourceGuidesController) {
        for _ in 0..2000 {
            controller.poll();
            if !controller.is_busy() {
                return;
            }
            thread::sleep(Duration::from_millis(1));
        }
        panic!("guide worker did not settle");
    }

    fn controller() -> ResourceGuidesController {
        let service = CatalogService::from_fn(|raw| {
            let request: Value = serde_json::from_str(raw).expect("request JSON");
            match request["method"].as_str().unwrap_or_default() {
                "catalog.guides" => json!({"ok": true, "error": null, "result": {
                    "items": [{
                        "id": "g1", "workId": "86", "source": "来源攻略",
                        "sourceUrl": "https://guides.example/86", "language": "zh-Hans",
                        "endingCount": 3, "saveCount": 5, "routes": []
                    }]
                }}).to_string(),
                "catalog.guide" => json!({"ok": true, "error": null, "result": {
                    "id": "g1", "workId": "86", "source": "来源攻略",
                    "sourceUrl": "https://guides.example/86", "language": "zh-Hans",
                    "endingCount": 3, "saveCount": 5,
                    "routes": [{"title": "主线", "segments": [{
                        "from": "开始", "to": "结局甲", "condition": "选择正确",
                        "steps": [{"kind": "choice", "text": "相信她", "remark": "关键选项",
                                   "alternatives": ["离开", "等待"]}]
                    }]}]
                }}).to_string(),
                other => panic!("unexpected {other}"),
            }
        });
        let mut controller = ResourceGuidesController::with_service("86", service);
        controller.activate();
        settle(&mut controller);
        controller
    }

    fn layout(
        view: View,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> rustui::core::UiTree {
        let mut tree = rustui::core::UiTree::default();
        tree.reconcile(view).expect("guide view has unique keys");
        tree.layout_styled(Size::new(width, height), |text, size, width, format| {
            measure_styled(font, theme, text, size, width, format)
        })
        .expect("guide view lays out");
        tree
    }

    #[test]
    fn source_text_and_decoded_route_steps_render_through_shared_widgets() {
        let mut controller = controller();
        let theme = Theme::new(ThemeConfig::default());
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let prefix = "resource-detail-guides";
        let list = view(&controller, 900.0, prefix);
        let tree = layout(list, 900.0, 700.0, &theme, &mut font);
        let snapshot = tree.snapshot(3);
        for expected in [
            "来源攻略",
            "zh-Hans · 3 个结局 · 5 个存档",
        ] {
            assert!(snapshot.nodes.iter().any(|node| {
                matches!(&node.widget, Widget::Text { text, .. } if text == expected)
            }), "missing {expected}");
        }
        assert!(handle_command(
            &mut controller,
            &Command::Click {
                key: format!("{prefix}.guide.g1")
            },
            prefix,
        ));
        settle(&mut controller);
        let detail = view(&controller, 900.0, prefix);
        let tree = layout(detail, 900.0, 1200.0, &theme, &mut font);
        let snapshot = tree.snapshot(3);
        for expected in [
            "主线",
            "开始 → 结局甲",
            "条件：选择正确",
            "【选择】相信她",
            "关键选项",
            "可选：离开 / 等待",
        ] {
            assert!(snapshot.nodes.iter().any(|node| {
                matches!(&node.widget, Widget::Text { text, .. } if text == expected)
            }), "missing {expected}");
        }
        assert!(!snapshot.nodes.iter().any(|node| {
            matches!(&node.widget, Widget::Text { text, .. } if text == "查看攻略来源")
        }), "no dead browser action is shown");
    }
}
