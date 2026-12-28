//! View adapters for the public content, numeric input and pagination builders.
use super::{ExpressiveNode, Ident, Span, TokenStream, quote};

#[derive(Clone, Copy)]
pub(super) struct Spec {
    module: &'static str,
    pub required: &'static [&'static str],
    pub optional: &'static [&'static str],
}

pub(super) fn spec(name: &str) -> Option<Spec> {
    let (module, required, optional): (_, &'static [&str], &'static [&str]) = match name {
        "TextField" => (
            "input",
            &["label"],
            &["value", "hint", "multiline", "disabled", "prefix_icon"],
        ),
        "FilledButton" | "OutlinedButton" | "TextButton" => (
            "material",
            &["label"],
            &["size", "selected", "disabled", "loading", "width"],
        ),
        "Checkbox" => ("core", &["label"], &["checked", "disabled"]),
        "RadioButton" => ("core", &["label"], &["selected", "disabled"]),
        "LinearProgressIndicator" => ("core", &["label", "value"], &[]),
        "TriStateTile" => (
            "settings_tiles",
            &["title", "state"],
            &["subtitle", "icon", "disabled", "error"],
        ),
        "SegmentedTile" => (
            "settings_tiles",
            &["title", "options", "selected"],
            &["subtitle", "icon", "disabled", "error"],
        ),
        "AppAspectRatio" => ("layouts", &["model", "available"], &[]),
        "AppMockup" => ("feedback", &["model", "available"], &[]),
        "AppFooter" => ("feedback", &["model", "window_width"], &[]),
        "AppDatePicker" | "AppTimePicker" | "AppDateTimePicker" | "AppDateRangePicker" => {
            ("feedback", &["model", "font", "available"], &[])
        }
        "AppExpressiveIconButton" => ("material", &["model"], &[]),
        "AppAnimate" => ("motion", &["model", "font", "theme"], &[]),
        "AppExpressiveDivider" | "AppAnchor" => ("feedback", &["model", "available"], &[]),
        "AppTimelineChart" => ("data_ext", &["model", "available"], &[]),
        "AppPill" | "AppStack" | "AppTooltip" | "AppBox" | "AppIcon" | "AppIconButton" => {
            ("feedback", &["model"], &[])
        }
        "AppContainer" => ("feedback", &["model", "available", "window_width"], &[]),
        "AppDivider" | "AppSpoiler" => ("feedback", &["model", "font", "available"], &[]),
        "AppPageLayout" | "AppScrollZone" => ("feedback", &["model", "size"], &[]),
        "AppSidebarTrigger" => ("feedback", &["model", "host", "available"], &[]),
        "AppCarousel" => ("feedback", &["model", "width", "theme"], &[]),
        "AppExpressiveBadge" | "AppBadge" | "AppCalendar" => ("feedback", &["model", "font"], &[]),
        "AppMaterialShape"
        | "AppLoadingIndicator"
        | "AppCheckbox"
        | "AppRadio"
        | "AppRadioGroup"
        | "AppSwipeToDismiss"
        | "AppAvatar"
        | "AppLogo"
        | "AppBlockquote"
        | "AppForm"
        | "AppFieldset" => ("feedback", &["model"], &[]),
        "AppEmptyState" => ("feedback", &["title", "message"], &["icon", "action"]),
        "AppErrorState" => ("feedback", &["title", "message"], &["retry_key"]),
        "AppStatistic" => ("feedback", &["label", "value"], &["delta", "trend"]),
        "AppMeter" => ("feedback", &["label", "value"], &["min", "max", "frame"]),
        "AppRating" => (
            "feedback",
            &["label", "value"],
            &["max", "read_only", "rtl"],
        ),
        "AppSkeleton" => ("feedback", &["lines"], &["line_height", "frame"]),
        "AppCommandPalette" | "AppConfirm" => ("command_ext", &["model"], &[]),
        "AppMultiSelect" | "AppOtpInput" => ("input_ext", &["model"], &[]),
        "AppPropertyGrid" => ("workspace_ext", &["model"], &[]),
        "AppSplitPane" => ("workspace_ext", &["model", "first", "second"], &[]),
        "AppAttachedCard" | "AppAttachedCardExpand" => {
            ("controls", &["model", "child", "child_size"], &["color"])
        }
        "AppFadeExpandTransition" => (
            "motion",
            &["model", "child", "child_size", "reduce_motion"],
            &[],
        ),
        "AppCardMorphRevealTransition" => ("card_morph", &["model", "child"], &[]),
        "AppMasterDetailContentViewport" => ("layouts", &["model", "child"], &["rtl"]),
        "AppAdaptiveMasterDetailController" => {
            ("layouts", &["model", "master", "detail"], &["colors"])
        }
        "AppLocalPageSwitcher" => ("motion", &["model", "viewport", "page"], &[]),
        "AppDynamicIslandMessage" => ("notification", &["model", "width", "reduce_motion"], &[]),
        "AppFilePickerButton" => (
            "controls",
            &["model", "viewport", "desktop"],
            &["host", "motion", "transparent_window"],
        ),
        "AppButtonSegments" => (
            "material",
            &["options", "selected", "multi_select"],
            &["rtl"],
        ),
        "AppTimeline" => ("data_ext", &["entries"], &[]),
        "AppDataList" => (
            "data_ext",
            &["model", "total", "scroll", "viewport", "build_row"],
            &["width"],
        ),
        "AppPagination" => ("data_ext", &["page", "page_size", "total"], &[]),
        "AppNumberInput" => (
            "input_ext",
            &["value", "min", "max", "step"],
            &["precision", "label"],
        ),
        _ => {
            let call = super::retained::lookup(name)?;
            (call.module, call.fields, &[])
        }
    };
    Some(Spec {
        module,
        required,
        optional,
    })
}

impl Spec {
    pub(super) fn expand(self, node: &ExpressiveNode) -> TokenStream {
        let name = &node.name;
        let module = Ident::new(self.module, Span::mixed_site());
        let local = |field: &str| Ident::new(&format!("__rustui_{field}"), Span::mixed_site());
        let component = local("component");
        let key = local("key");
        let key = quote!(::std::convert::AsRef::<str>::as_ref(&(#key)));
        // Evaluate expressions exactly once and in declaration order.
        let arguments = node.fields.iter().map(|(field, expr)| {
            let var = local(&field.to_string());
            quote!(let #var = #expr;)
        });
        let optional = |prop: &str, fallback: TokenStream| {
            if node.fields.iter().any(|(key, _)| key == prop) {
                let var = local(prop);
                quote!(#var)
            } else {
                fallback
            }
        };
        if let Some(call) = super::retained::lookup(&name.to_string()) {
            let method = Ident::new(call.method, Span::mixed_site());
            let model = local("model");
            let receiver = match name.to_string().as_str() {
                "AppMaterialNameDialog" | "AppMaterialTextInputDialog" => {
                    Ident::new("AppMaterialPromptModal", Span::mixed_site())
                }
                "AppLiquidGlassPageOverlay" => Ident::new("AppLiquidGlassPage", Span::mixed_site()),
                kind if kind.ends_with("Semantics") => {
                    Ident::new(kind.trim_end_matches("Semantics"), Span::mixed_site())
                }
                _ => name.clone(),
            };
            let base = call.keyed.then(|| quote!(#key,));
            let params = call.fields[1..].iter().map(|field| local(field));
            return quote! {{
                #(#arguments)*
                ::rustui::flutterdesign::#module::#receiver::#method(#model, #base #(#params),*)
            }};
        }
        if name == "AppButtonSegments" {
            let options = local("options");
            let selected = local("selected");
            let multi = local("multi_select");
            let rtl = optional("rtl", quote!(false));
            return quote! {{
                #(#arguments)*
                ::rustui::material::AppConnectedButtonGroup::segments(#options, #selected, #multi)
                    .view_directional(#key, #rtl)
            }};
        }
        if name == "AppTimeline" {
            let entries = local("entries");
            return quote! {{
                #(#arguments)*
                ::rustui::flutterdesign::data_ext::AppTimeline::view(#key, #entries)
            }};
        }
        if self.required.contains(&"model") {
            // Borrow the caller's model. Rebuilding a view must not reset focus,
            // selection, search queries, or the current split ratio.
            let model = local("model");
            let ty = if self.module == "material" {
                quote!(::rustui::material::#name)
            } else {
                quote!(::rustui::flutterdesign::#module::#name)
            };
            let render = match name.to_string().as_str() {
                "AppDatePicker" | "AppTimePicker" | "AppDateTimePicker" | "AppDateRangePicker" => {
                    let font = local("font");
                    let available = local("available");
                    quote!(#ty::view(#model,#key,#font,#available))
                }
                "AppAnimate" => {
                    let font = local("font");
                    let theme = local("theme");
                    quote!(#ty::view(#model,#key,#font,|role|(#theme).color(role)))
                }
                "AppExpressiveDivider" | "AppAnchor" | "AppTimelineChart" => {
                    let available = local("available");
                    quote!(#ty::view(#model,#key,#available))
                }
                "AppContainer" => {
                    let available = local("available");
                    let window = local("window_width");
                    quote!(#ty::view(#model,#key,#available,#window))
                }
                "AppDivider" | "AppSpoiler" => {
                    let font = local("font");
                    let available = local("available");
                    quote!(#ty::view(#model,#key,#font,#available))
                }
                "AppPageLayout" | "AppScrollZone" => {
                    let size = local("size");
                    quote!(#ty::view(#model,#key,#size))
                }
                "AppSidebarTrigger" => {
                    let host = local("host");
                    let available = local("available");
                    quote!(#ty::view(#model,#key,#host,#available))
                }
                "AppCarousel" => {
                    let width = local("width");
                    let theme = local("theme");
                    quote!(#ty::view(#model,#key,#width,|role| (#theme).color(role)))
                }
                "AppExpressiveBadge" | "AppBadge" | "AppCalendar" => {
                    let font = local("font");
                    quote!(#ty::view(#model, #key, #font))
                }
                "AppAspectRatio" | "AppMockup" => {
                    let available = local("available");
                    quote!(#ty::view(#model, #key, #available))
                }
                "AppFooter" => {
                    let width = local("window_width");
                    quote!(#ty::view(#model, #key, #width))
                }
                "AppAttachedCard" | "AppAttachedCardExpand" => {
                    let child = local("child");
                    let size = local("child_size");
                    if node.fields.iter().any(|(field, _)| field == "color") {
                        let color = local("color");
                        quote!(#ty::view_with_color(#model, #key, #child, #size, #color))
                    } else {
                        quote!(#ty::view(#model, #key, #child, #size))
                    }
                }
                "AppFadeExpandTransition" => {
                    let child = local("child");
                    let size = local("child_size");
                    let reduce = local("reduce_motion");
                    quote!(#ty::view(#model, #key, #child, #size, #reduce))
                }
                "AppCardMorphRevealTransition" => {
                    let child = local("child");
                    quote!(#ty::view(#model, #key, #child))
                }
                "AppMasterDetailContentViewport" => {
                    let child = local("child");
                    let rtl = optional("rtl", quote!(false));
                    quote!(#ty::view(#model, #key, #child, #rtl))
                }
                "AppAdaptiveMasterDetailController" => {
                    let master = local("master");
                    let detail = local("detail");
                    let colors = optional("colors", quote!(::core::default::Default::default()));
                    quote!(#ty::view(#model, #key, #master, #detail, #colors))
                }
                "AppLocalPageSwitcher" => {
                    let viewport = local("viewport");
                    let page = local("page");
                    quote!(#ty::view(#model, #key, #viewport, #page))
                }
                "AppDynamicIslandMessage" => {
                    let width = local("width");
                    let reduce = local("reduce_motion");
                    quote!(#ty::mount(#model, #key, #width, #reduce))
                }
                "AppFilePickerButton" => {
                    let viewport = local("viewport");
                    let desktop = local("desktop");
                    let transparent = optional("transparent_window", quote!(false));
                    let motion = optional("motion", quote!(::core::option::Option::None));
                    let host = optional(
                        "host",
                        quote!(#ty::trigger_view_with_motion(#model, #key, #motion)),
                    );
                    quote!(#ty::mount_in_window(#model, #key, #host, #viewport, #desktop, #motion, #transparent))
                }
                "AppSplitPane" => {
                    let first = local("first");
                    let second = local("second");
                    quote!(#ty::view(#model, #key, #first, #second))
                }
                "AppDataList" => {
                    let total = local("total");
                    let scroll = local("scroll");
                    let viewport = local("viewport");
                    let row = local("build_row");
                    if node.fields.iter().any(|(field, _)| field == "width") {
                        let width = local("width");
                        quote!(#ty::view_sized(#model, #key, #total, #scroll, #viewport, #width, #row))
                    } else {
                        quote!(#ty::view(#model, #key, #total, #scroll, #viewport, #row))
                    }
                }
                _ => quote!(#ty::view(#model, #key)),
            };
            return quote! {{
                #(#arguments)*
                #render
            }};
        }
        if self.module == "input" {
            let label = local("label");
            let value = optional("value", quote!(""));
            let hint = optional("hint", quote!(""));
            let multiline = optional("multiline", quote!(false));
            let disabled = optional("disabled", quote!(false));
            let prefix = node
                .fields
                .iter()
                .find(|(field, _)| field == "prefix_icon")
                .map(|_| {
                    let icon = local("prefix_icon");
                    quote!(.with_input_prefix_icon(#icon))
                });
            return quote! {{
                #(#arguments)*
                ::rustui::core::View::new(#key, ::rustui::core::Widget::Input {
                    label: ::std::convert::Into::into(#label),
                    value: ::std::convert::Into::into(#value),
                    hint: ::std::convert::Into::into(#hint),
                    multiline: #multiline,
                }).disabled(#disabled) #prefix
            }};
        }
        if self.module == "material" {
            let label = local("label");
            let style = Ident::new(name.to_string().trim_end_matches("Button"), name.span());
            let assignments = node
                .fields
                .iter()
                .filter_map(|(field, _)| {
                    let prop = field.to_string();
                    if !self.optional.contains(&prop.as_str()) {
                        return None;
                    }
                    let var = local(&prop);
                    Some(quote!(#component.#field = #var;))
                })
                .collect::<Vec<_>>();
            let mutable = (!assignments.is_empty()).then(|| quote!(mut));
            return quote! {{
                #(#arguments)*
                let #mutable #component = ::rustui::material::AppExpressiveButton::new(
                    #label, ::rustui::core::ButtonStyle::#style
                );
                #(#assignments)*
                #component.view(#key)
            }};
        }
        if self.module == "core" {
            let label = local("label");
            let label = quote!(::std::convert::Into::<::std::string::String>::into(#label));
            let disabled = optional("disabled", quote!(false));
            let widget = match name.to_string().as_str() {
                "Checkbox" => {
                    let checked = optional("checked", quote!(false));
                    quote!(::rustui::core::Widget::Checkbox { label: #label, checked: #checked })
                }
                "RadioButton" => {
                    let selected = optional("selected", quote!(false));
                    quote!(::rustui::core::Widget::Radio { label: #label, selected: #selected })
                }
                _ => {
                    let value = local("value");
                    quote!(::rustui::core::Widget::Progress { label: #label, value: #value })
                }
            };
            return quote! {{
                #(#arguments)*
                ::rustui::core::View::new(#key, #widget).disabled(#disabled)
            }};
        }
        if self.module == "settings_tiles" {
            let title = local("title");
            let configure = node.fields.iter().filter_map(|(field, _)| {
                let prop = field.to_string();
                if !self.optional.contains(&prop.as_str()) {
                    return None;
                }
                let var = local(&prop);
                Some(quote!(.#field(#var)))
            });
            let tile = quote!(::rustui::flutterdesign::settings_tiles::AppSettingsTile::new(#title) #(#configure)*);
            let call = if name == "TriStateTile" {
                let state = local("state");
                quote!(::rustui::flutterdesign::settings_tiles::tri_state_tile(#key, #tile, #state))
            } else {
                let options = local("options");
                let selected = local("selected");
                quote!(::rustui::flutterdesign::settings_tiles::segmented_tile(
                    #key, #tile, &#options, ::std::convert::AsRef::<str>::as_ref(&#selected)
                ))
            };
            return quote! {{ #(#arguments)* #call }};
        }
        let inputs = self.required.iter().map(|field| local(field));
        let mut configure = Vec::new();
        let mut view = quote!(#component.view(#key));
        for (field, _) in &node.fields {
            let prop = field.to_string();
            if !self.optional.contains(&prop.as_str()) {
                continue;
            }
            let var = local(&prop);
            match (name.to_string().as_str(), prop.as_str()) {
                ("AppMeter", "frame") => view = quote!(#component.bar(#key, #var)),
                ("AppSkeleton", "frame") => view = quote!(#component.frame(#key, #var)),
                ("AppRating", "rtl") => view = quote!(#component.view_with_direction(#key, #var)),
                ("AppRating", "max" | "read_only") => {
                    configure.push(quote!(#component = #component.#field(#var);))
                }
                ("AppNumberInput", "precision") => {
                    configure.push(quote!(#component.set_precision(#var);))
                }
                ("AppNumberInput", "label") => view = quote!(#component.view_labeled(#key, #var)),
                _ => configure.push(quote!(#component.#field = #var;)),
            }
        }
        let mutable = (!configure.is_empty()).then(|| quote!(mut));
        quote! {{
            #(#arguments)*
            let #mutable #component = ::rustui::flutterdesign::#module::#name::new(#(#inputs),*);
            #(#configure)*
            #view
        }}
    }
}
