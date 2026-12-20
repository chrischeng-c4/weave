//! `styles!`: a CSS file becomes one constant for each of its classes (ADR 0023).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::ops::Range;
use std::path::{Component, Path, PathBuf};

use cssparser::{ParseError, Parser, Token};
use proc_macro2::{Ident, Span, TokenStream};
use quote::quote;
use sha2::{Digest as _, Sha256};
use syn::parse::{Parse, ParseStream};
use syn::{Error, LitStr, Visibility};

struct Input {
    visibility: Visibility,
    name: Ident,
    path: LitStr,
}

impl Parse for Input {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let visibility = input.parse()?;
        let name = input.parse()?;
        input.parse::<syn::Token![,]>()?;
        let path = input.parse()?;
        input.parse::<Option<syn::Token![,]>>()?;
        Ok(Self {
            visibility,
            name,
            path,
        })
    }
}

/// `source` is the file that calls the macro.
pub(crate) fn expand(tokens: TokenStream, source: Option<PathBuf>) -> syn::Result<TokenStream> {
    let Input {
        visibility,
        name,
        path,
    } = syn::parse2(tokens)?;
    let written = path.value();
    let fail = |message: String| Error::new(path.span(), message);
    let source = source
        .and_then(|source| std::path::absolute(source).ok())
        .ok_or_else(|| fail("`styles!` cannot find the folder of its source file".to_owned()))?;
    let file = source.parent().unwrap_or(&source).join(&written);
    let css = std::fs::read_to_string(&file).map_err(|error| {
        fail(format!(
            "cannot read `{written}` beside this source file: {}",
            error.kind()
        ))
    })?;
    let variable = |key: &str| {
        std::env::var(key).map_err(|_| fail(format!("`styles!` needs {key}, which Cargo sets")))
    };
    let manifest = PathBuf::from(variable("CARGO_MANIFEST_DIR")?);
    let real = |path: &Path| std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let file = real(&file);
    let in_crate = relative(&file, &real(&manifest));
    let compiled = compile(&css, &variable("CARGO_PKG_NAME")?, &in_crate)
        .map_err(|error| fail(format!("{written}:{}: {}", error.line, error.message)))?;

    let file = file
        .to_str()
        .ok_or_else(|| fail(format!("the path of `{written}` is not UTF-8")))?;
    let Compiled { id, css, classes } = compiled;
    let constants = classes.iter().map(|(rust, class)| {
        let ident = match rust.strip_prefix("r#") {
            Some(plain) => Ident::new_raw(plain, Span::call_site()),
            None => Ident::new(rust, Span::call_site()),
        };
        quote!(pub const #ident: ::weave::Class = ::weave::Class::__new(#class, &__SHEET);)
    });
    Ok(quote! {
        #[allow(non_upper_case_globals, dead_code)]
        #visibility mod #name {
            // Cargo builds again when the file changes.
            const _: &[u8] = ::core::include_bytes!(#file);
            static __SHEET: ::weave::StyleSheet = ::weave::StyleSheet::__new(#id, #css);
            #(#constants)*
        }
    })
}

/// The path of `file` from the folder `base`, with `/` between its parts. Both
/// are absolute.
fn relative(file: &Path, base: &Path) -> String {
    let file: Vec<Component<'_>> = file.components().collect();
    let base: Vec<Component<'_>> = base.components().collect();
    let same = file.iter().zip(&base).take_while(|(a, b)| a == b).count();
    let up = base[same..].iter().map(|_| "..".to_owned());
    let down = file[same..]
        .iter()
        .map(|part| part.as_os_str().to_string_lossy().into_owned());
    up.chain(down).collect::<Vec<_>>().join("/")
}

/// A CSS file with its classes renamed.
pub(crate) struct Compiled {
    /// The suffix of the classes.
    pub(crate) id: String,
    pub(crate) css: String,
    /// The Rust name and the CSS name of each class, ordered by the Rust name.
    pub(crate) classes: Vec<(String, String)>,
}

pub(crate) struct CssError {
    pub(crate) line: u32,
    pub(crate) message: String,
}

/// Renames the classes of `css`, the file `path` of the crate `krate`.
pub(crate) fn compile(css: &str, krate: &str, path: &str) -> Result<Compiled, CssError> {
    let css = css.strip_prefix('\u{feff}').unwrap_or(css);
    let css = css.replace("\r\n", "\n").replace('\r', "\n");
    if let Some(at) = css.find('\0') {
        return Err(error(
            &css,
            at,
            "a NUL character cannot be in a `<style>` of a page",
        ));
    }
    if let Some(at) = css.to_ascii_lowercase().find("</style") {
        return Err(error(
            &css,
            at,
            "`</style` cannot be in a `<style>` of a page",
        ));
    }
    let nodes = tree(&css)?;
    urls(&css, &nodes)?;
    let mut sheet = Sheet {
        css: &css,
        nested: false,
        renames: Vec::new(),
        removes: Vec::new(),
    };
    sheet.rules(&nodes)?;

    let mut hash = Sha256::new();
    for part in [krate, path, &css] {
        hash.update((part.len() as u64).to_le_bytes());
        hash.update(part);
    }
    let id = hash.finalize()[..4]
        .iter()
        .fold(String::new(), |mut id, byte| {
            let _ = write!(id, "{byte:02x}");
            id
        });

    let mut classes = BTreeMap::<String, (String, usize)>::new();
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    for (range, class) in &sheet.renames {
        let rust = rust_name(class).ok_or_else(|| {
            error(
                &css,
                range.start,
                format!("the class `{class}` cannot be a Rust name"),
            )
        })?;
        let scoped = format!("{class}-{id}");
        let mut written = String::new();
        let _ = cssparser::serialize_identifier(&scoped, &mut written);
        edits.push((range.clone(), written));
        let (first, _) = classes
            .entry(rust.clone())
            .or_insert((scoped.clone(), range.start));
        if *first != scoped {
            return Err(error(
                &css,
                range.start,
                format!("two classes have the Rust name `{rust}`"),
            ));
        }
    }
    edits.extend(
        sheet
            .removes
            .iter()
            .map(|range| (range.clone(), String::new())),
    );
    edits.sort_by_key(|(range, _)| range.start);
    let mut out = String::with_capacity(css.len() + edits.len() * 9);
    let mut done = 0;
    for (range, text) in edits {
        out.push_str(&css[done..range.start]);
        out.push_str(&text);
        done = range.end;
    }
    out.push_str(&css[done..]);
    let classes = classes
        .into_iter()
        .map(|(rust, (scoped, _))| (rust, scoped))
        .collect();
    Ok(Compiled {
        id,
        css: out,
        classes,
    })
}

fn error(css: &str, at: usize, message: impl Into<String>) -> CssError {
    let lines = css[..at].bytes().filter(|byte| *byte == b'\n').count();
    CssError {
        line: u32::try_from(lines + 1).unwrap_or(u32::MAX),
        message: message.into(),
    }
}

/// `.card-title` is `card_title`, and a keyword is a raw name.
fn rust_name(class: &str) -> Option<String> {
    let name = class.replace('-', "_");
    if matches!(name.as_str(), "_" | "self" | "Self" | "super" | "crate") {
        return None;
    }
    // `gen` is a keyword of the edition 2024 that the parser does not know.
    if name != "gen" && syn::parse_str::<syn::Ident>(&name).is_ok() {
        return Some(name);
    }
    let raw = format!("r#{name}");
    syn::parse_str::<syn::Ident>(&raw).is_ok().then_some(raw)
}

/// One token of the file. A block or a function has the tokens inside it.
struct Node {
    kind: Kind,
    range: Range<usize>,
}

enum Kind {
    Ident(String),
    At(String),
    Delim(char),
    Str(String),
    Url(String),
    Function(String, Vec<Node>),
    Paren(Vec<Node>),
    Square(Vec<Node>),
    Curly(Vec<Node>),
    Space,
    Comment,
    Colon,
    Semicolon,
    Comma,
    Other,
}

impl Node {
    fn is_blank(&self) -> bool {
        matches!(self.kind, Kind::Space | Kind::Comment)
    }

    fn children(&self) -> Option<&[Node]> {
        match &self.kind {
            Kind::Function(_, nodes)
            | Kind::Paren(nodes)
            | Kind::Square(nodes)
            | Kind::Curly(nodes) => Some(nodes),
            _ => None,
        }
    }
}

fn tree(css: &str) -> Result<Vec<Node>, CssError> {
    let mut parser = Parser::new(css);
    read(css, &mut parser)
}

/// Whether `raw` ends with `end`, and that `end` is not escaped.
fn ends(raw: &str, end: char) -> bool {
    raw.strip_suffix(end)
        .is_some_and(|rest| rest.bytes().rev().take_while(|byte| *byte == b'\\').count() % 2 == 0)
}

fn read(css: &str, parser: &mut Parser<'_>) -> Result<Vec<Node>, CssError> {
    let mut nodes = Vec::new();
    loop {
        let start = parser.position().byte_index();
        let Ok(token) = parser.next_including_whitespace_and_comments().cloned() else {
            return Ok(nodes);
        };
        let raw = &css[start..parser.position().byte_index()];
        let open = |what: &str| Err(error(css, start, format!("{what} is not closed")));
        let kind = match token {
            Token::Ident(name) => Kind::Ident(name.to_string()),
            Token::AtKeyword(name) => Kind::At(name.to_ascii_lowercase()),
            Token::Delim(delim) => Kind::Delim(delim),
            Token::QuotedString(value) => {
                let quote = raw.chars().next().unwrap_or('"');
                if raw.len() < 2 || !ends(raw, quote) {
                    return open("a string");
                }
                Kind::Str(value.to_string())
            }
            Token::UnquotedUrl(value) => {
                if !ends(raw, ')') {
                    return open("a `url(`");
                }
                Kind::Url(value.to_string())
            }
            Token::BadString(_) => return open("a string"),
            Token::BadUrl(_) => return Err(error(css, start, "this `url(` is not complete")),
            Token::Comment(_) => {
                if raw.len() < 4 || !raw.ends_with("*/") {
                    return open("a comment");
                }
                Kind::Comment
            }
            Token::WhiteSpace(_) => Kind::Space,
            Token::Colon => Kind::Colon,
            Token::Semicolon => Kind::Semicolon,
            Token::Comma => Kind::Comma,
            Token::CloseCurlyBracket | Token::CloseParenthesis | Token::CloseSquareBracket => {
                return Err(error(css, start, format!("`{raw}` closes nothing")));
            }
            Token::Function(_)
            | Token::ParenthesisBlock
            | Token::SquareBracketBlock
            | Token::CurlyBracketBlock => {
                let close = match token {
                    Token::SquareBracketBlock => ']',
                    Token::CurlyBracketBlock => '}',
                    _ => ')',
                };
                let mut end = 0;
                let inner = parser
                    .parse_nested_block(|parser| {
                        let inner = read(css, parser);
                        end = parser.position().byte_index();
                        Ok::<_, ParseError<()>>(inner)
                    })
                    .unwrap_or_else(|_| Err(error(css, start, "this block cannot be read")))?;
                if !css[end..].starts_with(close) {
                    return open(&format!("`{raw}`"));
                }
                match token {
                    Token::Function(name) => Kind::Function(name.to_ascii_lowercase(), inner),
                    Token::SquareBracketBlock => Kind::Square(inner),
                    Token::CurlyBracketBlock => Kind::Curly(inner),
                    _ => Kind::Paren(inner),
                }
            }
            _ => Kind::Other,
        };
        nodes.push(Node {
            kind,
            range: start..parser.position().byte_index(),
        });
    }
}

/// Refuses each relative URL, at every depth.
fn urls(css: &str, nodes: &[Node]) -> Result<(), CssError> {
    let check = |url: &str, at: usize| {
        let url = url.trim_start();
        let scheme = url.split_once(':').is_some_and(|(scheme, _)| {
            scheme.starts_with(|first: char| first.is_ascii_alphabetic())
                && scheme
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"+.-".contains(&byte))
        });
        if url.starts_with('/') || url.starts_with('#') || scheme {
            Ok(())
        } else {
            Err(error(
                css,
                at,
                format!(
                    "`{url}` is a relative URL: in a page it starts at the URL of the page. \
                     Write a URL from the root, such as `/{}`",
                    url.trim_start_matches(['.', '/'])
                ),
            ))
        }
    };
    for node in nodes {
        match &node.kind {
            Kind::Url(url) => check(url, node.range.start)?,
            Kind::Function(name, inner)
                if matches!(
                    name.as_str(),
                    "url" | "src" | "image-set" | "-webkit-image-set"
                ) =>
            {
                for one in inner {
                    if let Kind::Str(url) = &one.kind {
                        check(url, one.range.start)?;
                    }
                }
            }
            _ => {}
        }
        if let Some(children) = node.children() {
            urls(css, children)?;
        }
    }
    Ok(())
}

/// What a selector has, for the rule that it needs a class of the file.
#[derive(Default)]
struct Found {
    /// A class that each matched element, or one above it, must have.
    needed: bool,
    /// Any class outside `:global`.
    class: bool,
    global: bool,
    /// An `&` anywhere.
    parent: bool,
}

struct Sheet<'a> {
    css: &'a str,
    /// The selector that is read now is inside a style rule.
    nested: bool,
    /// The place and the name of each class of a selector.
    renames: Vec<(Range<usize>, String)>,
    /// `:global(` and its `)`.
    removes: Vec<Range<usize>>,
}

/// The items up to and with the first `;` or `{}` block.
fn item(nodes: &[Node]) -> usize {
    nodes
        .iter()
        .position(|node| matches!(node.kind, Kind::Semicolon | Kind::Curly(_)))
        .map_or(nodes.len(), |at| at + 1)
}

/// The selectors of a list in a function.
fn choices(nodes: &[Node]) -> impl Iterator<Item = &[Node]> {
    nodes.split(|node| matches!(node.kind, Kind::Comma))
}

/// A custom property can hold a `{}` block, so its value ends only at `;`.
fn is_custom_property(nodes: &[Node]) -> bool {
    let mut words = nodes.iter().filter(|node| !node.is_blank());
    matches!(words.next().map(|node| &node.kind), Some(Kind::Ident(name)) if name.starts_with("--"))
        && matches!(words.next().map(|node| &node.kind), Some(Kind::Colon))
}

impl Sheet<'_> {
    fn fail<T>(&self, node: &Node, message: impl Into<String>) -> Result<T, CssError> {
        Err(error(self.css, node.range.start, message))
    }

    /// A list of rules: the file, or the block of an at-rule of the file.
    fn rules(&mut self, mut nodes: &[Node]) -> Result<(), CssError> {
        while let Some(first) = nodes.first() {
            if first.is_blank() || matches!(&self.css[first.range.clone()], "<!--" | "-->") {
                nodes = &nodes[1..];
                continue;
            }
            if let Kind::At(name) = &first.kind {
                let end = item(nodes);
                self.at_rule(name, &nodes[..end], None)?;
                nodes = &nodes[end..];
                continue;
            }
            let block = nodes
                .iter()
                .position(|node| matches!(node.kind, Kind::Curly(_) | Kind::Semicolon));
            let Some((at, Kind::Curly(inner))) = block.map(|at| (at, &nodes[at].kind)) else {
                return self.fail(first, "this rule is not complete: it has no `{` block");
            };
            self.selectors(&nodes[..at], &nodes[at], false)?;
            self.declarations(inner, true)?;
            nodes = &nodes[at + 1..];
        }
        Ok(())
    }

    /// The block of a style rule: declarations and nested rules.
    fn declarations(&mut self, mut nodes: &[Node], nested: bool) -> Result<(), CssError> {
        while let Some(first) = nodes.first() {
            if first.is_blank() || matches!(first.kind, Kind::Semicolon) {
                nodes = &nodes[1..];
                continue;
            }
            let custom = is_custom_property(nodes);
            let end = if custom {
                nodes
                    .iter()
                    .position(|node| matches!(node.kind, Kind::Semicolon))
                    .map_or(nodes.len(), |at| at + 1)
            } else {
                item(nodes)
            };
            let one = &nodes[..end];
            if let Kind::At(name) = &first.kind {
                self.at_rule(name, one, Some(nested))?;
            } else if let Some(Node {
                kind: Kind::Curly(inner),
                ..
            }) = one.last()
                && !custom
            {
                self.selectors(&one[..one.len() - 1], &one[one.len() - 1], nested)?;
                self.declarations(inner, true)?;
            } else if !one.iter().any(|node| matches!(node.kind, Kind::Colon)) {
                return self.fail(first, "this is not complete: no `:` and no `{` block");
            }
            nodes = &nodes[end..];
        }
        Ok(())
    }

    /// One at-rule with its `;` or block. `inside` is `Some` in a style block.
    fn at_rule(
        &mut self,
        name: &str,
        nodes: &[Node],
        inside: Option<bool>,
    ) -> Result<(), CssError> {
        let first = &nodes[0];
        let block = nodes.last().and_then(|node| match &node.kind {
            Kind::Curly(inner) => Some(inner),
            _ => None,
        });
        let ended = nodes
            .last()
            .is_some_and(|node| matches!(node.kind, Kind::Semicolon));
        match (name, block) {
            ("import", _) => self.fail(
                first,
                "`@import` does not work in a `<style>` of a component",
            ),
            ("charset", None) => Ok(()),
            ("layer", None) if ended => Ok(()),
            ("media" | "supports" | "container" | "layer" | "starting-style", Some(inner)) => {
                match inside {
                    Some(nested) => self.declarations(inner, nested),
                    None => self.rules(inner),
                }
            }
            ("scope", Some(inner)) => {
                let block = &nodes[nodes.len() - 1];
                let mut prelude = nodes[1..nodes.len() - 1]
                    .iter()
                    .filter(|node| !node.is_blank());
                let Some(Node {
                    kind: Kind::Paren(root),
                    ..
                }) = prelude.next()
                else {
                    return self.fail(
                        first,
                        "`@scope` needs a root, such as `@scope (.card)`: without one it is \
                         about the parent of the `<style>`",
                    );
                };
                self.selectors(root, block, inside == Some(true))?;
                // The limit after `to` only takes elements away.
                for node in prelude {
                    if let Kind::Paren(limit) = &node.kind {
                        self.walk(limit, &mut Found::default())?;
                    }
                }
                // The root has a class, so the rules are like nested rules.
                self.declarations(inner, true)
            }
            (
                "keyframes"
                | "-webkit-keyframes"
                | "-moz-keyframes"
                | "font-face"
                | "property"
                | "page"
                | "counter-style"
                | "font-feature-values"
                | "font-palette-values"
                | "view-transition"
                | "position-try",
                Some(_),
            ) => Ok(()),
            (
                "media" | "supports" | "container" | "layer" | "starting-style" | "scope"
                | "keyframes" | "font-face" | "property" | "page",
                None,
            ) => self.fail(first, format!("`@{name}` is not complete: it has no block")),
            _ => self.fail(first, format!("weave does not know the at-rule `@{name}`")),
        }
    }

    /// A selector list, before `block`. `nested` is true inside a style rule,
    /// where a selector is inside its parent already.
    fn selectors(&mut self, nodes: &[Node], block: &Node, nested: bool) -> Result<(), CssError> {
        self.nested = nested;
        for one in nodes.split(|node| matches!(node.kind, Kind::Comma)) {
            let Some(first) = one.iter().find(|node| !node.is_blank()) else {
                return self.fail(nodes.first().unwrap_or(block), "an empty selector");
            };
            let mut found = Found::default();
            self.walk(one, &mut found)?;
            let allowed =
                found.needed || (found.global && found.class) || (nested && !found.parent);
            if !allowed {
                return self.fail(
                    first,
                    "each selector needs a class of this file, so that it changes no other \
                     component: add one, or write `:global(…)` beside one",
                );
            }
        }
        Ok(())
    }

    fn walk(&mut self, nodes: &[Node], found: &mut Found) -> Result<(), CssError> {
        let mut at = 0;
        while at < nodes.len() {
            let node = &nodes[at];
            let next = nodes.get(at + 1);
            match &node.kind {
                Kind::Delim('.') => {
                    if let Some(Node {
                        kind: Kind::Ident(class),
                        range,
                    }) = next
                    {
                        self.renames.push((range.clone(), class.clone()));
                        found.needed = true;
                        found.class = true;
                        at += 1;
                    }
                }
                Kind::Delim('&') => {
                    // At the top level `&` is the root of the document.
                    found.parent = true;
                    found.needed |= self.nested;
                }
                Kind::Colon => match next.map(|next| &next.kind) {
                    Some(Kind::Function(name, inner)) if name == "global" => {
                        let end = nodes[at + 1].range.end;
                        self.global(nodes, at, inner)?;
                        self.removes.push(end - 1..end);
                        found.global = true;
                        at += 1;
                    }
                    Some(Kind::Ident(name)) if name.eq_ignore_ascii_case("global") => {
                        return self.fail(node, "write `:global(…)` with a selector inside");
                    }
                    Some(Kind::Function(name, inner))
                        if matches!(
                            name.as_str(),
                            "is" | "where" | "matches" | "-webkit-any" | "-moz-any"
                        ) =>
                    {
                        let mut all = true;
                        for choice in choices(inner) {
                            let mut one = Found::default();
                            self.walk(choice, &mut one)?;
                            all &= one.needed || (one.global && one.class);
                            found.parent |= one.parent;
                        }
                        found.needed |= all;
                        at += 1;
                    }
                    // What it names is not what the selector matches.
                    Some(Kind::Function(name, inner)) if name == "not" => {
                        let mut one = Found::default();
                        self.walk(inner, &mut one)?;
                        found.parent |= one.parent;
                        at += 1;
                    }
                    // A class here counts only beside `:global`.
                    Some(Kind::Function(name, inner))
                        if matches!(name.as_str(), "has" | "nth-child" | "nth-last-child") =>
                    {
                        let mut all = true;
                        for choice in choices(inner) {
                            let mut one = Found::default();
                            self.walk(choice, &mut one)?;
                            all &= one.class;
                            found.global |= one.global;
                            found.parent |= one.parent;
                        }
                        found.class |= all;
                        at += 1;
                    }
                    _ => {}
                },
                // `[class~=".x"]` is text, not a class.
                Kind::Square(_) => {}
                Kind::Function(_, inner) | Kind::Paren(inner) | Kind::Curly(inner) => {
                    let mut one = Found::default();
                    self.walk(inner, &mut one)?;
                    found.add(&one);
                }
                _ => {}
            }
            at += 1;
        }
        Ok(())
    }

    /// `:global(…)`, where `nodes[at]` is its `:`.
    fn global(&mut self, nodes: &[Node], at: usize, inner: &[Node]) -> Result<(), CssError> {
        let colon = &nodes[at];
        let Some(first) = inner.iter().find(|node| !node.is_blank()) else {
            return self.fail(colon, "`:global()` needs a selector");
        };
        if inner.iter().any(|node| matches!(node.kind, Kind::Comma)) {
            return self.fail(colon, "`:global(…)` takes one selector, without a `,`");
        }
        if inner.windows(2).any(|pair| {
            matches!(pair[0].kind, Kind::Colon)
                && matches!(&pair[1].kind, Kind::Function(name, _) if name == "global")
        }) {
            return self.fail(colon, "`:global(…)` cannot hold another `:global`");
        }
        // Right after another part, a type name would join that part.
        let joined = nodes[..at]
            .iter()
            .rev()
            .find(|node| !matches!(node.kind, Kind::Comment))
            .is_some_and(|node| {
                !matches!(node.kind, Kind::Space | Kind::Delim('>' | '+' | '~' | '|'))
            });
        if joined && matches!(first.kind, Kind::Ident(_) | Kind::Delim('*')) {
            return self.fail(
                colon,
                "`:global(…)` cannot start with a type name right after another part",
            );
        }
        let start = colon.range.start;
        let inside = inner.first().map_or(start, |node| node.range.start);
        self.removes.push(start..inside);
        Ok(())
    }
}

impl Found {
    /// Takes what an argument of a function found, without its `needed`.
    fn add(&mut self, other: &Found) {
        self.class |= other.class;
        self.global |= other.global;
        self.parent |= other.parent;
    }
}

#[cfg(test)]
mod tests {
    use super::{Compiled, compile};

    fn ok(css: &str) -> Compiled {
        compile(css, "app", "src/card.css")
            .unwrap_or_else(|error| panic!("{css:?}: line {}: {}", error.line, error.message))
    }

    /// The CSS with `-S` in place of the suffix.
    fn scoped(css: &str) -> String {
        let out = ok(css);
        out.css.replace(&format!("-{}", out.id), "-S")
    }

    fn names(css: &str) -> Vec<String> {
        ok(css).classes.into_iter().map(|(rust, _)| rust).collect()
    }

    #[track_caller]
    fn fails(css: &str, line: u32, needle: &str) {
        match compile(css, "app", "src/card.css") {
            Ok(out) => panic!("{css:?} compiles to {:?}", out.css),
            Err(error) => {
                assert!(error.message.contains(needle), "{css:?}: {}", error.message);
                assert_eq!(error.line, line, "{css:?}: {}", error.message);
            }
        }
    }

    #[track_caller]
    fn same(css: &str, expected: &str) {
        assert_eq!(scoped(css), expected, "{css:?}");
    }

    #[test]
    fn classes_of_selectors_get_the_suffix() {
        same(
            ".a .b > .c.d, p.a { x: y }",
            ".a-S .b-S > .c-S.d-S, p.a-S { x: y }",
        );
        assert_eq!(names(".b, .a { } .b:hover { }"), ["a", "b"]);
    }

    #[test]
    fn comments_strings_urls_and_values_are_not_selectors() {
        same(
            "/* .no {} */ .a::after { content: \".no {\"; b: url(/x.no) ; c: .5em; d: url(\"/y.no\") }",
            "/* .no {} */ .a-S::after { content: \".no {\"; b: url(/x.no) ; c: .5em; d: url(\"/y.no\") }",
        );
        same(".a[data-x=\".no\"] {}", ".a-S[data-x=\".no\"] {}");
        same(".a { --x: { .no: 1 }; }", ".a-S { --x: { .no: 1 }; }");
        assert_eq!(names(".a { b: c.d } /* .e */"), ["a"]);
    }

    #[test]
    fn escapes_are_read_and_written_as_css() {
        assert_eq!(names(".\\61 b {}"), ["ab"]);
        same(".\\61 b {}", ".ab-S {}");
        same(".caf\u{e9} {}", ".caf\u{e9}-S {}");
        fails(".a\\.b {}", 1, "`a.b`");
    }

    #[test]
    fn functions_of_selectors() {
        same(
            ":is(.a, .b) :where(.c):not(.d):has(> .e) {}",
            ":is(.a-S, .b-S) :where(.c-S):not(.d-S):has(> .e-S) {}",
        );
        same(".a:nth-child(2 of .b) {}", ".a-S:nth-child(2 of .b-S) {}");
    }

    #[test]
    fn each_selector_needs_a_class_of_the_file() {
        for css in [
            "h2 {}",
            "* {}",
            "#a {}",
            ".a, h2 {}",
            "h2:not(.a) {}",
            "div:has(.a) {}",
            ":is(.a, h2) {}",
            ":global(.a) {}",
            "::selection {}",
            "@media print { h2 {} }",
            "@supports (display: grid) { .a {} h2 {} }",
        ] {
            fails(css, 1, "class of this file");
        }
        for css in [
            "h2.a {}",
            ".a h2 {}",
            "h2 + .a {}",
            ":is(.a, .b) p {}",
            "div:where(.a) {}",
        ] {
            ok(css);
        }
    }

    #[test]
    fn global_keeps_its_names() {
        same(":global(.dark) .a {}", ".dark .a-S {}");
        same(".a :global(p.x > em) {}", ".a-S p.x > em {}");
        same(".a:global(.open) {}", ".a-S.open {}");
        same(".a:global(:hover) {}", ".a-S:hover {}");
        same(":global(body):has(.a) {}", "body:has(.a-S) {}");
        same(".a:not(:global(.x)) {}", ".a-S:not(.x) {}");
        assert_eq!(names(":global(.dark) .a {}"), ["a"]);
        fails(".a:global(div) {}", 1, ":global");
        fails(":global(h2, h3) .a {}", 1, ":global");
        fails(":global .a {}", 1, ":global");
        fails(":global() .a {}", 1, ":global");
    }

    #[test]
    fn a_class_inside_not_never_counts() {
        fails(":global(h2):not(.a) {}", 1, "class of this file");
        fails(":global(body):not(.a) p {}", 1, "class of this file");
        ok(".a:not(.b) {}");
    }

    #[test]
    fn each_choice_of_a_list_is_checked_on_its_own() {
        for css in [
            ":where(.a, :global(h2)) {}",
            ":is(:global(h2), .a) {}",
            ":global(body) :is(.a, h2) {}",
            ":global(body):has(.a, h2) {}",
            ":global(li):nth-child(1 of .a, li) {}",
        ] {
            fails(css, 1, "class of this file");
        }
        for css in [
            ":where(.a, :global(body):has(.b)) {}",
            ".b:where(.a, :global(h2)) {}",
            ":global(body):has(> .a, .b) {}",
            ":global(li):nth-child(1 of .a) {}",
        ] {
            ok(css);
        }
    }

    #[test]
    fn the_parent_at_the_top_level_is_not_a_parent() {
        for css in [
            "& {}",
            "& h2 {}",
            "@media print { & p {} }",
            "@supports (display: grid) { & p {} }",
        ] {
            fails(css, 1, "class of this file");
        }
        ok("& .a {}");
        ok(".a { @media print { & p {} } }");
    }

    #[test]
    fn an_empty_selector_is_an_error() {
        fails("{}", 1, "empty selector");
        fails(".a {}\n{}", 2, "empty selector");
        fails(".a {\n {} }", 2, "empty selector");
        fails("@media print {\n\n {} }", 3, "empty selector");
        fails(".a, {}", 1, "empty selector");
        fails("@scope () {}", 1, "empty selector");
    }

    #[test]
    fn a_scope_with_a_root_of_the_file_holds_nested_rules() {
        same("@scope (.a) { img {} }", "@scope (.a-S) { img {} }");
        same(
            "@scope (.a, .b) to (img) { :scope { x: y } p {} }",
            "@scope (.a-S, .b-S) to (img) { :scope { x: y } p {} }",
        );
        ok("@scope (.a) { color: red }");
        ok("@media print { @scope (.a) { p {} } }");
        ok(".a { @scope (img) { b {} } }");
        for css in [
            "@scope (img) { .a {} }",
            "@scope (.a, img) { p {} }",
            "@scope (div) { color: red }",
        ] {
            fails(css, 1, "class of this file");
        }
        for css in [
            "@scope { .a {} }",
            "@scope to (.a) { .a {} }",
            ".a { @scope { p {} } }",
        ] {
            fails(css, 1, "needs a root");
        }
    }

    #[test]
    fn a_nul_character_is_an_error() {
        fails(".a {}\n.b { content: \"\0\" }", 2, "NUL");
    }

    #[test]
    fn nested_rules() {
        same(
            ".a { x: y; .b { } h2 { } & + p { } > em { } a:hover { } @media print { .c { } em { } } }",
            ".a-S { x: y; .b-S { } h2 { } & + p { } > em { } a:hover { } @media print { .c-S { } em { } } }",
        );
        fails(".a { :global(x), :not(&) p {} }", 1, "class of this file");
    }

    #[test]
    fn at_rules_with_rules() {
        same(
            "@media screen and (min-width: 1px) { .a {} } @supports selector(.b) { .a {} }\n\
             @container card (width > 1px) { .a {} } @layer x.y { .a {} } @layer p, q; @starting-style { .a {} }",
            "@media screen and (min-width: 1px) { .a-S {} } @supports selector(.b) { .a-S {} }\n\
             @container card (width > 1px) { .a-S {} } @layer x.y { .a-S {} } @layer p, q; @starting-style { .a-S {} }",
        );
        same(
            "@scope (.a) to (.b) { .c {} }",
            "@scope (.a-S) to (.b-S) { .c-S {} }",
        );
    }

    #[test]
    fn keyframes_and_other_declarations_are_not_changed() {
        same(
            "@keyframes spin { from {} 50.5% { a: b } to {} } .a { animation: spin 1s }",
            "@keyframes spin { from {} 50.5% { a: b } to {} } .a-S { animation: spin 1s }",
        );
        ok(
            "@font-face { font-family: x; src: url(/x.woff2) } @property --p { syntax: \"*\"; inherits: false }",
        );
        ok("@-webkit-keyframes x { 0% {} } @page { margin: 0 }");
    }

    #[test]
    fn what_a_page_cannot_hold_is_an_error() {
        fails(".a {}\n@import \"x.css\";", 2, "@import");
        fails("@\\69mport url(/x.css);", 1, "@import");
        fails(".a {}\n\n.b { content: \"</STYLE>\" }", 3, "</style");
        fails("/* </style> */", 1, "</style");
        fails("@unknown { .a {} }", 1, "@unknown");
        for url in [
            "url(a.png)",
            "url( 'a.png' )",
            "url(\"../a.png\")",
            "u\\72l(a.png)",
            "url(./a.png)",
            "image-set(\"a.png\" 1x)",
            "url()",
        ] {
            fails(&format!(".a {{\n b: {url} }}"), 2, "relative");
            fails(&format!("@font-face {{ src: {url} }}"), 1, "relative");
            fails(&format!(".a {{ --x: {url} }}"), 1, "relative");
        }
        for url in [
            "url(/a.png)",
            "url(//host/a.png)",
            "url(https://host/a.png)",
            "url('data:image/png;base64,AA')",
            "url(#mask)",
            "image-set(\"/a.png\" 1x, url(/b.png) 2x)",
        ] {
            ok(&format!(".a {{ b: {url} }}"));
        }
    }

    #[test]
    fn incomplete_css_is_an_error() {
        for css in [
            ".a {",
            ".a { b: c",
            ".a { .b {}",
            "@media print { .a {}",
            ".a {} }",
            ".a { b: \"x }",
            ".a { b: \"x\\\" }",
            ".a { b: 'x\n' }",
            "/* x",
            ".a {} /*/",
            ".a { b: url(/x }",
            ".a { b: f(1 }",
            ".a[x {}",
            ".a {} .b",
            ".a {} ; .b {}",
            "@media print",
        ] {
            assert!(
                compile(css, "app", "src/card.css").is_err(),
                "{css:?} compiles"
            );
        }
        fails(".a {}\n.b {\n", 2, "not closed");
        ok("");
        ok("  /* only a comment */  ");
    }

    #[test]
    fn two_classes_with_one_rust_name_are_an_error() {
        fails(".a-b {}\n.a_b {}", 2, "a_b");
        fails(".self {}", 1, "self");
        fails("._ {}", 1, "`_`");
        assert_eq!(names(".type .match .a-b {}"), ["a_b", "r#match", "r#type"]);
    }

    #[test]
    fn the_suffix_depends_on_the_crate_the_path_and_the_content_only() {
        let id = |css: &str, krate: &str, path: &str| {
            compile(css, krate, path).ok().expect("compiles").id
        };
        let one = id(".a {}\n", "app", "src/card.css");
        assert_eq!(one.len(), 8);
        assert_eq!(one, id(".a {}\n", "app", "src/card.css"));
        assert_eq!(one, id(".a {}\r\n", "app", "src/card.css"));
        assert_ne!(one, id(".a { }\n", "app", "src/card.css"));
        assert_ne!(one, id(".a {}\n", "other", "src/card.css"));
        assert_ne!(one, id(".a {}\n", "app", "src/panel.css"));
        // The parts do not run into each other.
        assert_ne!(id("", "ab", "c"), id("", "a", "bc"));
    }
}
