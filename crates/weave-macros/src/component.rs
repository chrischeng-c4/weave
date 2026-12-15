//! `#[component]` and `#[island]`: a function with named arguments becomes a
//! function of one props struct.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::spanned::Spanned;
use syn::{Error, FnArg, ItemFn, Pat, Result};

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Kind {
    Component,
    Island,
}

pub(crate) fn expand(input: TokenStream, kind: Kind) -> Result<TokenStream> {
    let function: ItemFn = syn::parse2(input)?;
    let signature = &function.sig;
    if !signature.generics.params.is_empty() {
        return Err(Error::new(
            signature.generics.span(),
            "a component cannot have generic parameters",
        ));
    }
    if let Some(token) = &signature.asyncness {
        return Err(Error::new(
            token.span(),
            "a component cannot be `async`: load the data in the page function",
        ));
    }

    let mut names = Vec::new();
    let mut patterns = Vec::new();
    let mut types = Vec::new();
    for argument in &signature.inputs {
        let FnArg::Typed(argument) = argument else {
            return Err(Error::new(
                argument.span(),
                "a component cannot have `self`",
            ));
        };
        let Pat::Ident(pattern) = argument.pat.as_ref() else {
            return Err(Error::new(
                argument.pat.span(),
                "each argument of a component must be a plain name, for example `title: String`",
            ));
        };
        names.push(pattern.ident.clone());
        patterns.push(pattern.clone());
        types.push(argument.ty.as_ref().clone());
    }

    let name = &signature.ident;
    let props = format_ident!("{name}Props");
    let visibility = &function.vis;
    let attributes = &function.attrs;
    let output = &signature.output;
    let body = &function.block;
    let props_doc = format!("The arguments of [`{name}`].");
    let unpack = quote!(#(let #patterns = props.#names;)*);

    if kind == Kind::Component {
        return Ok(quote! {
            #[doc = #props_doc]
            #visibility struct #props { #(pub #names: #types),* }

            #(#attributes)*
            #[allow(non_snake_case)]
            #visibility fn #name(props: #props) #output {
                #unpack
                #body
            }
        });
    }

    let island_name = name.to_string();
    let render = format_ident!("__weave_body_{name}");
    let build = format_ident!("__weave_island_{name}");
    Ok(quote! {
        #[doc = #props_doc]
        #[derive(::weave::__private::serde::Serialize, ::weave::__private::serde::Deserialize)]
        #[serde(crate = "::weave::__private::serde")]
        #visibility struct #props { #(pub #names: #types),* }

        #(#attributes)*
        #[allow(non_snake_case)]
        #visibility fn #name(props: #props) -> ::weave::View {
            ::weave::__private::island(#island_name, props, #render)
        }

        #[allow(non_snake_case)]
        fn #render(props: #props) #output {
            #unpack
            #body
        }

        /// Builds the island from the JSON of its props. The island table of the app calls it.
        #[doc(hidden)]
        #[allow(non_snake_case)]
        pub fn #build(json: &str) -> ::core::option::Option<::weave::View> {
            ::weave::__private::island_from_json(json, #render)
        }
    })
}

#[cfg(test)]
mod tests {
    use quote::quote;

    use super::{Kind, expand};

    #[test]
    fn expands_component_and_island_and_rejects_invalid_signatures() {
        let comp = expand(
            quote!(
                pub fn Card(title: String) -> View {
                    todo!()
                }
            ),
            Kind::Component,
        )
        .unwrap()
        .to_string();
        assert!(comp.contains("struct CardProps"));

        let isl = expand(
            quote!(
                pub fn Counter(start: i32) -> View {
                    todo!()
                }
            ),
            Kind::Island,
        )
        .unwrap()
        .to_string();
        assert!(isl.contains("__weave_island_Counter"));

        for (input, needle) in [
            (
                quote!(
                    pub fn Gen<T>(x: T) -> View {
                        todo!()
                    }
                ),
                "generic",
            ),
            (
                quote!(
                    pub async fn AsyncComp() -> View {
                        todo!()
                    }
                ),
                "`async`",
            ),
            (
                quote!(
                    pub fn WithSelf(&self) -> View {
                        todo!()
                    }
                ),
                "`self`",
            ),
            (
                quote!(
                    pub fn Pat((a, b): (i32, i32)) -> View {
                        todo!()
                    }
                ),
                "plain name",
            ),
        ] {
            let err = expand(input, Kind::Component).unwrap_err().to_string();
            assert!(err.contains(needle), "expected {needle:?} in {err:?}");
        }
    }
}
