//! Progressive enhancement for `<form method="post">` elements.
//!
//! When JavaScript is off, standard HTML forms post directly to the server.
//! On pages without islands, this inline script intercepts same-origin
//! `application/x-www-form-urlencoded` POST forms, submits them via `fetch`,
//! follows 303 redirects, and swaps `<main>` (or `<body>` children) in place
//! without a full page reload.

/// Inline JavaScript that progressively enhances POST forms without a full page load.
pub(crate) const SCRIPT: &str = concat!(
    "(()=>{",
    "if(window.__weaveForms)return;window.__weaveForms=1;",
    "let busy=false;",
    "window.addEventListener(\"popstate\",()=>location.reload());",
    "document.addEventListener(\"submit\",async e=>{",
    "const f=e.target;",
    "if(!(f instanceof HTMLFormElement)||e.defaultPrevented)return;",
    "if((f.getAttribute(\"method\")||\"get\").toLowerCase()!==\"post\")return;",
    "if(f.hasAttribute(\"data-weave-reload\"))return;",
    "if(f.target&&f.target!==\"_self\")return;",
    "const enc=(f.getAttribute(\"enctype\")||\"\").toLowerCase();",
    "if(enc&&enc!==\"application/x-www-form-urlencoded\")return;",
    "const action=f.getAttribute(\"action\")||location.href;",
    "const url=new URL(action,location.href);",
    "if(url.origin!==location.origin)return;",
    "e.preventDefault();",
    "if(busy)return;busy=true;",
    "try{",
    "const fd=new FormData(f,e.submitter||undefined);",
    "const body=new URLSearchParams();",
    "for(const[k,v]of fd.entries()){if(typeof v===\"string\")body.append(k,v);}",
    "const res=await fetch(url.href,{",
    "method:\"POST\",",
    "headers:{\"content-type\":\"application/x-www-form-urlencoded;charset=UTF-8\",\"accept\":\"text/html\"},",
    "body:body.toString(),",
    "credentials:\"same-origin\",",
    "redirect:\"follow\"",
    "});",
    "const ct=(res.headers.get(\"content-type\")||\"\").toLowerCase();",
    "if(!ct.includes(\"text/html\")){location.assign(res.url||url.href);return;}",
    "const html=await res.text();",
    "const doc=new DOMParser().parseFromString(html,\"text/html\");",
    "if(doc.title)document.title=doc.title;",
    "if(res.redirected&&res.url){",
    "const next=new URL(res.url,location.href);",
    "if(next.origin!==location.origin){location.assign(res.url);return;}",
    "if(next.href!==location.href)history.pushState(null,\"\",next.pathname+next.search+next.hash);",
    "}",
    "const nm=doc.querySelector(\"main\"),cm=document.querySelector(\"main\");",
    "if(nm&&cm){cm.replaceWith(document.importNode(nm,true));}",
    "else if(doc.body&&document.body){",
    "for(const s of doc.body.querySelectorAll(\"script\"))s.remove();",
    "document.body.replaceChildren(...doc.body.childNodes);",
    "}",
    "}finally{busy=false;}",
    "});",
    "})();"
);

/// Whether rendered HTML contains an enhanceable `<form method="post">`.
///
/// Forms with `data-weave-reload` or a non-urlencoded `enctype` (such as
/// `multipart/form-data`) are not enhanced.
pub(crate) fn has_post_form(html: &str) -> bool {
    let lower = html.to_ascii_lowercase();
    let mut rest = lower.as_str();
    while let Some(index) = rest.find("<form") {
        let after = &rest[index + 5..];
        let boundary = after
            .bytes()
            .next()
            .is_none_or(|b| b.is_ascii_whitespace() || b == b'>' || b == b'/');
        if !boundary {
            rest = after;
            continue;
        }
        let Some(end) = after.find('>') else {
            break;
        };
        let attrs = &after[..end];
        if is_enhanceable_form(attrs) {
            return true;
        }
        rest = &after[end + 1..];
    }
    false
}

fn is_enhanceable_form(attrs: &str) -> bool {
    if attrs.contains("data-weave-reload") {
        return false;
    }
    let has_post = attr_value(attrs, "method").is_some_and(|v| v == "post");
    if !has_post {
        return false;
    }
    if let Some(enctype) = attr_value(attrs, "enctype")
        && enctype != "application/x-www-form-urlencoded"
    {
        return false;
    }
    true
}

/// Reads the lowercase value of an attribute inside a lowercased opening tag.
fn attr_value<'a>(attrs: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = attrs;
    while let Some(pos) = rest.find(name) {
        let before_ok = pos == 0 || rest.as_bytes()[pos - 1].is_ascii_whitespace();
        let after = &rest[pos + name.len()..];
        if !before_ok {
            rest = after;
            continue;
        }
        let after = after.trim_start();
        let Some(after) = after.strip_prefix('=') else {
            rest = after;
            continue;
        };
        let after = after.trim_start();
        if let Some(quoted) = after.strip_prefix('"') {
            return quoted.split('"').next();
        }
        if let Some(quoted) = after.strip_prefix('\'') {
            return quoted.split('\'').next();
        }
        return after.split_whitespace().next();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::has_post_form;

    #[test]
    fn detects_standard_post_forms() {
        assert!(has_post_form(
            "<form method=\"post\"><button>Go</button></form>"
        ));
        assert!(has_post_form("<FORM action=\"/x\" METHOD=\"POST\"></FORM>"));
        assert!(has_post_form("<form method='post'></form>"));
        assert!(has_post_form(
            "<form method=\"post\" enctype=\"application/x-www-form-urlencoded\"></form>"
        ));
    }

    #[test]
    fn skips_get_multipart_and_opt_out_forms() {
        assert!(!has_post_form("<form><input name=\"q\"></form>"));
        assert!(!has_post_form("<form method=\"get\"></form>"));
        assert!(!has_post_form(
            "<form method=\"post\" data-weave-reload></form>"
        ));
        assert!(!has_post_form(
            "<form method=\"post\" enctype=\"multipart/form-data\"></form>"
        ));
        assert!(!has_post_form("<formatted method=\"post\"></formatted>"));
    }

    #[test]
    fn the_method_must_be_an_attribute_of_a_complete_form_tag() {
        assert!(!has_post_form("<form method=post"));
        assert!(!has_post_form("<form data-method=post></form>"));
        assert!(!has_post_form("<form method-name=post></form>"));
        assert!(has_post_form("<form data-method=get method = post></form>"));
        assert!(has_post_form(
            "<form method disabled></form><form method=post>"
        ));
        assert_eq!(
            super::attr_value("method=post action=/", "method"),
            Some("post")
        );
    }
}
