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
    // `O` is the timer that starts the page load of Back, or -1 when that
    // load can be over. Either way the document was left.
    // `W`: a form is on its way.
    // `K`: the browser is Firefox. Only Firefox has `InternalError`.
    "let W,H,O,D=document,L=location,on=addEventListener,K=self.InternalError,",
    // Short, because the text has a size limit.
    "all=(e,s)=>[...e.querySelectorAll(s)],",
    "Q=(e,s)=>e?.querySelector(s),",
    "R=(e,a)=>e?.removeAttribute(a),",
    "A=(e,a,v=!0)=>e.setAttribute(a,v),",
    "E=\"data-weave-error\",Y=\"aria-busy\",X=\"aria-disabled\",",
    // Adds an element to the page.
    "mk=(t,o)=>D.body.appendChild(Object.assign(D.createElement(t),o)),",
    // The base path that a document names. A page of an app at the root has none.
    "M=d=>Q(d,\"[name=weave-base-path]\")?.content,",
    "P=M(D)||\"\",",
    // Whether an address can be one of this app.
    "I=u=>u.origin==L.origin&&(u.pathname+\"/\").startsWith(P+\"/\"),",
    // Loads another page.
    "G=u=>L.assign(u),",
    // The script that loads the browser package.
    "S=d=>all(d,\"script[type=module]\")",
    ".find(s=>/^import init from /.test(s.textContent)),",
    // Fires an event.
    "T=(e,n,d)=>e.dispatchEvent(new CustomEvent(n,{bubbles:1,detail:d})),",
    // Keeps the address of the content, without its fragment.
    "V=()=>H=L.href.split(\"#\")[0];",
    "V();",
    "self.__weaveLoader||=S(D);",
    // An island can change the query, so a click reads the address again.
    // The load of Back can be over, with no new page. It must not end what the
    // page does now.
    "on(\"click\",()=>{O&&=-1;V()});",
    // A click on a link inside the page fires `popstate` too. Only another
    // path or query is another page. It gets a document of its own: after a
    // reload, a page without this script would not follow Forward. For that,
    // the entry needs another address before `replace`. It stays one of the
    // target, because the user can go on before the page is there.
    "on(\"popstate\",(e,t=L.href,u=t.split(\"#\")[0])=>{",
    // The user moves again while the page of the last Back still loads. Only
    // Firefox goes on with that load. In another browser, `stop` would end
    // the event streams of the page.
    "if(O>0){clearTimeout(O);K&&stop();O=0}",
    "if(H!=u){",
    "history.replaceState(null,\"\",u+(u.includes(\"?\")?\"&\":\"?\"));",
    // In a task of its own: in the task of the `popstate`, Firefox can
    // add an entry and keep the one with the `?`.
    "O=setTimeout(()=>L.replace(t))",
    "}",
    "});",
    // Firefox can keep the document that is left and show it again, with no
    // `popstate`: then the content is not the one of the entry. It also keeps
    // one document for all entries that one document made. Then the address of
    // the entry is not the one of the document (ADR 0031, decision 15).
    "on(\"pageshow\",(e,n=self.navigation)=>e.persisted&&(O||",
    "n&&n.currentEntry?.url!=L.href)&&L.reload());",
    "D.addEventListener(\"submit\",async e=>{",
    "const f=e.target;",
    "if(!f.elements||e.defaultPrevented)return;",
    // The attributes of the pressed button win, as they do for the browser.
    "const b=e.submitter,",
    "o=n=>b?.getAttribute(\"form\"+n)??f.getAttribute(n)??\"\",",
    "y=o(\"enctype\"),",
    "U=new URL(o(\"action\")||L,L);",
    "if(!/^post$/i.test(o(\"method\"))",
    "||f.hasAttribute(\"data-weave-reload\")",
    "||!/^(_self)?$/.test(o(\"target\"))",
    "||!/^(multipart\\/form-data|application\\/x-www-form-urlencoded|)$/i.test(y)",
    // Another app, which the browser loads.
    "||!I(U))return;",
    "e.preventDefault();",
    "if(W)return;W=1;",
    "const er=s=>{",
    "A(f,E,s||\"network\");",
    "T(f,\"weave:error\",{status:s})",
    "};",
    "try{",
    // `z` is the address that a browser without JavaScript shows.
    "let h,d,r,z=U,",
    "fd=new FormData(f,b),",
    // The `enctype` alone says whether files are sent, as without JavaScript.
    // A urlencoded form sends the name of a file, as the browser does.
    "body=/^m/i.test(y)?fd:new URLSearchParams([...fd].map(([k,v])=>[k,v.name??v])),",
    // A hanging connection would block every enhanced form of the page. The
    // limit covers the reading of the answer too.
    "c=new AbortController(),Z=()=>c.abort(),t=setTimeout(Z,6e4);",
    "R(f,E);",
    "A(f,Y);",
    "b&&A(b,X);",
    // Only the exchange with the server is in this `try`: an error of the
    // page after it must not look like a lost connection.
    "try{",
    "const s=keepalive=>fetch(U,{",
    "method:\"POST\",",
    // The second one says that the script understands a refusal. Its answer
    // depends on the address of the page. No header here may need a CORS
    // preflight: a redirect to another origin would then fail.
    "headers:{accept:\"text/html\",\"content-language\":\"x-weave\"},",
    "referrerPolicy:\"same-origin\",",
    // The browser writes the `content-type` of both, with the boundary or
    // with `charset=UTF-8`.
    "body,",
    "signal:c.signal,",
    "keepalive",
    "});",
    // Firefox ends a `fetch` that waits when a page load starts, also one that
    // keeps the page, but not one with `keepalive` (ADR 0011, decision 18).
    // A `keepalive` request goes past a service worker, so a page that one
    // controls sends as before.
    "let u=K&&!navigator.serviceWorker?.controller,p=s(u),n,i=9;",
    // A page that is left ends the post, as without `keepalive`.
    "u&&on(\"pagehide\",Z,c);",
    // A rejection that is there before any other task ran sent nothing, for
    // example over the quota of `keepalive`. Only then the post goes again. A
    // wrapper of `fetch` passes it on some microtasks later.
    "for(p.catch(()=>n=u);i--;)await 0;",
    "h=await(n?s():p);",
    "if(r=h.redirected)z=new URL(h.url);",
    // Another app refused the post, and nothing of it ran. The browser sends
    // the same fields. A `formdata` handler of the app in the bubble phase does
    // not hear of it, but one with `capture` on the window or the document
    // does. After a 307 the address can be outside of the base path, but never
    // of another origin.
    "if(z.origin==L.origin&&h.headers.get(\"weave-refused\")){",
    "const g=mk(\"form\",{method:\"post\",action:z,enctype:y,target:\"_self\",onformdata(e){",
    "e.stopPropagation();[...fd].map(a=>e.formData.append(...a))}});",
    "g.submit();g.remove();",
    // The form stays busy until the page is gone, or Back shows it again. A
    // page that ends to load has a `pageshow` too, which is not `persisted`. The
    // limit is for a post that leaves the page here, for example with 204.
    "return await new Promise(r=>on(\"pageshow\",e=>e.persisted&&r(),setTimeout(r,6e4)))}",
    "if(!I(z))return G(z);",
    "if(!h.ok&&h.status!=422)",
    "return r?G(z):er(h.status);",
    "if(!/text\\/html/i.test(h.headers.get(\"content-type\")))return G(h.url||U);",
    "d=new DOMParser().parseFromString(await h.text(),\"text/html\")",
    // The abort removes the `pagehide` listener of this post, which would
    // keep its fields and files.
    "}catch{return er(0)}finally{clearTimeout(t);K&&c.abort()}",
    // A redirect to an app inside of the base path. It can be asked again.
    "if(r&&(M(d)??P)!=P)return G(z);",
    "if(d.title)D.title=d.title;",
    // The address is set before the swap, so that the islands and the new
    // content see it.
    "const q=z.pathname==L.pathname,",
    // The loader of the answer, also when only a part has it.
    "k=S(d)?.textContent",
    "||Q(d,\"[data-weave-loader]\")?.dataset.weaveLoader;",
    "z!=L.href&&history.pushState(null,\"\",z);",
    "V();",
    // Scripts do not run in a parsed document, so the parts are put into
    // their places here (ADR 0018). A part without a place finds itself.
    // The head of the page stays, so the component styles of the answer are
    // added before the content changes (ADR 0023).
    "all(d,\"style[data-weave-css]\").map(s=>css(s.dataset.weaveCss,s.textContent));",
    "all(d,\"weave-part\").map(p=>{",
    "Object.entries(JSON.parse(p.dataset.weaveCss||\"{}\")).map(a=>css(...a));",
    "const s=Q(d,`[data-weave-id=\"${p.dataset.weaveId}\"]`);",
    "R(s,\"data-weave-id\");",
    "R(s,Y);",
    "s.replaceChildren(...p.childNodes);",
    "p.remove()",
    "});",
    "const j=Q(d,\"main\"),m=j&&Q(D,\"main\"),o=m||D.body,",
    "a=D.activeElement,",
    "v=o.contains(f)&&(!a||a==D.body||o.contains(a)),",
    "x=all(o,\"form\").indexOf(f);",
    "let n=o;",
    "T(o,\"weave:before-swap\");",
    "if(m)m.replaceWith(n=D.importNode(j,1));",
    "else{",
    "all(d.body,\"script\").map(s=>s.remove());",
    "o.replaceChildren(...d.body.childNodes)",
    "}",
    // Under strict style attributes the page can lack the rule for these.
    "all(n,\"weave-suspense\").map(s=>s.style.display=\"contents\");",
    "T(n,\"weave:after-swap\");",
    "if(v){",
    "let t=Q(n,\"[aria-invalid=true],[autofocus]\")",
    "||q&&Q(all(n,\"form\")[x],\"input:not([type=hidden]),textarea,select\");",
    "t||A(t=Q(n,\"h1\")||n,\"tabindex\",-1);",
    "t.focus()",
    "}",
    "k&&Q(D,\"weave-island\")",
    "&&(self.__weaveLoader||=mk(\"script\",{type:\"module\",textContent:k}))",
    "}finally{",
    "W=0;",
    "R(f,Y);",
    "R(b,X)",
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
