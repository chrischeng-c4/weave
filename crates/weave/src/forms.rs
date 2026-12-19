//! Progressive enhancement for `<form method="post">` elements.
//!
//! When JavaScript is off, standard HTML forms post directly to the server.
//! With JavaScript enabled, this inline script intercepts same-origin
//! `application/x-www-form-urlencoded` and `multipart/form-data` POST forms,
//! submits them via `fetch`,
//! follows 303 redirects, and swaps `<main>` (or `<body>` children) in place
//! without a full page reload.
//!
//! While a post is on its way, the form has `aria-busy`. When the server
//! cannot be reached, gives no answer within 60 seconds, or answers with another status than 2xx or 422, nothing is
//! swapped and the form gets `data-weave-error` and the event `weave:error`.
//! After a swap the script moves the focus. ADR 0011 gives the rules.
//!
//! The script fires `weave:before-swap` and `weave:after-swap` on the region
//! that it replaces, so that the islands there are unmounted and mounted. When
//! the answer brings the first island to the page, it also adds the loader
//! script of the answer.

/// Inline JavaScript that progressively enhances POST forms without a full page load.
pub(crate) const SCRIPT: &str = concat!(
    "(()=>{",
    "if(window.__weaveForms)return;window.__weaveForms=1;",
    "let busy=false;",
    "const loader=d=>[...d.querySelectorAll(\"script[type=module]\")]",
    ".find(s=>s.textContent.startsWith(\"import init from \"));",
    "let loaded=!!loader(document);",
    "const emit=(el,name)=>el.dispatchEvent(new Event(name,{bubbles:true}));",
    "window.addEventListener(\"popstate\",()=>location.reload());",
    "document.addEventListener(\"submit\",async e=>{",
    "const f=e.target;",
    "if(!(f instanceof HTMLFormElement)||e.defaultPrevented)return;",
    // The attributes of the pressed button win, as they do for the browser.
    "const b=e.submitter;",
    "const own=n=>b?.getAttribute(\"form\"+n)??f.getAttribute(n)??\"\";",
    "if(own(\"method\").toLowerCase()!==\"post\")return;",
    "if(f.hasAttribute(\"data-weave-reload\"))return;",
    "const to=own(\"target\");",
    "if(to&&to!==\"_self\")return;",
    "const enc=own(\"enctype\").toLowerCase();",
    // The `enctype` alone says whether files are sent, as without JavaScript.
    "const multi=enc===\"multipart/form-data\";",
    "if(enc&&!multi&&enc!==\"application/x-www-form-urlencoded\")return;",
    "const action=own(\"action\")||location.href;",
    "const url=new URL(action,location.href);",
    "if(url.origin!==location.origin)return;",
    "e.preventDefault();",
    "if(busy)return;busy=true;",
    "const fail=s=>{",
    "f.setAttribute(\"data-weave-error\",s||\"network\");",
    "f.dispatchEvent(new CustomEvent(\"weave:error\",{bubbles:true,detail:{status:s}}));",
    "};",
    "try{",
    "const fd=new FormData(f,b||undefined);",
    "const body=new URLSearchParams();",
    // As the browser: a urlencoded form sends the name of a file.
    "if(!multi)for(const[k,v]of fd)body.append(k,typeof v===\"string\"?v:v.name);",
    "const h={\"accept\":\"text/html\"};",
    // For `FormData` the browser writes the type, with its boundary.
    "if(!multi)h[\"content-type\"]=\"application/x-www-form-urlencoded;charset=UTF-8\";",
    "f.removeAttribute(\"data-weave-error\");",
    "f.setAttribute(\"aria-busy\",\"true\");",
    "b&&b.setAttribute(\"aria-disabled\",\"true\");",
    "let res,html;",
    // A hanging connection would block every enhanced form of the page. The
    // limit covers the reading of the answer too.
    "const c=new AbortController(),t=setTimeout(()=>c.abort(),60000);",
    // Only the exchange with the server is in this `try`: an error of the
    // page after it must not look like a lost connection.
    "try{",
    "res=await fetch(url.href,{",
    "method:\"POST\",",
    "headers:h,",
    "body:multi?fd:body.toString(),",
    "credentials:\"same-origin\",",
    "redirect:\"follow\",",
    "signal:c.signal",
    "});",
    "if(!res.ok&&res.status!==422){",
    "if(res.redirected)location.assign(res.url);else fail(res.status);",
    "return;",
    "}",
    "const ct=(res.headers.get(\"content-type\")||\"\").toLowerCase();",
    "if(!ct.includes(\"text/html\")){location.assign(res.url||url.href);return;}",
    "html=await res.text();",
    "}catch{fail(0);return;}finally{clearTimeout(t);}",
    "const doc=new DOMParser().parseFromString(html,\"text/html\");",
    "if(doc.title)document.title=doc.title;",
    // The address that a browser without JavaScript shows. It is set before
    // the swap, so that the islands and the new content see it.
    "const next=res.redirected?new URL(res.url):url;",
    "if(next.origin!==location.origin){location.assign(next.href);return;}",
    "const same=next.pathname===location.pathname;",
    "if(next.href!==location.href)history.pushState(null,\"\",next.href);",
    "const nm=doc.querySelector(\"main\"),cm=document.querySelector(\"main\");",
    "const tag=loader(doc);",
    "const main=nm&&cm,old=main?cm:document.body;",
    "const a=document.activeElement;",
    "const move=old.contains(f)&&(!a||a===document.body||old.contains(a));",
    "const at=[...old.querySelectorAll(\"form\")].indexOf(f);",
    "let n=old;",
    "emit(old,\"weave:before-swap\");",
    "if(main){n=document.importNode(nm,true);cm.replaceWith(n);}",
    "else{",
    "for(const s of doc.body.querySelectorAll(\"script\"))s.remove();",
    "old.replaceChildren(...doc.body.childNodes);",
    "}",
    "emit(n,\"weave:after-swap\");",
    "if(move){",
    "let t=n.querySelector(\"[aria-invalid=true],[autofocus]\");",
    "if(!t&&same)t=n.querySelectorAll(\"form\")[at]?.querySelector(\"input:not([type=hidden]),textarea,select\");",
    "if(!t){t=n.querySelector(\"h1\")||n;t.setAttribute(\"tabindex\",\"-1\");}",
    "t.focus();",
    "}",
    "if(!loaded&&tag&&document.querySelector(\"weave-island\")){",
    "const s=document.createElement(\"script\");",
    "s.type=\"module\";",
    "s.textContent=tag.textContent;",
    "document.body.append(s);",
    "loaded=true;",
    "}",
    "}finally{",
    "busy=false;",
    "f.removeAttribute(\"aria-busy\");",
    "b&&b.removeAttribute(\"aria-disabled\");",
    "}",
    "});",
    "})();"
);

/// Whether rendered HTML contains an enhanceable `<form method="post">`.
///
/// Forms with `data-weave-reload` or another `enctype` than urlencoded or
/// multipart (such as `text/plain`) are not enhanced.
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
        && !["application/x-www-form-urlencoded", "multipart/form-data"].contains(&enctype)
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
    use super::{SCRIPT, has_post_form};

    /// ADR 0011 gives the reason for the limit.
    #[test]
    fn the_script_stays_small() {
        assert!(SCRIPT.len() <= 3584, "{} bytes", SCRIPT.len());
    }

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
    fn detects_multipart_post_forms() {
        assert!(has_post_form(
            "<form method=\"post\" enctype=\"multipart/form-data\"></form>"
        ));
        assert!(has_post_form(
            "<form method=post ENCTYPE=Multipart/Form-Data></form>"
        ));
    }

    #[test]
    fn skips_get_text_and_opt_out_forms() {
        assert!(!has_post_form("<form><input name=\"q\"></form>"));
        assert!(!has_post_form("<form method=\"get\"></form>"));
        assert!(!has_post_form(
            "<form method=\"post\" data-weave-reload></form>"
        ));
        assert!(!has_post_form(
            "<form method=\"post\" enctype=\"text/plain\"></form>"
        ));
        assert!(!has_post_form(
            "<form method=\"post\" enctype=\"multipart/form-data\" data-weave-reload></form>"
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
