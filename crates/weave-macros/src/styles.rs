//! `styles!`: a CSS file becomes one constant for each of its classes (ADR 0023).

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
        same(":global(h2):not(.a) {}", "h2:not(.a-S) {}");
        assert_eq!(names(":global(.dark) .a {}"), ["a"]);
        fails(".a:global(div) {}", 1, ":global");
        fails(":global(h2, h3) .a {}", 1, ":global");
        fails(":global .a {}", 1, ":global");
        fails(":global() .a {}", 1, ":global");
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
