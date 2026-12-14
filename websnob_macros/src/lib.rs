use proc_macro::TokenStream;
use quote::quote;
use syn::{ImplItem, ItemImpl, parse_macro_input};

/// Marks all functions in an impl block as performing permission checks.
///
/// This sets a thread-local flag (`PERMISSIONS_CHECKED`) to `true` when any function is called.
/// A middleware (`ensure_permissions_checked`) verifies that this flag was set by the time the
/// handler returns — ensuring every handler explicitly declares its permission logic.
#[proc_macro_attribute]
pub fn permit(_attr: TokenStream, item: TokenStream) -> TokenStream {
    let mut input = parse_macro_input!(item as ItemImpl);

    for item in &mut input.items {
        if let ImplItem::Fn(method) = item {
            let original_block = &method.block;
            method.block = syn::parse_quote!({
                websnob::permissions::mark_checked();
                #original_block
            });
        }
    }

    let expanded = quote! { #input };
    expanded.into()
}
