//! The HTML document around a rendered page.

use weave_view::Rendered;

use crate::dev;
use crate::forms;
use crate::links;

pub(crate) const NOT_FOUND: &str = "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>Not found</title></head><body><h1>404 Not found</h1></body></html>";

pub(crate) const ERROR: &str = "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>Error</title></head><body><h1>500 Internal server error</h1></body></html>";

/// The layout of `<weave-island>` when it has no `style` attribute.
const ISLAND_STYLE: &str = "weave-island{display:contents}";

/// The layout of `<weave-suspense>` when it has no `style` attribute.
const SUSPENSE_STYLE: &str = "weave-suspense{display:contents}";

/// Without JavaScript, at the end of a streamed page: the fallbacks that wait
/// are hidden and the parts are shown.
pub(crate) const NO_SCRIPT_STYLE: &str = "weave-suspense[data-weave-id]{display:none!important}\
     weave-part{display:contents!important}";

/// The JavaScript function `css(id, text)`, which adds a component style that
/// the page does not have. `window.__weaveCss` holds the ids, as for the
/// browser package (ADR 0023). It never throws: the content must arrive also in
/// a browser that cannot add the sheet. Its syntax is no newer than that of the
/// scripts, since one unknown syntax stops a whole script.
macro_rules! adopt_css {
    () => {
        concat!(
            "const css=(i,t)=>{try{",
            "const w=window.__weaveCss||(window.__weaveCss={});",
            "if(w[i]||document.querySelector(`style[data-weave-css=\"${i}\"]`))return;",
            "const n=new CSSStyleSheet();n.replaceSync(t);",
            "document.adoptedStyleSheets=[...document.adoptedStyleSheets,n];",
            "w[i]=1}catch{}};"
        )
    };
}
pub(crate) use adopt_css;

/// Moves the nodes of the part before it into its boundary. The text is the
/// same for each part, so the policy has one hash for it (ADR 0018).
pub(crate) const PART_SCRIPT: &str = concat!(
    "(()=>{",
    "const s=document.currentScript,p=s.previousElementSibling;",
    "s.remove();",
    "if(p?.localName!==\"weave-part\")return;",
    adopt_css!(),
    // The styles come first, so the nodes have them when they move.
    "for(const[i,t]of Object.entries(JSON.parse(p.dataset.weaveCss||\"{}\")))css(i,t);",
    "const b=document.querySelector(`weave-suspense[data-weave-id=\"${p.dataset.weaveId}\"]`);",
    "if(b){",
    "const e=(n,t)=>n.dispatchEvent(new Event(t,{bubbles:true}));",
    "e(p,\"weave:before-swap\");e(b,\"weave:before-swap\");",
    "b.removeAttribute(\"data-weave-id\");",
    "b.removeAttribute(\"aria-busy\");",
    "b.replaceChildren(...p.childNodes);",
    "e(b,\"weave:after-swap\");",
    "const l=p.dataset.weaveLoader;",
    "if(l&&!window.__weaveLoader){",
    "window.__weaveLoader=1;",
    "const m=document.createElement(\"script\");",
    "m.type=\"module\";m.textContent=l;document.body.append(m);",
    "}",
    "}",
    "p.remove();",
    "})();"
);

/// The boundaries of a rendered page.
#[derive(Clone, Copy)]
pub(crate) struct Boundaries {
    /// It has a `<weave-suspense>`.
    pub(crate) wrappers: bool,
    /// Some of them wait, so the page streams.
    pub(crate) waiting: bool,
}

/// A complete HTML document, and what its content security policy needs.
pub(crate) struct Document {
    pub(crate) html: String,
    /// The text of each inline script that the browser runs.
    pub(crate) scripts: Vec<String>,
    /// The text of each `<style>`.
    pub(crate) styles: Vec<String>,
    /// The ids of the component styles in the document.
    pub(crate) sheets: Vec<&'static str>,
    /// Whether the document loads the browser package, which is WebAssembly.
    pub(crate) wasm: bool,
    /// Where the parts of a page that streams go: before its `</body>`.
    pub(crate) end: usize,
}

/// The script that loads the browser package, when its name is one.
pub(crate) fn loader(package: Option<&str>, folder: &str, base_path: &str) -> Option<String> {
    let package = package.filter(|package| is_package_name(package))?;
    Some(format!(
        "import init from \"{base_path}/_weave/{folder}{package}.js\";init({{module_or_path:\"{base_path}/_weave/{folder}{package}_bg.wasm\"}});"
    ))
}

/// Add the loader for the islands in this document. An enhanced form can
/// also bring the first island to a page, so the policy must allow that
/// loader before the form submits. Development mode adds a reload script.
///
/// A page that streams has the form script also without a form, because a
/// part can bring one. Its loader has `async`, so the islands start before the
/// last part. When it has no island yet, the loader is not in the page: it is
/// the second value, for the first part that has one.
///
/// With `bare_islands` the document was rendered without the `style` attribute
/// of the islands, so it gets the rule for them. The answer to a form does not
/// change the head, so a page that can get an island from one has it at once.
/// So does a page that is `marked` with a shell: a link can bring an island.
///
/// A marked page has the script for links in the place of the form script,
/// also without a form. Its attribute has the loader, for a page that a click
/// brings.
#[allow(clippy::too_many_arguments)]
pub(crate) fn page(
    rendered: Rendered,
    package: Option<&str>,
    folder: &str,
    dev: Option<&str>,
    base_path: &str,
    enhance_forms: bool,
    islands: bool,
    bare_islands: bool,
    marked: bool,
    boundaries: Boundaries,
) -> (Document, Option<String>) {
    let streams = boundaries.waiting;
    let form = !marked && enhance_forms && (streams || forms::has_post_form(&rendered.html));
    let wanted = rendered.islands > 0 || ((form || streams || marked) && islands);
    let loader = loader(package.filter(|_| wanted), folder, base_path);
    let wasm = loader.is_some();
    let late_loader = loader.clone().filter(|_| streams && rendered.islands == 0);
    let early = if streams { " async" } else { "" };
    let mut tags: String = loader
        .iter()
        .filter(|_| rendered.islands > 0)
        .map(|code| format!("<script type=\"module\"{early}>{code}</script>"))
        .collect();
    let mut scripts = rendered.scripts;
    let attribute = loader.as_deref().filter(|_| marked).map(|code| {
        let value = code.replace('&', "&amp;").replace('"', "&quot;");
        format!(" data-weave-loader=\"{value}\"")
    });
    scripts.extend(loader);
    let shell_script = if marked {
        Some(links::script(enhance_forms))
    } else {
        form.then_some(forms::SCRIPT)
    };
    if let Some(code) = shell_script {
        tags.push_str("<script");
        tags.push_str(attribute.as_deref().unwrap_or_default());
        tags.push('>');
        tags.push_str(code);
        tags.push_str("</script>");
        scripts.push(code.to_owned());
    }
    if let Some(code) = dev.map(|build| dev::script(build, base_path)) {
        tags.push_str(&format!("<script>{code}</script>"));
        scripts.push(code);
    }
    if streams {
        scripts.push(PART_SCRIPT.to_owned());
    }
    let mut body = rendered.html;
    let mut styles = rendered.styles;
    let length = body.len();
    // The bytes of the rules that go to the place of the component styles.
    let mut rules_length = 0;
    if bare_islands {
        // Without a `<head>`, the parser puts an early `<style>` into it.
        let at = rendered.head_end.unwrap_or(0);
        let rules = [
            (boundaries.wrappers, SUSPENSE_STYLE),
            (wanted, ISLAND_STYLE),
        ];
        for (needed, rule) in rules {
            if needed {
                let rule_tag = format!("<style>{rule}</style>");
                rules_length += rule_tag.len();
                body.insert_str(at, &rule_tag);
                styles.push(rule.to_owned());
            }
        }
    }
    if streams {
        styles.push(NO_SCRIPT_STYLE.to_owned());
    }
    const DOCTYPE: &str = "<!DOCTYPE html>";
    let mut html = String::with_capacity(body.len() + tags.len() + DOCTYPE.len());
    html.push_str(DOCTYPE);
    // A page that streams is cut at the `</body>` element, not at a text that
    // looks like its end tag. The other pages keep the bytes that they had.
    let mut end = if streams {
        // The rules above move `</body>` when they are before it.
        let rules_at = rendered.head_end.unwrap_or(0);
        let at = rendered.body_end.map_or(body.len(), |at| {
            if rules_at < at {
                at + body.len() - length
            } else {
                at
            }
        });
        html.push_str(&body[..at]);
        html.push_str(&tags);
        let end = html.len();
        html.push_str(&body[at..]);
        end
    } else {
        insert(&mut html, &body, &tags);
        html.len()
    };
    // The component styles go to the end of `<head>`, after the rules above.
    // They are added last, so their text cannot look like the end of the body.
    if !rendered.sheets.is_empty() {
        let tags: String = rendered
            .sheets
            .iter()
            .map(|sheet| {
                styles.push(sheet.css().to_owned());
                let (id, css) = (sheet.id(), sheet.css());
                format!("<style data-weave-css=\"{id}\">{css}</style>")
            })
            .collect();
        let at = DOCTYPE.len() + rendered.head_end.unwrap_or(0) + rules_length;
        html.insert_str(at, &tags);
        end = if streams {
            end + tags.len()
        } else {
            html.len()
        };
    }
    let document = Document {
        end,
        html,
        scripts,
        styles,
        sheets: rendered.sheets.iter().map(|sheet| sheet.id()).collect(),
        wasm,
    };
    (document, late_loader)
}

/// A built-in page, with the reload script in the development mode.
pub(crate) fn plain(document: &str, dev: Option<&str>, base_path: &str) -> Document {
    let code = dev.map(|build| dev::script(build, base_path));
    let tag = code
        .as_ref()
        .map(|code| format!("<script>{code}</script>"))
        .unwrap_or_default();
    let mut html = String::with_capacity(document.len() + tag.len());
    insert(&mut html, document, &tag);
    Document {
        end: html.len(),
        html,
        scripts: code.into_iter().collect(),
        styles: Vec::new(),
        sheets: Vec::new(),
        wasm: false,
    }
}

/// Writes `document` with `scripts` at the end of its body.
fn insert(html: &mut String, document: &str, scripts: &str) {
    match document.rfind("</body>") {
        Some(end_of_body) if !scripts.is_empty() => {
            html.push_str(&document[..end_of_body]);
            html.push_str(scripts);
            html.push_str(&document[end_of_body..]);
        }
        _ => {
            html.push_str(document);
            html.push_str(scripts);
        }
    }
}

/// The name goes into a script, so it must not be able to end the string or the tag.
fn is_package_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().all(|character| {
            character.is_ascii_alphanumeric() || character == '_' || character == '-'
        })
}
