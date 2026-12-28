mod content;
mod retained;

use std::collections::HashSet;

use proc_macro2::TokenTree;
use proc_macro2::{Ident, Span, TokenStream};
use quote::{ToTokens, quote};
use syn::parse::{Parse, ParseStream};
use syn::spanned::Spanned;
use syn::{Expr, Lit, LitStr, Pat, Result, Token, braced, token};

pub(crate) fn expand(input: TokenStream) -> TokenStream {
    syn::parse2::<Root>(input)
        .and_then(Root::expand)
        .unwrap_or_else(|error| error.to_compile_error())
}

struct Root {
    item: Item,
}

impl Parse for Root {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let item = parse_item(input)?;
        if !input.is_empty() {
            return Err(input.error("unexpected tokens after ui! root; ui! expects one View"));
        }
        Ok(Self { item })
    }
}

impl Root {
    fn expand(self) -> Result<TokenStream> {
        let mut keys = KeySet::default();
        collect_item_keys(&self.item, &[], &mut keys)?;
        let mut context = ExpandContext::default();
        self.item.expand_view(&mut context, "root")
    }
}

enum Item {
    Column(Container),
    Row(Container),
    Text(TextNode),
    AppSwitch(SwitchNode),
    SettingsSwitch(SettingsSwitchNode),
    Expressive(ExpressiveNode),
    Expr { base: Expr, children: Vec<Item> },
    If(IfNode),
    For(ForNode),
}

impl Item {
    fn span(&self) -> Span {
        match self {
            Self::Column(node) | Self::Row(node) => node.name_span,
            Self::Text(node) => node.name_span,
            Self::AppSwitch(node) => node.name_span,
            Self::SettingsSwitch(node) => node.name_span,
            Self::Expressive(node) => node.name.span(),
            Self::Expr { base, .. } => base.span(),
            Self::If(node) => node.keyword_span,
            Self::For(node) => node.keyword_span,
        }
    }
}

struct Container {
    name_span: Span,
    kind: Ident,
    title: Option<Expr>,
    surface_color: Option<Expr>,
    radius: Option<Expr>,
    key: Option<Expr>,
    gap: Option<Expr>,
    padding: Option<Expr>,
    grow: Option<Expr>,
    stretch_children: Option<Expr>,
    width: Option<Expr>,
    height: Option<Expr>,
    children: Vec<Item>,
}

struct TextNode {
    name_span: Span,
    key: Option<Expr>,
    text: Expr,
    size: Option<Expr>,
    color: Option<Expr>,
    heading: Option<Expr>,
}

struct SettingsSwitchNode {
    name_span: Span,
    options: Vec<(Ident, Expr)>,
    key: Expr,
    title: Expr,
    subtitle: Option<Expr>,
    value: Expr,
    disabled: Option<Expr>,
}

struct SwitchNode {
    name_span: Span,
    key: Option<Expr>,
    label: Option<Expr>,
    value: Option<Expr>,
    disabled: Option<Expr>,
    labeled: Option<Expr>,
}

struct IfNode {
    keyword_span: Span,
    branches: Vec<(Expr, Vec<Item>)>,
    else_branch: Option<Vec<Item>>,
}

struct ForNode {
    keyword_span: Span,
    pat: Pat,
    iter: Expr,
    body: Vec<Item>,
}

enum Builtin {
    Column,
    Row,
    Text,
    AppSwitch,
    SettingsSwitch,
    Expressive,
}

fn parse_item(input: ParseStream<'_>) -> Result<Item> {
    if input.peek(Token![if]) {
        return parse_if(input).map(Item::If);
    }
    if input.peek(Token![for]) {
        return parse_for(input).map(Item::For);
    }
    if let Some(kind) = builtin_ahead(input) {
        let name: Ident = input.parse()?;
        return match kind {
            Builtin::Column => parse_container(input, name).map(Item::Column),
            Builtin::Row => parse_container(input, name).map(Item::Row),
            Builtin::Text => parse_text(input, name).map(Item::Text),
            Builtin::AppSwitch => parse_switch(input, name).map(Item::AppSwitch),
            Builtin::SettingsSwitch => parse_settings_switch(input, name).map(Item::SettingsSwitch),
            Builtin::Expressive => ExpressiveNode::parse(input, name).map(Item::Expressive),
        };
    }

    let base = Expr::parse_without_eager_brace(input)?;
    let children = if input.peek(token::Brace) {
        let content;
        braced!(content in input);
        parse_items(&content)?
    } else {
        Vec::new()
    };
    Ok(Item::Expr { base, children })
}

fn parse_items(input: ParseStream<'_>) -> Result<Vec<Item>> {
    let mut items = Vec::new();
    while !input.is_empty() {
        if input.peek(Token![,]) {
            return Err(input.error("unexpected `,`"));
        }
        items.push(parse_item(input)?);
        if input.peek(Token![,]) {
            input.parse::<Token![,]>()?;
        }
    }
    Ok(items)
}

fn builtin_ahead(input: ParseStream<'_>) -> Option<Builtin> {
    let fork = input.fork();
    let name: Ident = fork.parse().ok()?;
    if !fork.peek(token::Brace) {
        return None;
    }
    match name.to_string().as_str() {
        kind if content::spec(kind).is_some() => Some(Builtin::Expressive),
        "Column" | "ScrollView" | "Surface" | "SettingsGroup" => Some(Builtin::Column),
        "Row" => Some(Builtin::Row),
        "Text" => Some(Builtin::Text),
        "AppSwitch" => Some(Builtin::AppSwitch),
        "AppSettingsSwitchListTile" => Some(Builtin::SettingsSwitch),
        "AppPageHeader"
        | "AppMasterDetailPaneHeader"
        | "AppAutoPageBackButton"
        | "AppSettingsTile"
        | "AppSlider"
        | "AppExpressiveButton"
        | "AppFloatingActionButton"
        | "AppConnectedButtonGroup"
        | "AppSplitButton"
        | "AppFloatingToolbar" => Some(Builtin::Expressive),
        _ => None,
    }
}

fn is_prop_start(input: ParseStream<'_>) -> bool {
    let fork = input.fork();
    if fork.parse::<Ident>().is_err() {
        return false;
    }
    !fork.peek(Token![::]) && fork.peek(Token![:])
}

fn parse_prop(input: ParseStream<'_>) -> Result<(Ident, Expr)> {
    let name: Ident = input.parse()?;
    input.parse::<Token![:]>()?;
    let value: Expr = input.parse()?;
    Ok((name, value))
}

fn set_prop(slot: &mut Option<Expr>, name: &Ident, value: Expr) -> Result<()> {
    if slot.is_some() {
        return Err(syn::Error::new(
            name.span(),
            format!("duplicate `{name}` property"),
        ));
    }
    *slot = Some(value);
    Ok(())
}

fn consume_optional_comma(input: ParseStream<'_>) -> Result<()> {
    if input.peek(Token![,]) {
        input.parse::<Token![,]>()?;
    }
    Ok(())
}

fn parse_container(input: ParseStream<'_>, name: Ident) -> Result<Container> {
    let content;
    braced!(content in input);
    let mut container = Container {
        name_span: name.span(),
        kind: name.clone(),
        title: None,
        surface_color: None,
        radius: None,
        key: None,
        gap: None,
        padding: None,
        grow: None,
        stretch_children: None,
        width: None,
        height: None,
        children: Vec::new(),
    };
    let kind = name.to_string();

    while !content.is_empty() {
        if content.peek(Token![,]) {
            return Err(content.error("unexpected `,`"));
        }
        if content.peek(Token![if]) {
            container.children.push(Item::If(parse_if(&content)?));
        } else if content.peek(Token![for]) {
            container.children.push(Item::For(parse_for(&content)?));
        } else if is_prop_start(&content) {
            let (prop, value) = parse_prop(&content)?;
            match prop.to_string().as_str() {
                "key" => set_prop(&mut container.key, &prop, value)?,
                "color" if kind == "Surface" => {
                    set_prop(&mut container.surface_color, &prop, value)?
                }
                "radius" if kind == "Surface" => set_prop(&mut container.radius, &prop, value)?,
                "title" if kind == "SettingsGroup" => set_prop(&mut container.title, &prop, value)?,
                _ if kind == "SettingsGroup" => {
                    return Err(syn::Error::new(
                        prop.span(),
                        "SettingsGroup accepts key, title and child views",
                    ));
                }
                "gap" => set_prop(&mut container.gap, &prop, value)?,
                "padding" => set_prop(&mut container.padding, &prop, value)?,
                "grow" => set_prop(&mut container.grow, &prop, value)?,
                "stretch_children" => set_prop(&mut container.stretch_children, &prop, value)?,
                "width" => set_prop(&mut container.width, &prop, value)?,
                "height" => set_prop(&mut container.height, &prop, value)?,
                _ => {
                    return Err(syn::Error::new(
                        prop.span(),
                        format!(
                            "unknown {kind} property `{prop}`; supported properties: key, gap, padding, grow, stretch_children, width, height"
                        ),
                    ));
                }
            }
        } else {
            container.children.push(parse_item(&content)?);
        }
        consume_optional_comma(&content)?;
    }
    if matches!(kind.as_str(), "SettingsGroup" | "ScrollView") && container.key.is_none() {
        return Err(syn::Error::new(
            name.span(),
            format!("{kind} requires `key`"),
        ));
    }
    Ok(container)
}

fn parse_text(input: ParseStream<'_>, name: Ident) -> Result<TextNode> {
    let content;
    braced!(content in input);
    let mut key = None;
    let mut text_prop = None;
    let mut size = None;
    let mut color = None;
    let mut heading = None;
    let mut positional = None;

    while !content.is_empty() {
        if content.peek(Token![,]) {
            return Err(content.error("unexpected `,`"));
        }
        if content.peek(Token![if])
            || content.peek(Token![for])
            || builtin_ahead(&content).is_some()
        {
            return Err(content.error("`Text` is a leaf node and cannot contain children"));
        }
        if is_prop_start(&content) {
            let (prop, value) = parse_prop(&content)?;
            match prop.to_string().as_str() {
                "key" => set_prop(&mut key, &prop, value)?,
                "text" => set_prop(&mut text_prop, &prop, value)?,
                "size" => set_prop(&mut size, &prop, value)?,
                "color" => set_prop(&mut color, &prop, value)?,
                "heading" => set_prop(&mut heading, &prop, value)?,
                _ => {
                    return Err(syn::Error::new(
                        prop.span(),
                        format!(
                            "unknown Text property `{prop}`; supported properties: key, text, size, color, heading"
                        ),
                    ));
                }
            }
        } else {
            let expr: Expr = content.parse()?;
            if positional.is_some() || text_prop.is_some() {
                return Err(syn::Error::new(
                    expr.span(),
                    "`Text` accepts one text value; it is a leaf and cannot contain children",
                ));
            }
            positional = Some(expr);
        }
        consume_optional_comma(&content)?;
    }

    let text = match (text_prop, positional) {
        (Some(text), None) | (None, Some(text)) => text,
        (Some(text), Some(_)) => {
            return Err(syn::Error::new(
                text.span(),
                "`Text` accepts one text value: use positional text or `text:`, not both",
            ));
        }
        (None, None) => {
            return Err(syn::Error::new(
                name.span(),
                "`Text` requires text: use `Text { \"...\" }` or `text: <expr>`",
            ));
        }
    };
    Ok(TextNode {
        name_span: name.span(),
        key,
        text,
        size,
        color,
        heading,
    })
}

/// Constructor arguments and optional public fields share the Rust API.
/// Keep expressions typed, preserve evaluation order and register stable keys.
struct ExpressiveNode {
    name: Ident,
    key_index: Option<usize>,
    fields: Vec<(Ident, Expr)>,
}

impl ExpressiveNode {
    fn parse(input: ParseStream<'_>, name: Ident) -> Result<Self> {
        let content;
        braced!(content in input);
        let mut fields = Vec::new();
        let mut seen = HashSet::new();
        while !content.is_empty() {
            let (field, value) = parse_prop(&content)?;
            if !seen.insert(field.to_string()) {
                return Err(syn::Error::new(
                    field.span(),
                    format!("duplicate `{field}` property"),
                ));
            }
            fields.push((field, value));
            consume_optional_comma(&content)?;
        }
        if name == "AppSettingsTile" {
            let mut controls = 0;
            for (field, _) in &fields {
                match field.to_string().as_str() {
                    "key" | "title" | "subtitle" | "icon" | "disabled" | "error" => {}
                    "slider" | "checkbox" | "radio" | "open" | "switch" => controls += 1,
                    _ => {
                        return Err(syn::Error::new(
                            field.span(),
                            "unknown settings tile property",
                        ));
                    }
                }
            }
            if controls != 1 {
                return Err(syn::Error::new(
                    name.span(),
                    "choose exactly one of slider, switch, checkbox, radio or open",
                ));
            }
        }
        let content = content::spec(&name.to_string());
        let required: &[&str] = if let Some(spec) = content {
            for (field, _) in &fields {
                let key = field.to_string();
                if key != "key"
                    && !spec.required.contains(&key.as_str())
                    && !spec.optional.contains(&key.as_str())
                {
                    return Err(syn::Error::new(
                        field.span(),
                        format!("unknown {name} property `{field}`"),
                    ));
                }
            }
            spec.required
        } else {
            match name.to_string().as_str() {
                "AppPageHeader" | "AppMasterDetailPaneHeader" | "AppAutoPageBackButton" => {
                    let common = ["key", "title", "subtitle", "leading", "actions"];
                    for (field, _) in &fields {
                        let prop = field.to_string();
                        let allowed = if name == "AppAutoPageBackButton" {
                            matches!(
                                prop.as_str(),
                                "key" | "size" | "route_can_dismiss" | "tooltip" | "rtl"
                            )
                        } else {
                            common.contains(&prop.as_str())
                                || if name == "AppPageHeader" {
                                    matches!(
                                        prop.as_str(),
                                        "environment" | "automatically_imply_leading"
                                    )
                                } else {
                                    prop == "options"
                                }
                        };
                        if !allowed {
                            return Err(syn::Error::new(
                                field.span(),
                                format!("unknown {name} property `{field}`"),
                            ));
                        }
                    }
                    if name == "AppAutoPageBackButton" {
                        &["route_can_dismiss"]
                    } else {
                        &["title"]
                    }
                }
                "AppSettingsTile" => &["title"],
                "AppExpressiveButton" => &["label"],
                "AppFloatingActionButton" => &["label", "icon"],
                "AppSplitButton" => &["main"],
                "AppSlider" => &["value"],
                _ => &["actions"],
            }
        };
        let missing =
            |field: &str| syn::Error::new(name.span(), format!("{name} requires `{field}`"));
        for field in required {
            if !seen.contains(*field) {
                return Err(missing(field));
            }
        }
        let key_index = fields.iter().position(|(field, _)| field == "key");
        if retained::lookup(&name.to_string()).is_some_and(|call| !call.keyed) {
            if let Some(index) = key_index {
                return Err(syn::Error::new(
                    fields[index].0.span(),
                    format!("{name} uses the model's stable keys; remove the external `key`"),
                ));
            }
        } else if key_index.is_none() {
            return Err(missing("key"));
        }
        Ok(Self {
            name,
            fields,
            key_index,
        })
    }

    fn expand_view(&self) -> TokenStream {
        let Self { name, fields, .. } = self;
        let local = |field: &str| Ident::new(&format!("__rustui_{field}"), Span::mixed_site());
        let key = local("key");
        let component = local("component");
        let arguments = fields.iter().map(|(field, expr)| {
            let var = local(field.to_string().trim_start_matches("r#"));
            quote!(let #var = #expr;)
        });
        if let Some(spec) = content::spec(&name.to_string()) {
            return spec.expand(self);
        }
        if matches!(
            name.to_string().as_str(),
            "AppPageHeader" | "AppMasterDetailPaneHeader" | "AppAutoPageBackButton"
        ) {
            let option = |field: &str, fallback: TokenStream| {
                if fields.iter().any(|(key, _)| key == field) {
                    let var = local(field);
                    quote!(#var)
                } else {
                    fallback
                }
            };
            let key_ref = quote!(::std::convert::AsRef::<str>::as_ref(&(#key)));
            if name == "AppAutoPageBackButton" {
                let dismiss = local("route_can_dismiss");
                let size = option("size", quote!(48.0));
                let rtl = option("rtl", quote!(false));
                let tooltip = option("tooltip", quote!("返回"));
                return quote! {{
                    #(#arguments)*
                    ::rustui::flutterdesign::settings::AppAutoPageBackButton.view_for_route(
                        #key_ref, #size, #dismiss,
                        ::std::convert::AsRef::<str>::as_ref(&(#tooltip)), #rtl
                    )
                }};
            }
            let title = local("title");
            let subtitle = option("subtitle", quote!(::std::option::Option::None));
            let leading = option("leading", quote!(::std::option::Option::None));
            let actions = option("actions", quote!(::std::vec::Vec::new()));
            let (extra, options) = if name == "AppPageHeader" {
                let auto = option("automatically_imply_leading", quote!(true));
                (
                    quote!(automatically_imply_leading: #auto,),
                    option("environment", quote!(::std::default::Default::default())),
                )
            } else {
                (
                    TokenStream::new(),
                    option("options", quote!(::std::default::Default::default())),
                )
            };
            return quote! {{
                #(#arguments)*
                ::rustui::flutterdesign::settings::#name {
                    title: ::std::convert::Into::into(#title),
                    subtitle: #subtitle,
                    leading: #leading,
                    actions: #actions,
                    #extra
                }.view_with_options(#key_ref, #options)
            }};
        }
        if name == "AppSettingsTile" {
            let title = local("title");
            let mut configure = Vec::new();
            let mut control = None;
            for (field, _) in fields {
                let var = local(&field.to_string());
                match field.to_string().as_str() {
                    "key" | "title" => {}
                    "subtitle" | "icon" | "disabled" | "error" => {
                        configure.push(quote!(.#field(#var)));
                    }
                    "slider" => {
                        control = Some(quote!(.slider(#key, #var.0, #var.1, #var.2, #var.3)));
                    }
                    _ => control = Some(quote!(.#field(#key, #var))),
                }
            }
            return quote! {{
                #(#arguments)*
                let #key = ::std::convert::AsRef::<str>::as_ref(&#key);
                ::rustui::flutterdesign::settings_tiles::AppSettingsTile::new(#title)
                    #(#configure)* #control
            }};
        }
        let mut init = Vec::new();
        let mut assignments = Vec::new();
        let inputs: &[&str] = match name.to_string().as_str() {
            "AppExpressiveButton" => &["label", "style"],
            "AppFloatingActionButton" => &["label", "icon"],
            "AppSplitButton" => &["main"],
            "AppSlider" => &["value"],
            _ => &["actions"],
        };
        for arg in inputs {
            let var = local(arg);
            if *arg == "style" && !fields.iter().any(|(field, _)| field == *arg) {
                init.push(quote!(::rustui::core::ButtonStyle::Filled));
            } else {
                init.push(quote!(#var));
            }
        }
        if name == "AppSlider" && fields.iter().any(|(field, _)| field == "desktop") {
            let desktop = local("desktop");
            assignments.push(quote!(#component.configure_flutter_design(#desktop, 1.0);));
        }
        for (field, _) in fields {
            if name == "AppSlider" && field == "desktop" {
                continue;
            }
            if (name == "AppConnectedButtonGroup" || name == "AppSplitButton") && field == "rtl" {
                continue;
            }
            if name == "AppSplitButton" && field == "has_entries" {
                continue;
            }
            if field == "key" || inputs.contains(&field.to_string().as_str()) {
                continue;
            }
            let var = local(field.to_string().trim_start_matches("r#"));
            if field == "menu_label" {
                assignments.push(quote!(#component.#field = ::std::convert::Into::into(#var);));
            } else {
                assignments.push(quote!(#component.#field = #var;));
            }
        }
        let ty = if name == "AppSlider" {
            quote!(::rustui::flutterdesign::controls::AppSlider)
        } else {
            quote!(::rustui::material::#name)
        };
        let mutable = (!assignments.is_empty()).then(|| quote!(mut));
        let optional = |field: &str, fallback: bool| {
            if fields.iter().any(|(name, _)| name == field) {
                let var = local(field);
                quote!(#var)
            } else {
                quote!(#fallback)
            }
        };
        let view_key = quote!(::std::convert::AsRef::<str>::as_ref(&(#key)));
        let rtl = optional("rtl", false);
        let render = if name == "AppConnectedButtonGroup" {
            quote!(#component.view_directional(#view_key, #rtl))
        } else if name == "AppSplitButton" {
            let entries = optional("has_entries", true);
            quote!(#component.view_with_menu(#view_key, #entries, #rtl))
        } else {
            quote!(#component.view(#view_key))
        };
        quote! {{
            #(#arguments)*
            let #mutable #component = #ty::new(#(#init),*);
            #(#assignments)*
            #render
        }}
    }
}

fn parse_settings_switch(input: ParseStream<'_>, name: Ident) -> Result<SettingsSwitchNode> {
    let content;
    braced!(content in input);
    let mut key = None;
    let mut options: Vec<(Ident, Expr)> = Vec::new();
    let mut title = None;
    let mut subtitle = None;
    let mut value = None;
    let mut disabled = None;
    while !content.is_empty() {
        let (prop, expr) = parse_prop(&content)?;
        let slot = match prop.to_string().as_str() {
            "key" => &mut key,
            "title" => &mut title,
            "subtitle" => &mut subtitle,
            "value" => &mut value,
            "disabled" => &mut disabled,
            "leading" | "rtl" | "touch" => {
                if options.iter().any(|(name, _)| name == &prop) {
                    return Err(syn::Error::new(
                        prop.span(),
                        format!("duplicate property {prop}"),
                    ));
                }
                options.push((prop, expr));
                consume_optional_comma(&content)?;
                continue;
            }
            "on_changed" => {
                return Err(syn::Error::new(
                    prop.span(),
                    "handle Command::ChangeBool in the host and update value",
                ));
            }
            _ => {
                return Err(syn::Error::new(
                    prop.span(),
                    format!("unknown AppSettingsSwitchListTile property `{prop}`"),
                ));
            }
        };
        set_prop(slot, &prop, expr)?;
        consume_optional_comma(&content)?;
    }
    let required = |field| syn::Error::new(name.span(), format!("{name} requires `{field}`"));
    Ok(SettingsSwitchNode {
        name_span: name.span(),
        options,
        key: key.ok_or_else(|| required("key"))?,
        title: title.ok_or_else(|| required("title"))?,
        subtitle,
        value: value.ok_or_else(|| required("value"))?,
        disabled,
    })
}

impl SettingsSwitchNode {
    fn expand_view(&self) -> TokenStream {
        let Self {
            key,
            title,
            subtitle,
            value,
            disabled,
            ..
        } = self;
        let subtitle = subtitle.as_ref().map(|v| quote! { .subtitle(#v) });
        let disabled = disabled.as_ref().map(|v| quote! { .disabled(#v) });
        let options = self
            .options
            .iter()
            .map(|(name, value)| quote!(#name: #value,));
        quote! {
            ::rustui::flutterdesign::settings_tiles::AppSettingsSwitchListTile::new(
                ::rustui::flutterdesign::settings_tiles::AppSettingsTile::new(#title)
                    #subtitle #disabled,
                #value,
            ).view_with_options(
                ::std::convert::AsRef::<str>::as_ref(&(#key)),
                ::rustui::flutterdesign::settings_tiles::AppSettingsSwitchOptions {
                    #(#options)*
                    ..::std::default::Default::default()
                },
            )
        }
    }
}

fn parse_switch(input: ParseStream<'_>, name: Ident) -> Result<SwitchNode> {
    let content;
    braced!(content in input);
    let mut key = None;
    let mut label = None;
    let mut value = None;
    let mut disabled = None;
    let mut labeled = None;

    while !content.is_empty() {
        if content.peek(Token![,]) {
            return Err(content.error("unexpected `,`"));
        }
        if !is_prop_start(&content) {
            return Err(content.error(
                "`AppSwitch` accepts named properties only: key, label, value, optional disabled",
            ));
        }
        let (prop, expr) = parse_prop(&content)?;
        match prop.to_string().as_str() {
            "key" => set_prop(&mut key, &prop, expr)?,
            "label" => set_prop(&mut label, &prop, expr)?,
            "value" => set_prop(&mut value, &prop, expr)?,
            "disabled" => set_prop(&mut disabled, &prop, expr)?,
            "labeled" => set_prop(&mut labeled, &prop, expr)?,
            "on_changed" => {
                return Err(syn::Error::new(
                    prop.span(),
                    "`on_changed` cannot be stored in View; handle `Command::ChangeBool { key, value }` in the host event loop and update the `value` prop",
                ));
            }
            _ => {
                return Err(syn::Error::new(
                    prop.span(),
                    format!(
                        "unknown AppSwitch property `{prop}`; supported properties: key, label, value, disabled, labeled"
                    ),
                ));
            }
        }
        consume_optional_comma(&content)?;
    }

    let mut missing = Vec::new();
    if key.is_none() {
        missing.push("`key: <stable key>`");
    }
    if label.is_none() {
        missing.push("`label: <accessible label>`");
    }
    if value.is_none() {
        missing.push("`value: <bool>`");
    }
    if !missing.is_empty() {
        return Err(syn::Error::new(
            name.span(),
            format!(
                "`AppSwitch` requires {}; state comes from `value`, and changes arrive through `Command::ChangeBool`",
                missing.join(", ")
            ),
        ));
    }

    Ok(SwitchNode {
        name_span: name.span(),
        key,
        label,
        value,
        disabled,
        labeled,
    })
}

fn parse_if(input: ParseStream<'_>) -> Result<IfNode> {
    let keyword: Token![if] = input.parse()?;
    let condition = Expr::parse_without_eager_brace(input)?;
    let content;
    braced!(content in input);
    let mut branches = vec![(condition, parse_items(&content)?)];
    let mut else_branch = None;

    while input.peek(Token![else]) {
        input.parse::<Token![else]>()?;
        if input.peek(Token![if]) {
            input.parse::<Token![if]>()?;
            let condition = Expr::parse_without_eager_brace(input)?;
            let content;
            braced!(content in input);
            branches.push((condition, parse_items(&content)?));
        } else {
            let content;
            braced!(content in input);
            else_branch = Some(parse_items(&content)?);
            break;
        }
    }
    Ok(IfNode {
        keyword_span: keyword.span,
        branches,
        else_branch,
    })
}

fn parse_for(input: ParseStream<'_>) -> Result<ForNode> {
    let keyword: Token![for] = input.parse()?;
    let pat = Pat::parse_single(input)?;
    input.parse::<Token![in]>()?;
    let iter = Expr::parse_without_eager_brace(input)?;
    let content;
    braced!(content in input);
    Ok(ForNode {
        keyword_span: keyword.span,
        pat,
        iter,
        body: parse_items(&content)?,
    })
}

#[derive(Default)]
struct KeySet {
    seen: HashSet<String>,
    order: Vec<(String, Span)>,
}

impl KeySet {
    fn insert_branch(&mut self, key: String, span: Span) {
        if self.seen.insert(key.clone()) {
            self.order.push((key, span));
        }
    }

    fn merge(&mut self, other: KeySet) -> Result<()> {
        for (key, span) in other.order {
            if !self.seen.insert(key.clone()) {
                return Err(syn::Error::new(
                    span,
                    format!(
                        "duplicate key {key:?}: keys must be unique across every simultaneously rendered node"
                    ),
                ));
            }
            self.order.push((key, span));
        }
        Ok(())
    }
}

fn string_literal(expr: &Expr) -> Option<&LitStr> {
    match expr {
        Expr::Group(group) => string_literal(&group.expr),
        Expr::Lit(lit) => match &lit.lit {
            Lit::Str(value) => Some(value),
            _ => None,
        },
        Expr::Paren(paren) => string_literal(&paren.expr),
        _ => None,
    }
}

fn bool_literal(expr: &Expr) -> Option<bool> {
    match expr {
        Expr::Group(group) => bool_literal(&group.expr),
        Expr::Lit(lit) => match &lit.lit {
            Lit::Bool(value) => Some(value.value),
            _ => None,
        },
        Expr::Paren(paren) => bool_literal(&paren.expr),
        _ => None,
    }
}

fn collect_pat_idents(pat: &Pat, names: &mut Vec<String>) {
    match pat {
        Pat::Ident(ident) => {
            names.push(ident.ident.to_string());
            if let Some((_, subpat)) = &ident.subpat {
                collect_pat_idents(subpat, names);
            }
        }
        Pat::Or(or) => {
            for case in &or.cases {
                collect_pat_idents(case, names);
            }
        }
        Pat::Paren(paren) => collect_pat_idents(&paren.pat, names),
        Pat::Reference(reference) => collect_pat_idents(&reference.pat, names),
        Pat::Slice(slice) => {
            for elem in &slice.elems {
                collect_pat_idents(elem, names);
            }
        }
        Pat::Struct(structural) => {
            for field in &structural.fields {
                collect_pat_idents(&field.pat, names);
            }
        }
        Pat::Tuple(tuple) => {
            for elem in &tuple.elems {
                collect_pat_idents(elem, names);
            }
        }
        Pat::TupleStruct(tuple_struct) => {
            for elem in &tuple_struct.elems {
                collect_pat_idents(elem, names);
            }
        }
        Pat::Type(typed) => collect_pat_idents(&typed.pat, names),
        _ => {}
    }
}

fn tokens_reference(tokens: TokenStream, names: &[String]) -> bool {
    tokens.into_iter().any(|token| match token {
        TokenTree::Ident(ident) => names.iter().any(|name| *name == ident.to_string()),
        TokenTree::Group(group) => tokens_reference(group.stream(), names),
        TokenTree::Literal(literal) => {
            syn::parse2::<LitStr>(TokenStream::from(TokenTree::Literal(literal)))
                .is_ok_and(|value| format_string_references(&value.value(), names))
        }
        _ => false,
    })
}

fn format_string_references(value: &str, names: &[String]) -> bool {
    let mut chars = value.chars().peekable();
    let mut argument = String::new();
    let mut in_argument = false;
    while let Some(character) = chars.next() {
        match character {
            '{' if chars.peek() == Some(&'{') => {
                chars.next();
            }
            '{' => {
                in_argument = true;
                argument.clear();
            }
            '}' if in_argument => {
                in_argument = false;
                let name = argument.split(':').next().unwrap_or("").trim();
                if names.iter().any(|binding| binding == name) {
                    return true;
                }
            }
            '}' if chars.peek() == Some(&'}') => {
                chars.next();
            }
            _ if in_argument => argument.push(character),
            _ => {}
        }
    }
    false
}

fn register_key(expr: &Expr, loop_bindings: &[Vec<String>], keys: &mut KeySet) -> Result<()> {
    let span = expr.span();
    if let Some(literal) = string_literal(expr) {
        let span = literal.span();
        if !loop_bindings.is_empty() {
            return Err(syn::Error::new(
                span,
                "a literal `key` inside `for` repeats on every iteration; derive `key` from the item's stable business identity",
            ));
        }
        let value = literal.value();
        if value.trim().is_empty() {
            return Err(syn::Error::new(span, "`key` must not be empty"));
        }
        if !keys.seen.insert(value.clone()) {
            return Err(syn::Error::new(
                span,
                format!(
                    "duplicate key {value:?}: keys must be unique across every simultaneously rendered node"
                ),
            ));
        }
        keys.order.push((value, span));
        return Ok(());
    }
    if let Some(bindings) = loop_bindings.last() {
        if matches!(expr, Expr::Lit(_)) {
            return Err(syn::Error::new(
                span,
                "a literal `key` inside `for` repeats on every iteration; derive `key` from the item's stable business identity",
            ));
        }
        if !tokens_reference(expr.to_token_stream(), bindings) {
            return Err(syn::Error::new(
                span,
                "`key` inside `for` must derive from the loop item's stable business identity by referencing a binding from the `for` pattern",
            ));
        }
    }
    Ok(())
}

fn collect_item_keys(item: &Item, loop_bindings: &[Vec<String>], keys: &mut KeySet) -> Result<()> {
    match item {
        Item::Column(node) | Item::Row(node) => {
            if let Some(key) = &node.key {
                register_key(key, loop_bindings, keys)?;
            }
            collect_items_keys(&node.children, loop_bindings, keys)?;
        }
        Item::Text(node) => {
            if let Some(key) = &node.key {
                register_key(key, loop_bindings, keys)?;
            }
        }
        Item::SettingsSwitch(node) => register_key(&node.key, loop_bindings, keys)?,
        Item::Expressive(node) => {
            if let Some(index) = node.key_index {
                register_key(&node.fields[index].1, loop_bindings, keys)?;
            } else if !loop_bindings.is_empty() {
                return Err(syn::Error::new(
                    node.name.span(),
                    "a model-owned key cannot be checked inside `for`; build the view with its ordinary Rust method and provide unique keys for each item",
                ));
            }
        }
        Item::AppSwitch(node) => {
            if let Some(key) = &node.key {
                register_key(key, loop_bindings, keys)?;
            }
        }
        Item::Expr { children, .. } => collect_items_keys(children, loop_bindings, keys)?,
        Item::If(node) => {
            let mut branch_union = KeySet::default();
            for (_, branch) in &node.branches {
                let mut branch_keys = KeySet::default();
                collect_items_keys(branch, loop_bindings, &mut branch_keys)?;
                for (key, span) in branch_keys.order {
                    branch_union.insert_branch(key, span);
                }
            }
            if let Some(branch) = &node.else_branch {
                let mut branch_keys = KeySet::default();
                collect_items_keys(branch, loop_bindings, &mut branch_keys)?;
                for (key, span) in branch_keys.order {
                    branch_union.insert_branch(key, span);
                }
            }
            keys.merge(branch_union)?;
        }
        Item::For(node) => {
            let mut bindings = Vec::new();
            collect_pat_idents(&node.pat, &mut bindings);
            let mut nested = loop_bindings.to_vec();
            nested.push(bindings);
            let mut body_keys = KeySet::default();
            collect_items_keys(&node.body, &nested, &mut body_keys)?;
            keys.merge(body_keys)?;
        }
    }
    Ok(())
}

fn collect_items_keys(
    items: &[Item],
    loop_bindings: &[Vec<String>],
    keys: &mut KeySet,
) -> Result<()> {
    for item in items {
        collect_item_keys(item, loop_bindings, keys)?;
    }
    Ok(())
}

#[derive(Default)]
struct ExpandContext {
    next_local: usize,
    loop_indices: Vec<Ident>,
}

impl ExpandContext {
    fn fresh_local(&mut self, prefix: &str) -> Ident {
        let name = format!("__rustui_{prefix}_{}", self.next_local);
        self.next_local += 1;
        Ident::new(&name, Span::mixed_site())
    }

    fn default_key(&self, path: &str) -> TokenStream {
        let path = LitStr::new(path, Span::call_site());
        let base = quote! {
            ::core::concat!(
                ::core::file!(), ":", ::core::line!(), ":", ::core::column!(), ":", #path
            )
        };
        match self.loop_indices.as_slice() {
            [] => base,
            [index] => quote! { ::std::format!("{}:{}", #base, #index) },
            indices => {
                let mut pattern = String::from("{}");
                for _ in indices {
                    pattern.push_str(":{}");
                }
                let pattern = LitStr::new(&pattern, Span::call_site());
                quote! { ::std::format!(#pattern, #base, #(#indices),*) }
            }
        }
    }
}

impl Item {
    fn expand_view(&self, context: &mut ExpandContext, path: &str) -> Result<TokenStream> {
        match self {
            Self::Column(node) | Self::Row(node) => node.expand_view(context, path),
            Self::Text(node) => Ok(node.expand_view(context, path)),
            Self::AppSwitch(node) => Ok(node.expand_view(context)),
            Self::SettingsSwitch(node) => Ok(node.expand_view()),
            Self::Expressive(node) => Ok(node.expand_view()),
            Self::Expr { base, children } => expand_expr_view(base, children, context, path),
            Self::If(node) => node.expand_root_view(context, path),
            Self::For(node) => Err(syn::Error::new(
                node.keyword_span,
                "a `for` loop at the ui! root yields multiple views; wrap it in Column { ... } or Row { ... }",
            )),
        }
    }

    fn emit_push(
        &self,
        context: &mut ExpandContext,
        output: &Ident,
        path: &str,
    ) -> Result<TokenStream> {
        match self {
            Self::If(node) => node.emit_push(context, output, path),
            Self::For(node) => node.emit_push(context, output, path),
            _ => {
                let view = self.expand_view(context, path)?;
                Ok(quote! { #output.push(#view); })
            }
        }
    }
}

fn expand_expr_view(
    base: &Expr,
    children: &[Item],
    context: &mut ExpandContext,
    path: &str,
) -> Result<TokenStream> {
    if children.is_empty() {
        return Ok(quote! { #base });
    }
    let base_local = context.fresh_local("base");
    let children_local = context.fresh_local("children");
    let mut pushes = Vec::with_capacity(children.len());
    for (index, child) in children.iter().enumerate() {
        pushes.push(child.emit_push(context, &children_local, &format!("{path}.{index}"))?);
    }
    Ok(quote! {{
        let #base_local = #base;
        let mut #children_local = ::std::vec::Vec::<::rustui::core::View>::new();
        #(#pushes)*
        #base_local.with_children(#children_local)
    }})
}

impl Container {
    fn expand_view(&self, context: &mut ExpandContext, path: &str) -> Result<TokenStream> {
        let key = match &self.key {
            Some(key) => quote! { #key },
            None => context.default_key(path),
        };
        let direction = if self.kind == "Row" {
            quote! { ::rustui::core::Direction::Row }
        } else {
            quote! { ::rustui::core::Direction::Column }
        };
        let mut fields = vec![quote! { direction: #direction }];
        if let Some(gap) = &self.gap {
            fields.push(quote! { gap: #gap });
        }
        if let Some(padding) = &self.padding {
            fields.push(quote! { padding: #padding });
        }
        if let Some(grow) = &self.grow {
            fields.push(quote! { grow: #grow });
        }
        if let Some(stretch) = &self.stretch_children {
            fields.push(quote! { stretch_children: #stretch });
        }
        if let Some(width) = &self.width {
            fields.push(quote! { width: ::core::option::Option::Some(#width) });
        }
        if let Some(height) = &self.height {
            fields.push(quote! { height: ::core::option::Option::Some(#height) });
        }
        let widget = if self.kind == "Surface" {
            let color = self
                .surface_color
                .as_ref()
                .map(|expr| quote!(#expr))
                .unwrap_or_else(|| quote!(::rustui::core::ColorRole::SurfaceContainer));
            let radius = self
                .radius
                .as_ref()
                .map(|expr| quote!(#expr))
                .unwrap_or_else(|| quote!(0.0));
            quote!(::rustui::core::Widget::Surface { color: #color, radius: #radius })
        } else if self.kind == "ScrollView" {
            quote!(::rustui::core::Widget::Scroll)
        } else {
            quote!(::rustui::core::Widget::Group)
        };
        let view = quote! {
            ::rustui::core::View::new(#key, #widget)
                .with_layout(::rustui::core::Layout {
                    #(#fields,)*
                    ..::core::default::Default::default()
                })
        };
        if self.children.is_empty() && self.kind != "SettingsGroup" {
            return Ok(view);
        }

        let view_local = context.fresh_local("view");
        let children_local = context.fresh_local("children");
        let mut pushes = Vec::with_capacity(self.children.len());
        for (index, child) in self.children.iter().enumerate() {
            pushes.push(child.emit_push(context, &children_local, &format!("{path}.{index}"))?);
        }
        if self.kind == "SettingsGroup" {
            let title = self.title.as_ref()
                .map(|expr| quote!(::std::option::Option::Some(::std::convert::Into::<::std::string::String>::into(#expr))))
                .unwrap_or_else(|| quote!(::std::option::Option::<::std::string::String>::None));
            let title_local = context.fresh_local("title");
            return Ok(quote! {{
                let #view_local = #key;
                let #title_local = #title;
                let mut #children_local = ::std::vec::Vec::<::rustui::core::View>::new();
                #(#pushes)*
                ::rustui::flutterdesign::settings_tiles::settings_group(
                    ::std::convert::AsRef::<str>::as_ref(&#view_local), #title_local.as_deref(), #children_local
                )
            }});
        }
        Ok(quote! {{
            let #view_local = #view;
            let mut #children_local = ::std::vec::Vec::<::rustui::core::View>::new();
            #(#pushes)*
            #view_local.with_children(#children_local)
        }})
    }
}

impl TextNode {
    fn expand_view(&self, context: &ExpandContext, path: &str) -> TokenStream {
        let key = match &self.key {
            Some(key) => quote! { #key },
            None => context.default_key(path),
        };
        let text = &self.text;
        let size = match &self.size {
            Some(size) => quote! { #size },
            None => quote! { 14.0_f32 },
        };
        let color = match &self.color {
            Some(color) => quote! { #color },
            None => quote! { ::rustui::core::ColorRole::OnSurface },
        };
        let heading = match &self.heading {
            Some(heading) => quote! { #heading },
            None => quote! { false },
        };
        quote! {
            ::rustui::core::View::new(#key, ::rustui::core::Widget::Text {
                text: ::core::convert::Into::<::std::string::String>::into(#text),
                size: #size,
                color: #color,
                heading: #heading,
            })
        }
    }
}

impl SwitchNode {
    fn expand_view(&self, context: &mut ExpandContext) -> TokenStream {
        let key = self.key.as_ref().expect("validated AppSwitch key");
        let label = self.label.as_ref().expect("validated AppSwitch label");
        let value = self.value.as_ref().expect("validated AppSwitch value");
        let switch = context.fresh_local("switch");
        let disabled = self.disabled.as_ref().map(|disabled| {
            quote! { #switch.disabled = #disabled; }
        });
        let finish = match &self.labeled {
            None => quote! { #switch.view(#key) },
            Some(labeled) if bool_literal(labeled) == Some(false) => quote! { #switch.view(#key) },
            Some(labeled) if bool_literal(labeled) == Some(true) => {
                quote! { #switch.labeled_view(#key) }
            }
            Some(labeled) => {
                let switch_key = context.fresh_local("key");
                quote! {
                    let #switch_key = #key;
                    if #labeled {
                        #switch.labeled_view(#switch_key)
                    } else {
                        #switch.view(#switch_key)
                    }
                }
            }
        };
        quote! {{
            let mut #switch = ::rustui::flutterdesign::controls::AppSwitch::new(#label, #value);
            #disabled
            #finish
        }}
    }
}

impl IfNode {
    fn emit_push(
        &self,
        context: &mut ExpandContext,
        output: &Ident,
        path: &str,
    ) -> Result<TokenStream> {
        let mut chain = Vec::new();
        for (branch_index, (condition, items)) in self.branches.iter().enumerate() {
            let branch_path = format!("{path}.if{branch_index}");
            let mut pushes = Vec::with_capacity(items.len());
            for (index, item) in items.iter().enumerate() {
                pushes.push(item.emit_push(context, output, &format!("{branch_path}.{index}"))?);
            }
            if branch_index == 0 {
                chain.push(quote! { if #condition { #(#pushes)* } });
            } else {
                chain.push(quote! { else if #condition { #(#pushes)* } });
            }
        }
        if let Some(items) = &self.else_branch {
            let mut pushes = Vec::with_capacity(items.len());
            for (index, item) in items.iter().enumerate() {
                pushes.push(item.emit_push(context, output, &format!("{path}.else.{index}"))?);
            }
            chain.push(quote! { else { #(#pushes)* } });
        }
        Ok(quote! { #(#chain)* })
    }

    fn expand_root_view(&self, context: &mut ExpandContext, path: &str) -> Result<TokenStream> {
        let mut chain = Vec::new();
        for (branch_index, (condition, items)) in self.branches.iter().enumerate() {
            let view = expand_root_branch(
                items,
                condition.span(),
                context,
                &format!("{path}.if{branch_index}.0"),
            )?;
            if branch_index == 0 {
                chain.push(quote! { if #condition { #view } });
            } else {
                chain.push(quote! { else if #condition { #view } });
            }
        }
        if let Some(items) = &self.else_branch {
            let view =
                expand_root_branch(items, self.keyword_span, context, &format!("{path}.else.0"))?;
            chain.push(quote! { else { #view } });
        }
        Ok(quote! { #(#chain)* })
    }
}

fn expand_root_branch(
    items: &[Item],
    fallback_span: Span,
    context: &mut ExpandContext,
    path: &str,
) -> Result<TokenStream> {
    match items {
        [item] => item.expand_view(context, path),
        [] => Err(syn::Error::new(
            fallback_span,
            "a root `if` branch of `ui!` must yield one View; wrap empty or multiple nodes in Column { ... } or Row { ... }",
        )),
        [_, second, ..] => Err(syn::Error::new(
            second.span(),
            "a root `if` branch of `ui!` must yield one View; wrap multiple nodes in Column { ... } or Row { ... }",
        )),
    }
}

impl ForNode {
    fn emit_push(
        &self,
        context: &mut ExpandContext,
        output: &Ident,
        path: &str,
    ) -> Result<TokenStream> {
        let index = context.fresh_local("index");
        let pat = &self.pat;
        let iter = &self.iter;
        context.loop_indices.push(index.clone());
        let mut pushes = Vec::with_capacity(self.body.len());
        let mut result = Ok(());
        for (child_index, child) in self.body.iter().enumerate() {
            match child.emit_push(context, output, &format!("{path}.for.{child_index}")) {
                Ok(push) => pushes.push(push),
                Err(error) => {
                    result = Err(error);
                    break;
                }
            }
        }
        context.loop_indices.pop();
        result?;
        Ok(quote! {{
            for (#index, #pat) in ::core::iter::Iterator::enumerate(
                ::core::iter::IntoIterator::into_iter(#iter)
            ) {
                #(#pushes)*
            }
        }})
    }
}
