//! The `view!` macro: rstml nodes to builder calls.

use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, format_ident, quote};
use rstml::node::{KeyedAttribute, Node, NodeAttribute, NodeBlock, NodeElement, NodeName};
use syn::spanned::Spanned;
use syn::{Error, ExprPath, Result, Stmt};

pub(crate) fn expand(tokens: TokenStream) -> Result<TokenStream> {
    let nodes = rstml::parse2(tokens)?;
    let mut views = children(&nodes)?;
    Ok(match views.len() {
        0 => quote!(::weave::View::Empty),
        1 => {
            let view = views.remove(0);
            quote!(::weave::IntoView::into_view(#view))
        }
        _ => fragment(&views),
    })
}

fn fragment(views: &[TokenStream]) -> TokenStream {
    quote!(::weave::View::Fragment(::std::vec![
        #(::weave::IntoView::into_view(#views)),*
    ]))
}

/// One expression for each node that produces output.
fn children(nodes: &[Node]) -> Result<Vec<TokenStream>> {
    let mut views = Vec::new();
    for node in nodes {
        match node {
            Node::Comment(_) => {}
            Node::Doctype(doctype) => {
                return Err(Error::new(
                    doctype.span(),
                    "remove the doctype: the server writes `<!DOCTYPE html>` for each page",
                ));
            }
            Node::Fragment(inner) => views.push(fragment(&children(inner.children())?)),
            Node::Element(element) => views.push(element_or_component(element)?),
            Node::Block(block) => views.push(block_expr(block)),
            Node::Text(text) => views.push(text.value.to_token_stream()),
            Node::RawText(text) => {
                let text = text.to_string_best();
                views.push(quote!(#text));
            }
            Node::Custom(custom) => views.push(custom.to_token_stream()),
        }
    }
    Ok(views)
}

/// `{name}` becomes `name`, so the compiler does not warn about the braces.
fn block_expr(block: &NodeBlock) -> TokenStream {
    if let Some(block) = block.try_block()
        && let [Stmt::Expr(expr, None)] = block.stmts.as_slice()
    {
        return quote!((#expr));
    }
    block.to_token_stream()
}

fn element_or_component(element: &NodeElement<rstml::Infallible>) -> Result<TokenStream> {
    match element.name() {
        NodeName::Path(path) if is_component(path) => component(element, path),
        NodeName::Block(block) => Err(Error::new(
            block.span(),
            "a tag name must be fixed; a block is not allowed here",
        )),
        name => html_element(element, &name.to_string()),
    }
}

fn is_component(path: &ExprPath) -> bool {
    path.path.segments.last().is_some_and(|segment| {
        segment
            .ident
            .to_string()
            .starts_with(|first: char| first.is_ascii_uppercase())
    })
}

fn keyed(attribute: &NodeAttribute) -> Result<&KeyedAttribute> {
    match attribute {
        NodeAttribute::Attribute(attribute) => Ok(attribute),
        NodeAttribute::Block(block) => Err(Error::new(
            block.span(),
            "an attribute needs a fixed name: write `name={value}`",
        )),
    }
}

fn html_element(element: &NodeElement<rstml::Infallible>, tag: &str) -> Result<TokenStream> {
    let mut calls = Vec::new();
    for attribute in element.attributes() {
        let attribute = keyed(attribute)?;
        let name = attribute.key.to_string();
        let value = attribute.value();
        if let Some(event) = name.strip_prefix("on:") {
            let Some(handler) = value else {
                return Err(Error::new(
                    attribute.key.span(),
                    format!("`{name}` needs a handler: write `{name}=move |event| {{ … }}`"),
                ));
            };
            calls.push(quote!(.on(#event, #handler)));
        } else if let Some(value) = value {
            calls.push(quote!(.attr(#name, #value)));
        } else {
            calls.push(quote!(.attr(#name, true)));
        }
    }
    for child in children(element.children())? {
        calls.push(quote!(.child(#child)));
    }
    Ok(quote!(::weave::el(#tag) #(#calls)*))
}

/// `<Card title="x">…</Card>` becomes `Card(CardProps { title: "x".into(), children: … })`.
fn component(element: &NodeElement<rstml::Infallible>, path: &ExprPath) -> Result<TokenStream> {
    let mut props_path = path.clone();
    if let Some(last) = props_path.path.segments.last_mut() {
        last.ident = format_ident!("{}Props", last.ident, span = last.ident.span());
    }
    let mut fields = Vec::new();
    for attribute in element.attributes() {
        let attribute = keyed(attribute)?;
        let name = attribute.key.to_string();
        let Ok(field) = syn::parse_str::<syn::Ident>(&name) else {
            return Err(Error::new(
                attribute.key.span(),
                format!("`{name}` is not the name of an argument of the component"),
            ));
        };
        let field = syn::Ident::new(&field.to_string(), attribute.key.span());
        fields.push(match attribute.value() {
            Some(value) => quote!(#field: ::core::convert::Into::into(#value)),
            None => quote!(#field: true),
        });
    }
    let content = children(element.children())?;
    if !content.is_empty() {
        let children = syn::Ident::new("children", Span::call_site());
        let content = fragment(&content);
        fields.push(quote!(#children: #content));
    }
    Ok(quote!(#path(#props_path { #(#fields),* })))
}
