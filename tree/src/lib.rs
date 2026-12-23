//! Generate Rust child methods from the installed Gramlot builder vocabulary.
use proc_macro::TokenStream;
use proc_macro2::TokenStream as Tokens;
use quote::quote;
use syn::Ident;

#[proc_macro]
pub fn pane_methods(_: TokenStream) -> TokenStream {
    let mut methods = Tokens::new();
    // A method keeps the local tag name; the builder selects the grammar of the parent node.
    let vocabulary: serde_json::Value =
        serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/tree.json"))).unwrap();
    for tag in vocabulary["tags"].as_array().unwrap() {
        let name = tag.as_str().unwrap();
        let ident = syn::parse_str::<Ident>(name)
            .unwrap_or_else(|_| Ident::new_raw(name, proc_macro2::Span::call_site()));
        methods.extend(quote! {
            fn #ident(&mut self, attrs: Kwargs<AttrValue>) -> Child<'_> {
                self.append_element(el(#name).attrs(attrs))
            }
        });
    }
    // A composer has an explicit handle because its children name accessors, not tags.
    for composer in vocabulary["containers"].as_array().unwrap() {
        let name = composer.as_str().unwrap();
        let ident = syn::parse_str::<Ident>(name).unwrap();
        if name == "frameGrid" {
            methods.extend(quote! {
                fn #ident(&mut self, attrs: Kwargs<AttrValue>) -> FrameGrid<'_> {
                    FrameGrid(self.append_element(el(#name).attrs(attrs)))
                }
            });
        } else if matches!(name, "frameForm" | "linkedForm") {
            methods.extend(quote! {
                fn #ident(&mut self, attrs: Kwargs<AttrValue>) -> FrameForm<'_> {
                    FrameForm(self.append_element(el(#name).attrs(attrs)))
                }
            });
        } else {
            methods.extend(quote! {
                fn #ident(&mut self, attrs: Kwargs<AttrValue>) {
                    self.append_element(el(#name).attrs(attrs));
                }
            });
        }
    }
    methods.into()
}
