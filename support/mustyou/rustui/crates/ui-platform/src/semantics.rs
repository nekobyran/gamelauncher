//! Host-neutral semantics translated through AccessKit (Apache-2.0).
//! <https://github.com/AccessKit/accesskit>

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SemanticRole {
    Group,
    TabList,
    Tab,
    Dialog,
    Heading,
    Text,
    Button,
    Switch,
    CheckBox,
    Radio,
    TextInput,
    Slider,
    Progress,
    ScrollView,
    Separator,
    ContentInfo,
    Region,
    Link,
    Image,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SemanticBounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SemanticRange {
    pub value: f64,
    pub min: f64,
    pub max: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SemanticNode {
    pub id: u64,
    pub parent: Option<u64>,
    pub role: SemanticRole,
    pub name: String,
    pub value: Option<String>,
    pub bounds: SemanticBounds,
    pub disabled: bool,
    /// Expose the node's role and value without advertising input actions.
    pub input_excluded: bool,
    pub obscured_input: bool,
    pub checked: Option<bool>,
    pub selected: Option<bool>,
    pub expanded: Option<bool>,
    pub range: Option<SemanticRange>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Semantics {
    pub root: u64,
    pub focus: Option<u64>,
    pub nodes: Vec<SemanticNode>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SemanticAction {
    Focus,
    Click,
    Expand,
    Collapse,
    SetText(String),
    SetNumber(f64),
    Increment,
    Decrement,
}

#[cfg(all(
    feature = "accessibility",
    any(target_os = "windows", target_os = "linux", target_os = "macos")
))]
mod adapter {
    use super::*;
    use accesskit::{
        Action, ActionData, ActionRequest, Node, NodeId, Rect, Role, Toggled, TreeId, TreeInfo,
        TreeUpdate,
    };
    use std::collections::HashMap;

    pub(crate) fn tree(semantics: &Semantics, scale: f64) -> TreeUpdate {
        let mut children: HashMap<u64, Vec<NodeId>> = HashMap::new();
        for item in &semantics.nodes {
            if let Some(parent) = item.parent {
                children.entry(parent).or_default().push(NodeId(item.id));
            }
        }
        let nodes = semantics
            .nodes
            .iter()
            .map(|item| {
                let role = if item.id == semantics.root {
                    Role::Window
                } else {
                    match item.role {
                        SemanticRole::ContentInfo => Role::ContentInfo,
                        SemanticRole::Region => Role::Region,
                        SemanticRole::Link => Role::Link,
                        SemanticRole::Image => Role::Image,
                        SemanticRole::Group => Role::Group,
                        SemanticRole::TabList => Role::TabList,
                        SemanticRole::Tab => Role::Tab,
                        SemanticRole::Dialog => Role::Dialog,
                        SemanticRole::Heading => Role::Heading,
                        SemanticRole::Text => Role::Label,
                        SemanticRole::Button => Role::Button,
                        SemanticRole::Switch => Role::Switch,
                        SemanticRole::CheckBox => Role::CheckBox,
                        SemanticRole::Radio => Role::RadioButton,
                        SemanticRole::TextInput if item.obscured_input => Role::PasswordInput,
                        SemanticRole::TextInput => Role::TextInput,
                        SemanticRole::Slider => Role::Slider,
                        SemanticRole::Progress => Role::ProgressIndicator,
                        SemanticRole::ScrollView => Role::ScrollView,
                        SemanticRole::Separator => Role::Splitter,
                    }
                };
                let mut node = Node::new(role);
                if item.role == SemanticRole::Dialog {
                    node.set_modal();
                }
                let bounds = item.bounds;
                node.set_bounds(Rect {
                    x0: bounds.x * scale,
                    y0: bounds.y * scale,
                    x1: (bounds.x + bounds.width) * scale,
                    y1: (bounds.y + bounds.height) * scale,
                });
                node.set_children(children.remove(&item.id).unwrap_or_default());
                if !item.name.is_empty() {
                    if item.role == SemanticRole::Text {
                        node.set_value(item.name.as_str());
                    } else {
                        node.set_label(item.name.as_str());
                    }
                }
                if let Some(value) = &item.value {
                    if item.role == SemanticRole::Link {
                        node.set_url(value.as_str());
                    } else if item.role == SemanticRole::Switch {
                        node.set_description(value.as_str());
                    } else {
                        node.set_value(value.as_str());
                    }
                }
                if let Some(checked) = item.checked {
                    node.set_toggled(Toggled::from(checked));
                }
                if let Some(selected) = item.selected {
                    node.set_selected(selected);
                }
                if let Some(expanded) = item.expanded {
                    node.set_expanded(expanded);
                }
                if let Some(range) = item.range {
                    if item.role == SemanticRole::ScrollView {
                        node.set_scroll_y(range.value);
                        node.set_scroll_y_min(range.min);
                        node.set_scroll_y_max(range.max);
                    } else {
                        node.set_numeric_value(range.value);
                        node.set_min_numeric_value(range.min);
                        node.set_max_numeric_value(range.max);
                    }
                }
                if item.disabled {
                    node.set_disabled();
                } else if !item.input_excluded {
                    if item.expanded.is_some() {
                        node.add_action(Action::Expand);
                        node.add_action(Action::Collapse);
                    }
                    match item.role {
                        SemanticRole::Button
                        | SemanticRole::Link
                        | SemanticRole::Tab
                        | SemanticRole::Switch
                        | SemanticRole::CheckBox
                        | SemanticRole::Radio => {
                            node.add_action(Action::Focus);
                            node.add_action(Action::Click);
                        }
                        SemanticRole::TextInput => {
                            node.add_action(Action::Focus);
                            node.add_action(Action::SetValue);
                        }
                        SemanticRole::ScrollView => {
                            if let Some(range) = item.range {
                                if range.value < range.max {
                                    node.add_action(Action::ScrollDown);
                                }
                                if range.value > range.min {
                                    node.add_action(Action::ScrollUp);
                                }
                            }
                        }
                        SemanticRole::Slider => {
                            node.add_action(Action::Focus);
                            node.add_action(Action::SetValue);
                            node.add_action(Action::Increment);
                            node.add_action(Action::Decrement);
                        }
                        _ => (),
                    }
                }
                (NodeId(item.id), node)
            })
            .collect();
        TreeUpdate {
            nodes,
            tree: Some(TreeInfo::new(NodeId(semantics.root))),
            tree_id: TreeId::ROOT,
            focus: NodeId(semantics.focus.unwrap_or(semantics.root)),
        }
    }

    pub(crate) fn action(request: ActionRequest) -> Option<(u64, SemanticAction)> {
        let action = match (request.action, request.data) {
            (Action::Focus, _) => SemanticAction::Focus,
            (Action::Click, _) => SemanticAction::Click,
            (Action::Expand, _) => SemanticAction::Expand,
            (Action::Collapse, _) => SemanticAction::Collapse,
            (Action::Increment | Action::ScrollDown, _) => SemanticAction::Increment,
            (Action::Decrement | Action::ScrollUp, _) => SemanticAction::Decrement,
            (Action::SetValue, Some(ActionData::Value(value))) => {
                SemanticAction::SetText(value.to_string())
            }
            (Action::SetValue, Some(ActionData::NumericValue(value))) => {
                SemanticAction::SetNumber(value)
            }
            _ => return None,
        };
        Some((request.target_node.0, action))
    }
}

#[cfg(all(
    feature = "accessibility",
    any(target_os = "windows", target_os = "linux", target_os = "macos")
))]
pub(crate) use adapter::{action, tree};

#[cfg(all(
    test,
    feature = "accessibility",
    any(target_os = "windows", target_os = "linux", target_os = "macos")
))]
mod tests {
    use super::*;

    #[test]
    fn category_tab_accessibility_maps_roles_and_menu_actions() {
        use accesskit::{Action, ActionRequest, NodeId, Role, TreeId};
        let node = |id, parent, role, selected, expanded, disabled| SemanticNode {
            id,
            parent,
            role,
            selected,
            expanded,
            disabled,
            name: String::new(),
            value: None,
            input_excluded: false,
            obscured_input: false,
            checked: None,
            range: None,
            bounds: SemanticBounds {
                x: 0.0,
                y: 0.0,
                width: 48.0,
                height: 48.0,
            },
        };
        let semantics = Semantics {
            root: 1,
            focus: None,
            nodes: vec![
                node(1, None, SemanticRole::Group, None, None, false),
                node(2, Some(1), SemanticRole::TabList, None, None, false),
                node(3, Some(2), SemanticRole::Tab, Some(false), None, false),
                node(4, Some(1), SemanticRole::Button, None, Some(false), false),
                node(5, Some(1), SemanticRole::Button, None, Some(false), true),
            ],
        };
        let update = tree(&semantics, 1.0);
        let find = |id| {
            &update
                .nodes
                .iter()
                .find(|(node_id, _)| *node_id == NodeId(id))
                .unwrap()
                .1
        };
        assert_eq!(find(2).role(), Role::TabList);
        assert_eq!(find(3).role(), Role::Tab);
        assert_eq!(find(3).is_selected(), Some(false));
        assert!(find(3).supports_action(Action::Click));
        assert!(find(4).supports_action(Action::Expand));
        assert!(find(4).supports_action(Action::Collapse));
        assert!(!find(5).supports_action(Action::Expand));
        for (input, expected) in [
            (Action::Expand, SemanticAction::Expand),
            (Action::Collapse, SemanticAction::Collapse),
        ] {
            assert_eq!(
                action(ActionRequest {
                    action: input,
                    target_tree: TreeId::ROOT,
                    target_node: NodeId(4),
                    data: None
                }),
                Some((4, expected))
            );
        }
    }

    #[test]
    fn semantic_expanded_preserves_false_true_and_absence_in_accesskit_updates() {
        let mut semantics = Semantics {
            root: 1,
            focus: Some(2),
            nodes: vec![
                SemanticNode {
                    id: 1,
                    parent: None,
                    role: SemanticRole::Group,
                    name: String::new(),
                    value: None,
                    bounds: SemanticBounds {
                        x: 0.0,
                        y: 0.0,
                        width: 100.0,
                        height: 100.0,
                    },
                    disabled: false,
                    input_excluded: false,
                    obscured_input: false,
                    checked: None,
                    selected: None,
                    expanded: None,
                    range: None,
                },
                SemanticNode {
                    id: 2,
                    parent: Some(1),
                    role: SemanticRole::Button,
                    name: "Submenu".into(),
                    value: None,
                    bounds: SemanticBounds {
                        x: 0.0,
                        y: 0.0,
                        width: 48.0,
                        height: 48.0,
                    },
                    disabled: false,
                    input_excluded: false,
                    obscured_input: false,
                    checked: None,
                    selected: None,
                    expanded: None,
                    range: None,
                },
            ],
        };
        for expected in [None, Some(false), Some(true), None, Some(false)] {
            semantics.nodes[1].expanded = expected;
            let update = tree(&semantics, 1.0);
            let button = update
                .nodes
                .iter()
                .find(|(id, _)| *id == accesskit::NodeId(2))
                .unwrap();
            assert_eq!(button.1.is_expanded(), expected);
        }
    }
}
