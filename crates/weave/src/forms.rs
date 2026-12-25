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
//! After a swap the script moves the focus. Back and Forward to another path
//! or query load that page. A move inside the page loads nothing.
//! ADR 0011 gives the rules.
//!
//! The script fires `weave:before-swap` and `weave:after-swap` on the region
//! that it replaces, so that the islands there are unmounted and mounted. When
//! the answer brings the first island to the page, it also adds the loader
//! script of the answer.

use crate::document::adopt_css;

/// Inline JavaScript that progressively enhances POST forms without a full page load.
pub(crate) const SCRIPT: &str = concat!(
    "(()=>{",
    "if(window.__weaveForms)return;window.__weaveForms=1;",
    adopt_css!(),
    // `out` is the timer that starts the page load of Back, or -1 when that
    // load can be over. Either way the document was left.
    "let busy,here,out;",
    "const D=document,L=location,on=addEventListener,",
    // Short, because the text has a size limit.
    "all=(e,s)=>e.querySelectorAll(s),",
    "R=(e,a)=>e?.removeAttribute(a),",
    "A=(e,a,v)=>e.setAttribute(a,v),",
    "loader=d=>[...all(d,\"script[type=module]\")]",
    ".find(s=>s.textContent.startsWith(\"import init from \")),",
    "emit=(el,name)=>el.dispatchEvent(new Event(name,{bubbles:1})),",
    // Keeps the address of the content, without its fragment.
    "seen=()=>here=L.href.split(\"#\")[0];",
    "seen();",
    "if(loader(D))window.__weaveLoader=1;",
    // An island can change the query, so a click reads the address again.
    // The load of Back can be over, with no new page. It must not end what the
    // page does now.
    "on(\"click\",()=>{out&&=-1;seen()});",
    // A click on a link inside the page fires `popstate` too. Only another
    // path or query is another page. It gets a document of its own: after a
    // reload, a page without this script would not follow Forward. For that,
    // the entry needs another address before `replace`. It stays one of the
    // target, because the user can go on before the page is there.
    "on(\"popstate\",()=>{",
    "const t=L.href,u=t.split(\"#\")[0];",
    // The user moves again while the page of the last Back still loads. Only
    // Firefox goes on with that load, and only Firefox has `InternalError`. In
    // another browser, `stop` would end the event streams of the page.
    "if(out>0){clearTimeout(out);self.InternalError&&stop()}",
    "out=0;",
    "if(here!==u){",
    "history.replaceState(null,\"\",u+(u.includes(\"?\")?\"&\":\"?\"));",
    // In a task of its own: in the task of the `popstate`, Firefox can
    // add an entry and keep the one with the `?`.
    "out=setTimeout(()=>L.replace(t))",
    "}",
    "});",
    // Firefox can keep the document that is left and show it again, with no
    // `popstate`: then the content is not the one of the entry. It also keeps
    // one document for all entries that one document made. Then the address of
    // the entry is not the one of the document (ADR 0031, decision 15).
    "on(\"pageshow\",e=>e.persisted&&(out||",
    "self.navigation&&self.navigation.currentEntry?.url!==L.href)&&L.reload());",
    "D.addEventListener(\"submit\",async e=>{",
    "const f=e.target;",
    "if(!(f instanceof HTMLFormElement)||e.defaultPrevented)return;",
    // The attributes of the pressed button win, as they do for the browser.
    "const b=e.submitter,",
    "own=n=>b?.getAttribute(\"form\"+n)??f.getAttribute(n)??\"\";",
    "if(own(\"method\").toLowerCase()!==\"post\"",
    "||f.hasAttribute(\"data-weave-reload\")",
    "||![\"\",\"_self\"].includes(own(\"target\")))return;",
    "const enc=own(\"enctype\").toLowerCase(),",
    // The `enctype` alone says whether files are sent, as without JavaScript.
    "multi=enc===\"multipart/form-data\";",
    "if(enc&&!multi&&enc!==\"application/x-www-form-urlencoded\")return;",
    "const url=new URL(own(\"action\")||L.href,L.href);",
    "if(url.origin!==L.origin)return;",
    "e.preventDefault();",
    "if(busy)return;busy=1;",
    "const fail=s=>{",
    "A(f,\"data-weave-error\",s||\"network\");",
    "f.dispatchEvent(new CustomEvent(\"weave:error\",{bubbles:1,detail:{status:s}}));",
    "};",
    "try{",
    "const fd=new FormData(f,b),",
    "body=new URLSearchParams();",
    // As the browser: a urlencoded form sends the name of a file.
    "if(!multi)for(const[k,v]of fd)body.append(k,v.name??v);",
    "R(f,\"data-weave-error\");",
    "A(f,\"aria-busy\",\"true\");",
    "b&&A(b,\"aria-disabled\",\"true\");",
    "let res,html;",
    // A hanging connection would block every enhanced form of the page. The
    // limit covers the reading of the answer too.
    "const c=new AbortController(),t=setTimeout(()=>c.abort(),60000);",
    // Only the exchange with the server is in this `try`: an error of the
    // page after it must not look like a lost connection.
    "try{",
    "res=await fetch(url,{",
    "method:\"POST\",",
    "headers:{accept:\"text/html\"},",
    // The browser writes the `content-type` of both, with the boundary or
    // with `charset=UTF-8`.
    "body:multi?fd:body,",
    "signal:c.signal",
    "});",
    "if(!res.ok&&res.status!==422)",
    "return res.redirected?L.assign(res.url):fail(res.status);",
    "if(!/text\\/html/i.test(res.headers.get(\"content-type\")))return L.assign(res.url||url);",
    "html=await res.text();",
    "}catch{return fail(0)}finally{clearTimeout(t)}",
    "const doc=new DOMParser().parseFromString(html,\"text/html\");",
    "if(doc.title)D.title=doc.title;",
    // The address that a browser without JavaScript shows. It is set before
    // the swap, so that the islands and the new content see it.
    "const next=res.redirected?new URL(res.url):url;",
    "if(next.origin!==L.origin)return L.assign(next);",
    "const same=next.pathname===L.pathname;",
    "if(next.href!==L.href)history.pushState(null,\"\",next);",
    "seen();",
    // The loader of the answer, also when only a part has it.
    "const code=loader(doc)?.textContent",
    "||doc.querySelector(\"[data-weave-loader]\")?.dataset.weaveLoader;",
    // Scripts do not run in a parsed document, so the parts are put into
    // their places here (ADR 0018). A part without a place finds itself.
    // The head of the page stays, so the component styles of the answer are
    // added before the content changes (ADR 0023).
    "for(const s of all(doc,\"style[data-weave-css]\"))",
    "css(s.dataset.weaveCss,s.textContent);",
    "for(const p of all(doc,\"weave-part\")){",
    "for(const[i,t]of Object.entries(JSON.parse(p.dataset.weaveCss||\"{}\")))css(i,t);",
    "const s=doc.querySelector(`[data-weave-id=\"${p.dataset.weaveId}\"]`);",
    "R(s,\"data-weave-id\");",
    "s.ariaBusy=null;",
    "s.replaceChildren(...p.childNodes);",
    "p.remove()",
    "}",
    "const nm=doc.querySelector(\"main\"),cm=D.querySelector(\"main\"),",
    "main=nm&&cm,old=main?cm:D.body,",
    "a=D.activeElement,",
    "move=old.contains(f)&&(!a||a===D.body||old.contains(a)),",
    "at=[...all(old,\"form\")].indexOf(f);",
    "let n=old;",
    "emit(old,\"weave:before-swap\");",
    "if(main){n=D.importNode(nm,true);cm.replaceWith(n)}",
    "else{",
    "for(const s of all(doc.body,\"script\"))s.remove();",
    "old.replaceChildren(...doc.body.childNodes)",
    "}",
    // Under strict style attributes the page can lack the rule for these.
    "for(const s of all(n,\"weave-suspense\"))s.style.display=\"contents\";",
    "emit(n,\"weave:after-swap\");",
    "if(move){",
    "let t=n.querySelector(\"[aria-invalid=true],[autofocus]\");",
    "if(!t&&same)t=all(n,\"form\")[at]?.querySelector(\"input:not([type=hidden]),textarea,select\");",
    "if(!t){t=n.querySelector(\"h1\")||n;A(t,\"tabindex\",\"-1\")}",
    "t.focus()",
    "}",
    "if(!window.__weaveLoader&&code&&D.querySelector(\"weave-island\")){",
    "D.body.append(Object.assign(D.createElement(\"script\"),{type:\"module\",textContent:code}));",
    "window.__weaveLoader=1",
    "}",
    "}finally{",
    "busy=0;",
    "R(f,\"aria-busy\");",
    "R(b,\"aria-disabled\")",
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
        assert!(SCRIPT.len() <= 4096, "{} bytes", SCRIPT.len());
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
    fn finds_a_form_among_other_tags_and_text() {
        assert!(has_post_form("<p>é中<</p><FoRm MeThOd=PoSt>"));
        assert!(has_post_form("<<form method=post>"));
        assert!(has_post_form("<for<form method=post>"));
        assert!(!has_post_form("<p>form method=post</p><"));
        assert!(!has_post_form("<fo"));
        assert!(!has_post_form("<forḿ method=post>"));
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
