//! The `view!` macro: rstml nodes to builder calls.

use proc_macro2::{Delimiter, Group, Span, TokenStream, TokenTree};
use quote::{ToTokens, format_ident, quote, quote_spanned};
use rstml::node::{KeyedAttribute, Node, NodeAttribute, NodeBlock, NodeElement, NodeName};
use syn::spanned::Spanned;
use syn::{Error, Expr, ExprLit, ExprPath, Lit, LitStr, Result, Stmt};

pub(crate) fn expand(tokens: TokenStream) -> Result<TokenStream> {
    let nodes = rstml::parse2(group_closure_types(tokens))?;
    let mut views = children(&nodes)?;
    let view = match views.len() {
        0 => return Ok(quote!(::weave::View::Empty)),
        1 => {
            let view = views.remove(0);
            quote!(::weave::IntoView::into_view(#view))
        }
        _ => fragment(&views),
    };
    // An expression of the caller keeps its own place in the source, so the
    // compiler reports a type error there. It then also checks the braces of
    // `attr={expr}` and the parentheses that the macro puts around `{expr}`,
    // and reports them as not necessary. The syntax of `view!` needs them,
    // so the macro turns these two lints off for its output.
    Ok(quote!({
        #[allow(unused_parens, unused_braces)]
        let view = #view;
        view
    }))
}

/// Puts parentheses around a generic type of a parameter of a closure that is
/// the value of an attribute, as in `children=|row: ReadSignal<Row>|`. rstml
/// takes the first `>` outside a group for the end of the tag.
fn group_closure_types(tokens: TokenStream) -> TokenStream {
    let mut tokens = tokens.into_iter().peekable();
    let mut out: Vec<TokenTree> = Vec::new();
    let is =
        |token: &TokenTree, ch: char| matches!(token, TokenTree::Punct(p) if p.as_char() == ch);
    while let Some(token) = tokens.next() {
        let value_follows = is(&token, '=');
        out.push(token);
        if !value_follows {
            continue;
        }
        if let Some(keyword) =
            tokens.next_if(|t| matches!(t, TokenTree::Ident(word) if word == "move"))
        {
            out.push(keyword);
        }
        let Some(bar) = tokens.next_if(|t| is(t, '|')) else {
            continue;
        };
        out.push(bar);
        // The parameters, up to the `|` that closes them.
        while let Some(token) = tokens.next() {
            let end = is(&token, '|');
            // A `:` of a type, not one of a `::`.
            let typed = matches!(&token, TokenTree::Punct(p)
                if p.as_char() == ':' && p.spacing() == proc_macro2::Spacing::Alone)
                && !out.last().is_some_and(|last| is(last, ':'));
            out.push(token);
            if end {
                break;
            }
            if !typed {
                continue;
            }
            let mut ty: Vec<TokenTree> = Vec::new();
            let mut depth = 0_u32;
            let mut arrow = false;
            while let Some(next) = tokens.next_if(|t| depth > 0 || !(is(t, ',') || is(t, '|'))) {
                if is(&next, '<') {
                    depth += 1;
                } else if is(&next, '>') && !arrow {
                    depth = depth.saturating_sub(1);
                }
                arrow = is(&next, '-');
                ty.push(next);
            }
            if ty.iter().any(|t| is(t, '<')) {
                let span = ty[0].span();
                let mut group = Group::new(Delimiter::Parenthesis, ty.into_iter().collect());
                group.set_span(span);
                out.push(group.into());
            } else {
                out.append(&mut ty);
            }
        }
    }
    out.into_iter().collect()
}

/// The errors as an expression. `view!` stands where an expression is
/// expected, and a parse can give more than one error. A block holds them
/// all; without it, the compiler reports the second `compile_error!` as bad
/// syntax and hides the real message.
pub(crate) fn error(error: Error) -> TokenStream {
    let errors = error.into_compile_error();
    quote!({ #errors ::weave::View::Empty })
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
            Node::Text(text) => views.push(borrowed(&text.value)),
            Node::RawText(text) => {
                let text = text.to_string_best();
                views.push(borrowed(&text));
            }
            Node::Custom(custom) => views.push(custom.to_token_stream()),
        }
    }
    Ok(views)
}

/// `{name}` becomes `(name)`, so the compiler does not warn about the braces.
/// The parentheses carry the place of the expression, so a type error points
/// at the expression and not at the whole macro.
fn block_expr(block: &NodeBlock) -> TokenStream {
    if let Some(block) = block.try_block()
        && let [Stmt::Expr(expr, None)] = block.stmts.as_slice()
    {
        let mut group = Group::new(Delimiter::Parenthesis, expr.to_token_stream());
        group.set_span(expr.span());
        return group.into_token_stream();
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
            let is_mount = event == "mount";
            let Some(handler) = value else {
                return Err(Error::new(
                    attribute.key.span(),
                    format!("`{name}` needs a handler: write `{name}=move |event| {{ … }}`"),
                ));
            };
            if is_mount {
                calls.push(quote_spanned!(handler.span()=> .on_mount(#handler)));
            } else {
                calls.push(quote_spanned!(handler.span()=> .on(#event, #handler)));
            }
        } else if let Some(list) = value.and_then(|value| class_list(&name, value)) {
            calls.push(quote_spanned!(value.span()=> .attr(#name, #list)));
        } else if let Some(value) = value.and_then(literal) {
            let value = borrowed(value);
            calls.push(quote!(.attr(#name, #value)));
        } else if let Some(value) = value {
            calls.push(quote_spanned!(value.span()=> .attr(#name, #value)));
        } else {
            calls.push(quote!(.attr(#name, true)));
        }
    }
    for child in children(element.children())? {
        calls.push(quote_spanned!(child.span()=> .child(#child)));
    }
    Ok(quote!(::weave::el(#tag) #(#calls)*))
}

/// A literal lives as long as the program, so the view can borrow it and not
/// make a copy for each answer.
fn borrowed(literal: impl ToTokens) -> TokenStream {
    quote!(::std::borrow::Cow::Borrowed(#literal))
}

/// The value when it is a string literal, without braces around it.
fn literal(value: &Expr) -> Option<&LitStr> {
    match value {
        Expr::Lit(ExprLit {
            lit: Lit::Str(text),
            ..
        }) => Some(text),
        _ => None,
    }
}

/// `class=[a, "b"]` becomes a list, because an array has one type.
fn class_list(name: &str, value: &Expr) -> Option<TokenStream> {
    if name != "class" {
        return None;
    }
    let array = match value {
        Expr::Array(array) => array,
        Expr::Block(block) if block.attrs.is_empty() && block.label.is_none() => {
            match block.block.stmts.as_slice() {
                [Stmt::Expr(Expr::Array(array), None)] => array,
                _ => return None,
            }
        }
        _ => return None,
    };
    let items = array
        .elems
        .iter()
        .map(|item| quote_spanned!(item.span()=> .with(#item)));
    Some(quote!(::weave::ClassList::new() #(#items)*))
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
            Some(value) => {
                quote_spanned!(value.span()=> #field: ::core::convert::Into::into(#value))
            }
            None => quote!(#field: true),
        });
    }
    let content = children(element.children())?;
    if !content.is_empty() {
        let children = syn::Ident::new("children", Span::call_site());
        let content = fragment(&content);
        fields.push(quote!(#children: #content));
    }
    // `error` of `<Suspense>` is the only argument that a tag can leave out.
    let names: Vec<String> = path
        .path
        .segments
        .iter()
        .map(|segment| segment.ident.to_string())
        .collect();
    // A component of the app with this name has another path.
    if matches!(
        names.iter().map(String::as_str).collect::<Vec<_>>()[..],
        ["Suspense"] | ["weave", "Suspense"]
    ) && !element
        .attributes()
        .iter()
        .any(|one| keyed(one).is_ok_and(|one| one.key.to_string() == "error"))
    {
        fields.push(quote!(error: ::core::default::Default::default()));
    }
    Ok(quote!(#path(#props_path { #(#fields),* })))
}

#[cfg(test)]
mod tests {
    use quote::quote;

    use super::{error, expand, group_closure_types};

    #[test]
    fn a_generic_type_of_a_closure_of_an_attribute_gets_parentheses() {
        let grouped = |tokens| group_closure_types(tokens).to_string();
        assert_eq!(
            grouped(quote!(<For children=move |row: ReadSignal<Vec<u8>>, n: u8| view(row, n)/>)),
            quote!(<For children=move |row: (ReadSignal<Vec<u8>>), n: u8| view(row, n)/>)
                .to_string()
        );
        assert_eq!(
            grouped(quote!(<a b=|f: Box<dyn Fn() -> u8>| f()>"x"</a>)),
            quote!(<a b=|f: (Box<dyn Fn() -> u8>)| f()>"x"</a>).to_string()
        );
        // Paths, references and values that are no closure stay as they are.
        for tokens in [
            quote!(<a b=|e: weave::Event| e c=|item: &Item| item.id d={x < y}>"z"</a>),
            quote!(<a b=a || c d=move || e.get()/>),
        ] {
            assert_eq!(grouped(tokens.clone()), tokens.to_string());
        }
    }

    #[test]
    fn expands_empty_fragments_comments_events_components_and_errors() {
        assert!(expand(quote!()).unwrap().to_string().contains("Empty"));
        let out = expand(quote!(
            <!-- hi -->
            <><div disabled on:mount={f} on:click={g}>{x} {let y = 1; y}</div><Card flag a="1">"one""two"</Card></>
        ))
        .unwrap()
        .to_string();
        assert!(out.contains("on_mount"));
        assert!(out.contains("CardProps"));

        for (tokens, needle) in [
            (quote!(<!DOCTYPE html><div></div>), "doctype"),
            (quote!(<div {attr}></div>), "fixed name"),
            (quote!(<div on:click></div>), "needs a handler"),
            (quote!(<Card data-x="1" />), "not the name of an argument"),
        ] {
            let err = expand(tokens).unwrap_err();
            assert!(err.to_string().contains(needle), "got {err}");
            assert!(error(err).to_string().contains("compile_error"));
        }
    }
}
