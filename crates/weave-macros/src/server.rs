//! `#[server]`: turns an `async fn` into an SSR endpoint and a browser `fetch` client.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::spanned::Spanned;
use syn::{Error, Expr, ExprLit, FnArg, ItemFn, Lit, MetaNameValue, Pat, Result, ReturnType, Type};

pub(crate) fn expand(args: TokenStream, input: TokenStream) -> Result<TokenStream> {
    let function: ItemFn = syn::parse2(input)?;
    let signature = &function.sig;

    if signature.asyncness.is_none() {
        return Err(Error::new(
            signature.fn_token.span(),
            "a `#[server]` function must be `async`",
        ));
    }
    if !signature.generics.params.is_empty() {
        return Err(Error::new(
            signature.generics.span(),
            "a `#[server]` function cannot have generic parameters",
        ));
    }
    if matches!(signature.output, ReturnType::Default) {
        return Err(Error::new(
            signature.span(),
            "a `#[server]` function must return `Result<T, ServerFnError>`",
        ));
    }

    let name = &signature.ident;
    let endpoint_path = parse_path(args, name)?;

    let mut req_type: Option<Type> = None;
    let mut client_names = Vec::new();
    let mut client_types = Vec::new();

    for (index, argument) in signature.inputs.iter().enumerate() {
        let FnArg::Typed(typed) = argument else {
            return Err(Error::new(
                argument.span(),
                "a `#[server]` function cannot take `self`",
            ));
        };
        let Pat::Ident(pattern) = typed.pat.as_ref() else {
            return Err(Error::new(
                typed.pat.span(),
                "each argument of a `#[server]` function must be a plain identifier",
            ));
        };
        if index == 0 && is_page_request(typed.ty.as_ref()) {
            req_type = Some(typed.ty.as_ref().clone());
            continue;
        }
        client_names.push(pattern.ident.clone());
        client_types.push(typed.ty.as_ref().clone());
    }

    let vis = &function.vis;
    let attrs = &function.attrs;
    let output = &signature.output;
    let body = &function.block;
    let route_fn = format_ident!("__weave_server_fn_{name}");

    let server_call = if req_type.is_some() {
        quote!(#name(__weave_req, #(__weave_args.#client_names),*).await)
    } else {
        quote!({
            let _ = __weave_req;
            #name(#(__weave_args.#client_names),*).await
        })
    };
    let use_req_type = req_type
        .as_ref()
        .map(|ty| quote!(let _: ::core::marker::PhantomData<#ty> = ::core::marker::PhantomData;));

    Ok(quote! {
        #[cfg(feature = "ssr")]
        #(#attrs)*
        #vis #signature #body

        #[cfg(feature = "ssr")]
        #[doc(hidden)]
        #[allow(non_snake_case)]
        pub fn #route_fn() -> ::weave::ServerFnRoute {
            #[allow(dead_code)]
            #[derive(::weave::__private::serde::Deserialize)]
            #[serde(crate = "::weave::__private::serde")]
            struct __WeaveArgs {
                #(#client_names: #client_types),*
            }
            ::weave::ServerFnRoute::new(
                #endpoint_path,
                |__weave_req: ::weave::PageRequest, __weave_args: __WeaveArgs| async move {
                    #server_call
                },
            )
        }

        #[cfg(not(feature = "ssr"))]
        #(#attrs)*
        #vis async fn #name(#(#client_names: #client_types),*) #output {
            #use_req_type
            #[allow(dead_code)]
            #[derive(::weave::__private::serde::Serialize)]
            #[serde(crate = "::weave::__private::serde")]
            struct __WeaveArgs {
                #(#client_names: #client_types),*
            }
            let __weave_args = __WeaveArgs { #(#client_names),* };
            ::weave::__private::call_server_fn(#endpoint_path, &__weave_args).await
        }
    })
}

fn parse_path(args: TokenStream, name: &syn::Ident) -> Result<String> {
    if args.is_empty() {
        return Ok(format!("/_weave/fn/{name}"));
    }
    let nv: MetaNameValue = syn::parse2(args)?;
    if !nv.path.is_ident("path") {
        return Err(Error::new(
            nv.path.span(),
            "expected `#[server]` or `#[server(path = \"...\")]`",
        ));
    }
    let Expr::Lit(ExprLit {
        lit: Lit::Str(lit), ..
    }) = nv.value
    else {
        return Err(Error::new(
            nv.value.span(),
            "`path` must be a string literal",
        ));
    };
    let raw = lit.value();
    if raw.is_empty() {
        return Err(Error::new(lit.span(), "`path` cannot be empty"));
    }
    if raw.contains(|c: char| c == '\\' || c.is_ascii_control() || c.is_ascii_whitespace())
        || raw.starts_with("//")
    {
        return Err(Error::new(
            lit.span(),
            "`path` must be a valid URL path without whitespace or backslashes",
        ));
    }
    if raw.starts_with('/') {
        Ok(raw)
    } else {
        Ok(format!("/_weave/fn/{raw}"))
    }
}

fn is_page_request(ty: &Type) -> bool {
    matches!(
        ty,
        Type::Path(path)
            if path.qself.is_none()
                && path
                    .path
                    .segments
                    .last()
                    .is_some_and(|segment| segment.ident == "PageRequest")
    )
}

#[cfg(test)]
mod tests {
    use quote::quote;

    use super::expand;

    #[test]
    fn server_paths_reject_backslashes_and_control_characters() {
        let name = syn::parse_quote!(save);
        for path in ["folder\\save", "save\nnow", "/page\t1"] {
            let error = super::parse_path(quote!(path = #path), &name).unwrap_err();
            assert!(error.to_string().contains("valid URL path"));
        }
    }

    #[test]
    fn an_associated_page_request_is_an_argument_not_the_injected_request() {
        assert!(super::is_page_request(&syn::parse_quote!(
            weave::PageRequest
        )));
        assert!(!super::is_page_request(&syn::parse_quote!(
            <State as Data>::PageRequest
        )));
    }

    #[test]
    fn expands_default_custom_relative_and_page_request_server_fns() {
        let out = expand(
            quote!(),
            quote!(
                pub async fn ping(x: i32) -> Result<i32, ServerFnError> {
                    Ok(x)
                }
            ),
        )
        .unwrap()
        .to_string();
        assert!(out.contains("/_weave/fn/ping"));

        let out = expand(
            quote!(path = "/api/v1/echo"),
            quote!(
                pub async fn echo(req: PageRequest, msg: String) -> Result<String, ServerFnError> {
                    Ok(msg)
                }
            ),
        )
        .unwrap()
        .to_string();
        assert!(out.contains("/api/v1/echo"));
        assert!(out.contains("PhantomData"));

        let out = expand(
            quote!(path = "custom"),
            quote!(
                pub async fn custom() -> Result<(), ServerFnError> {
                    Ok(())
                }
            ),
        )
        .unwrap()
        .to_string();
        assert!(out.contains("/_weave/fn/custom"));
    }

    #[test]
    fn rejects_invalid_signatures_and_paths() {
        for (args, input, needle) in [
            (
                quote!(),
                quote!(
                    pub fn sync_fn() -> Result<(), ServerFnError> {
                        Ok(())
                    }
                ),
                "must be `async`",
            ),
            (
                quote!(),
                quote!(pub async fn gen<T>() -> Result<(), ServerFnError> { Ok(()) }),
                "generic",
            ),
            (
                quote!(),
                quote!(
                    pub async fn no_ret() {}
                ),
                "must return",
            ),
            (
                quote!(),
                quote!(
                    pub async fn with_self(&self) -> Result<(), ServerFnError> {
                        Ok(())
                    }
                ),
                "`self`",
            ),
            (
                quote!(),
                quote!(
                    pub async fn pat((a, b): (i32, i32)) -> Result<(), ServerFnError> {
                        Ok(())
                    }
                ),
                "plain identifier",
            ),
            (
                quote!(foo = "/x"),
                quote!(
                    pub async fn a() -> Result<(), ServerFnError> {
                        Ok(())
                    }
                ),
                "expected `#[server]`",
            ),
            (
                quote!(path = 123),
                quote!(
                    pub async fn a() -> Result<(), ServerFnError> {
                        Ok(())
                    }
                ),
                "string literal",
            ),
            (
                quote!(path = ""),
                quote!(
                    pub async fn a() -> Result<(), ServerFnError> {
                        Ok(())
                    }
                ),
                "cannot be empty",
            ),
            (
                quote!(path = "//evil"),
                quote!(
                    pub async fn a() -> Result<(), ServerFnError> {
                        Ok(())
                    }
                ),
                "valid URL path",
            ),
            (
                quote!(path = "/a b"),
                quote!(
                    pub async fn a() -> Result<(), ServerFnError> {
                        Ok(())
                    }
                ),
                "valid URL path",
            ),
        ] {
            let err = expand(args, input).unwrap_err().to_string();
            assert!(err.contains(needle), "expected {needle:?} in {err:?}");
        }
    }
}
