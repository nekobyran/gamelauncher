use proc_macro::TokenStream;
use quote::quote;
use syn::{ItemFn, parse_macro_input};

mod declarative;

#[proc_macro_attribute]
pub fn component(args: TokenStream, input: TokenStream) -> TokenStream {
    let nothing = parse_macro_input!(args as syn::parse::Nothing);
    let _ = nothing;
    let mut function = parse_macro_input!(input as ItemFn);
    function.attrs.push(syn::parse_quote!(#[track_caller]));
    quote!(#function).into()
}

/// Constructs a typed view and attaches its children at the declaration site.
#[proc_macro]
pub fn ui(input: TokenStream) -> TokenStream {
    declarative::expand(input.into()).into()
}
