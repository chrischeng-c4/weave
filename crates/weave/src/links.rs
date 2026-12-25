//! The script of a page with `<main data-weave-shell="name">`: links that
//! replace only `<main>`, and with `App::enhance_forms` the forms of such a page
//! (ADR 0031). It takes the place of the form script there.
//!
//! The text is the same on each marked page, so the policy has one hash for it.
//! The loader of the browser package is in an attribute of the `<script>`.
//!
//! What goes into the page comes from `fetch`. So the script takes only an
//! answer of its own origin, and it takes out of the region what a whole page
//! would not run.

use crate::document::adopt_css;

/// The start, which both texts have: the links, Back and Forward.
macro_rules! links {
    () => {
        concat!(
            "(()=>{",
            "if(window.__weaveForms)return;window.__weaveForms=1;",
            adopt_css!(),
            "const D=document,L=location,H=history,O=L.origin,",
            "idle=a=>!a||a===D.body,",
            "all=(e,s)=>e.querySelectorAll(s),",
            "B=\"aria-busy\",",
            "S=\"main[data-weave-shell-key]\",",
            "region=()=>D.querySelector(S),",
            "at=(e,a)=>e?.getAttribute(a),",
            // The frame and the key of the page. A swap replaces `<main>` and not
            // the shell, so they are read one time.
            "frame=()=>at(region(),\"data-weave-frame\"),",
            "F=frame(),",
            "key=e=>at(e,\"data-weave-shell-key\"),",
            "KEY=key(region()),",
            "framed=()=>F&&frame(),",
            "BASE=D.querySelector('meta[name=\"weave-base-path\"]')?.content||\"\",",
            "CODE=D.currentScript?.dataset.weaveLoader,",
            "bare=u=>u.split(\"#\")[0],",
            "uid=()=>Math.random().toString(36).slice(2),",
            "emit=(e,name)=>e.dispatchEvent(new Event(name,{bubbles:true})),",
            "fresh=()=>({s:uid(),r:uid()}),",
            "swapping=e=>emit(e,\"weave:before-swap\"),",
            "isSelf=t=>[\"\",\"_self\"].includes(t),",
            // This tab, by the `target` of a link or a form, or else by the one
            // of `<base>`.
            "tab=t=>isSelf((t??at(D.querySelector(\"base[target]\"),\"target\")??\"\").toLowerCase()),",
            "hd=(r,n)=>r.headers.get(n)||\"\",",
            "isHtml=r=>/text\\/html/i.test(hd(r,\"content-type\")),",
            // The field of the new region that asks for the focus.
            "wanted=e=>e.querySelector(\"[aria-invalid=true],[autofocus]\"),",
            "anchor=e=>e.composedPath().find(a=>a instanceof HTMLAnchorElement&&a.hasAttribute(\"href\"));",
            "if([...all(D,\"script[type=module]\")]",
            ".some(s=>s.textContent.startsWith(\"import init from \")))",
            "window.__weaveLoader=1;",
            // `cur` is the mark of the entry that is shown: `s` for its scroll
            // position, `r` for its region. `here` is the address of the content.
            "let old=H.state?.weave,",
            "cur=old||fresh(),",
            "here=L.href,",
            // The request of a click or of Back that is on its way.
            "wait,",
            // Counts the navigations to another region.
            "nav=0,",
            // The count when the post that is on its way was sent.
            "busy,",
            "manual,",
            // `whole` left this document for Back.
            "gone;",
            // A function of the window can be called without it.
            "const on=addEventListener,",
            "mark=u=>H.replaceState({...H.state,weave:cur},\"\",u),",
            "push=u=>H.pushState({weave:cur},\"\",u),",
            // The region and each element around it can scroll.
            "chain=e=>{const a=[];for(;e;e=e.parentElement)a.push(e);return a},",
            "save=()=>{try{sessionStorage.setItem(\"weave:\"+cur.s,",
            "JSON.stringify(chain(region()).map(e=>[e.scrollLeft,e.scrollTop])))}catch{}},",
            "saved=()=>{try{return JSON.parse(sessionStorage.getItem(\"weave:\"+cur.s))}catch{}},",
            "scroll=p=>chain(region()).forEach((e,i)=>",
            "e.scrollTo({left:p?.[i]?.[0]||0,top:p?.[i]?.[1]||0,behavior:\"instant\"})),",
            // The browser would scroll before the content is there.
            "still=()=>{H.scrollRestoration=\"manual\";manual=1};",
            "mark();",
            // An entry with a mark was here before, for example before a reload.
            "if(old){still();const p=saved();if(p)scroll(p);}",
            "on(\"pagehide\",()=>{save();if(manual)H.scrollRestoration=\"auto\"});",
            // A document that `whole` left can be shown again: see the form script.
            "on(\"pageshow\",e=>{if(gone&&e.persisted)L.reload();else if(manual)H.scrollRestoration=\"manual\"});",
            // A handler of `beforeunload` that objects, in each of its ways.
            "const ask=()=>{",
            "const e=D.createEvent(\"BeforeUnloadEvent\");",
            "e.initEvent(\"beforeunload\",0,1);",
            "dispatchEvent(e);",
            "return e.defaultPrevented||!!e.returnValue;",
            "},",
            // A request that is aborted does not count: no region came of it.
            "stop=()=>{if(wait){wait.c.abort();region()?.removeAttribute(B);nav=wait.n;wait=0}},",
            // The address of a Back that waits is not the one of the content.
            "end=()=>{if(wait?.back){stop();push(here)}},",
            // `replace` and `assign` load nothing for another fragment alone.
            "hop=(t,how)=>{L[how](t);if(t.includes(\"#\")&&bare(t)===bare(here))L.reload()},",
            // For Back, the entry gets a document of its own: see the form script.
            "whole=(t,back)=>{",
            "if(back){gone=1;const u=bare(t);H.replaceState(H.state,\"\",u+(u.includes(\"?\")?\"&\":\"?\"));L.replace(t)}",
            "else hop(t,\"assign\")",
            "},",
            // As a `<noscript>` the parser of the answer would read its content,
            // and an image there ends the head. In a `<template>` it does nothing.
            "parse=h=>new DOMParser().parseFromString(",
            "h.replace(/(\\x3cscript[\\s\\S]*?\\x3c\\/script>)|<(\\/?)noscript\\b/gi,",
            // The text of a script stays.
            "(m,s,e)=>s||\"<\"+e+\"template\"),\"text/html\"),",
            // Component styles, and the late parts of an answer that is taken.
            "fill=doc=>{",
            "for(const s of all(doc,\"style[data-weave-css]\"))",
            "css(s.dataset.weaveCss,s.textContent);",
            "for(const p of all(doc,\"weave-part\")){",
            "for(const[i,t]of Object.entries(JSON.parse(p.dataset.weaveCss||\"{}\")))css(i,t);",
            "const s=doc.querySelector(`[data-weave-id=\"${p.dataset.weaveId}\"]`);",
            "if(s){s.removeAttribute(\"data-weave-id\");s.removeAttribute(B);",
            "s.replaceChildren(...p.childNodes);}",
            "p.remove();",
            "}",
            "},",
            "metas=d=>[...d.head.querySelectorAll(",
            "'meta[name]:not([name^=\"weave-\"],[http-equiv]),meta[property]:not([http-equiv]),link[rel=canonical]')],",
            // The links of the shell, outside of the region and of the islands.
            "menu=d=>[...all(d,\"a[href]\")]",
            ".filter(a=>!a.closest(\"weave-island\")&&!a.closest(S)),",
            "head=doc=>{",
            "D.title=doc.title;",
            "let want=metas(doc);",
            "for(const o of metas(D)){",
            "const i=want.findIndex(w=>w.isEqualNode(o));",
            "if(i<0)o.remove();else want.splice(i,1);",
            "}",
            "for(const w of want)D.head.append(D.importNode(w,true));",
            "want=menu(doc);",
            "for(const a of menu(D)){",
            "const i=want.findIndex(w=>at(w,\"href\")===at(a,\"href\"));",
            "if(i<0)continue;",
            "const v=at(want.splice(i,1)[0],\"aria-current\");",
            "v==null?a.removeAttribute(\"aria-current\"):a.setAttribute(\"aria-current\",v);",
            "}",
            "},",
            "shown=e=>{",
            // Under strict style attributes the page can lack the rule for these.
            "for(const s of all(e,\"weave-suspense\"))s.style.display=\"contents\";",
            "emit(e,\"weave:after-swap\");",
            "},",
            "place=(from,to)=>{",
            // A script that would not run on a whole page.
            "for(const s of all(to,\"script\"))",
            "if(/^$|module|map|rules|script/i.test((at(s,\"type\")||\"\").trim()))",
            "s.remove();",
            "swapping(from);",
            "const e=D.importNode(to,true);",
            "from.replaceWith(e);",
            "shown(e);",
            "return e;",
            "},",
            // The first island of the page came with this answer.
            "boot=()=>{",
            "if(!window.__weaveLoader&&CODE&&D.querySelector(\"weave-island\")){",
            "D.body.append(Object.assign(D.createElement(\"script\"),{type:\"module\",textContent:CODE}));",
            "window.__weaveLoader=1;",
            "}",
            "},",
            "focus=t=>{",
            "if(!t.matches(\"a[href],button,input,select,textarea,[tabindex]\"))t.setAttribute(\"tabindex\",\"-1\");",
            "t.focus({preventScroll:true});",
            "},",
            // The element of the fragment of an address.
            "aim=u=>{",
            "let h=new URL(u).hash.slice(1);",
            "try{h=decodeURIComponent(h)}catch{}",
            "return h?D.getElementById(h)||D.getElementsByName(h)[0]:null;",
            "};",
            // Loads the region of `url`, for a click on `link` or for Back.
            "const go=async(url,back,link)=>{",
            // Also a whole load ends what was asked before.
            "stop();",
            "nav++;",
            "if(!framed())return whole(url,back);",
            "const c=new AbortController(),w=wait={c,back,n:nav-1},t=setTimeout(()=>c.abort(),60000);",
            "region().setAttribute(B,\"true\");",
            "let res,html,to=url;",
            "try{",
            "res=await fetch(url,{headers:{accept:\"text/html\"},signal:c.signal});",
            "if(new URL(res.url).origin===O){",
            // `fetch` does not show a fragment, so the one of the link stays.
            "if(res.redirected)to=res.url+new URL(url).hash;",
            // What a whole page would not show in the tab.
            "if(isHtml(res)&&!/^(?!inline)./i.test(hd(res,\"content-disposition\"))",
            "&&!/(^|[;,])\\s*sandbox/i.test(hd(res,\"content-security-policy\")))",
            "html=await res.text();",
            "}",
            "}catch{}finally{clearTimeout(t);}",
            // Another navigation took the place of this one.
            "if(wait!==w)return;",
            "wait=0;",
            "region().removeAttribute(B);",
            "const doc=html==null?null:parse(html),",
            "next=doc?.querySelector(S);",
            // The request of an answer that is not taken goes no further.
            "if(!next||at(next,\"data-weave-frame\")!==F)return c.abort(),whole(to,back);",
            "const a=D.activeElement,",
            "move=idle(a)||a===link||region().contains(a);",
            "if(back){cur=H.state?.weave||fresh();mark(to);}",
            "else{",
            "save();still();",
            // The link to the address that is shown adds no entry.
            "const same=to===L.href;",
            "cur={s:same?cur.s:uid(),r:uid()};",
            "same?mark():push(to);",
            "}",
            "here=L.href;",
            "head(doc);",
            "fill(doc);",
            "const e=place(region(),next);",
            "boot();",
            "const found=back?null:aim(to);",
            "if(move)focus(found||wanted(e)",
            "||e.querySelector(\"h1\")||e);",
            "if(back)scroll(saved());",
            "else{scroll();found?.scrollIntoView({behavior:\"instant\"});}",
            "};",
            // The browser leaves: the answer to a post is dropped, unless a
            // handler of the app objects. When in doubt, it is shown.
            "const leave=()=>{if(busy===nav&&!ask())nav++};",
            // Before the handlers of the app.
            "on(\"click\",e=>{",
            "if(anchor(e))end();",
            // An island can change the query.
            "if(!wait?.back)here=L.href;",
            "},true);",
            "on(\"submit\",end,true);",
            // After the handlers of the app.
            "on(\"click\",e=>{",
            "const a=anchor(e);",
            "if(!a||e.defaultPrevented||e.button||e.ctrlKey||e.metaKey||e.shiftKey||e.altKey)return;",

            // The request goes on: this tab stays.
            "if(a.isContentEditable||a.hasAttribute(\"download\")||!tab(at(a,\"target\")))return;",
            "const u=new URL(a.href);",
            "if(!/^https?:$/.test(u.protocol))return;",
            "if(u.href.includes(\"#\")&&bare(u.href)===bare(L.href))return;",
            // The browser loads the page, or asks the user first.
            "if(a.closest(\"[data-weave-reload]\")||u.origin!==O",
            "||!(u.pathname+\"/\").startsWith(BASE+\"/\")||!framed())",
            "return stop(),leave();",
            "if(ask())return stop();",
            "e.preventDefault();",
            "go(u.href,false,a);",
            "});",
            "on(\"popstate\",()=>{",
            "const t=L.href,m=H.state?.weave;",
            "save();",
            // A click on a fragment, or an entry of an island: nothing to load.
            "if(!m&&bare(t)===bare(here)){cur={s:uid(),r:cur.r};mark();here=t;return}",
            "stop();",
            "if(m&&m.r===cur.r){cur=m;here=t;const p=saved();if(p)scroll(p);return}",
            "if(ask()){",
            // The browser asks. The address and the content belong together when
            // the user stays.
            "push(here);",
            // Without a gesture the browser does not ask, and leaves.
            "gone=1;",
            // In a task of its own: in Firefox, a `replace` in the task of the
            // `pushState` adds an entry.
            "setTimeout(()=>hop(t,\"replace\"));",
            "return;",
            "}",
            "go(t,true);",
            "});",
        )
    };
}

/// The forms of a marked page (ADR 0031, decisions 21 and 22). The rest is as in
/// the form script (ADR 0011).
macro_rules! forms {
    () => {
        concat!(
            "D.addEventListener(\"submit\",async e=>{",
            "const f=e.target;",
            "if(!(f instanceof HTMLFormElement)||e.defaultPrevented)return;",
            "const b=e.submitter,",
            "own=n=>b?.getAttribute(\"form\"+n)??f.getAttribute(n)??\"\",",
            "self=isSelf(own(\"target\")),",
            "enc=own(\"enctype\").toLowerCase(),",
            "multi=enc===\"multipart/form-data\",",
            "url=new URL(own(\"action\")||L.href,L.href);",
            "if(own(\"method\").toLowerCase()!==\"post\"",
            "||f.hasAttribute(\"data-weave-reload\")||!self",
            "||enc&&!multi&&enc!==\"application/x-www-form-urlencoded\"",
            "||url.origin!==O){",
            // The browser loads the page in this tab.
            "if(tab(b?.getAttribute(\"formtarget\")??at(f,\"target\"))",
            "&&own(\"method\").toLowerCase()!==\"dialog\"){",
            "stop();",
            "if(/^https?:$/.test(url.protocol))leave();",
            "}",
            "return;",
            "}",
            "e.preventDefault();",
            "if(busy===nav||f.hasAttribute(B))return;",
            "stop();",
            // A later navigation to another region drops the answer.
            "const mine=busy=nav;",
            "const fail=s=>{",
            "f.setAttribute(\"data-weave-error\",s||\"network\");",
            "f.dispatchEvent(new CustomEvent(\"weave:error\",{bubbles:true,detail:{status:s}}));",
            "};",
            "try{",
            "const fd=new FormData(f,b),",
            "body=new URLSearchParams();",
            "if(!multi)for(const[k,v]of fd)body.append(k,typeof v===\"string\"?v:v.name);",
            "f.removeAttribute(\"data-weave-error\");",
            "f.setAttribute(B,\"true\");",
            "b?.setAttribute(\"aria-disabled\",\"true\");",
            "let res,html;",
            "const c=new AbortController(),t=setTimeout(()=>c.abort(),60000);",
            "try{",
            "res=await fetch(url,{",
            "method:\"POST\",",
            "headers:{accept:\"text/html\"},",
            "body:multi?fd:body,",
            "signal:c.signal",
            "});",
            "if(nav!==mine)return;",
            "if(!res.ok&&res.status!==422)",
            "return res.redirected?L.assign(res.url):fail(res.status);",
            "if(!isHtml(res))return L.assign(res.url||url);",
            "html=await res.text();",
            "}catch{return fail(0)}finally{clearTimeout(t);}",
            "if(nav!==mine)return;",
            "const next=res.redirected?new URL(res.url):url;",
            "if(next.origin!==O)return L.assign(next);",
            "const doc=parse(html),",
            "ns=doc.querySelector(S),",
            "nm=ns||doc.querySelector(\"main\");",
            // A redirect to another shell, for example after a login.
            "if(res.redirected&&key(ns)!==KEY)",
            "return L.assign(next);",
            "const same=next.pathname===L.pathname;",
            "save();",
            "const added=next.href!==L.href;",
            "if(added){still();cur=fresh();push(next);}",
            "else{cur={s:cur.s,r:uid()};mark();}",
            "here=L.href;",
            "const cm=region()||D.querySelector(\"main\"),",
            "main=nm&&cm,from=main?cm:D.body,",
            "a=D.activeElement,",
            "move=from.contains(f)&&(idle(a)||from.contains(a)),",
            "index=[...all(from,\"form\")].indexOf(f);",
            // An answer without a title is a fragment.
            "if(doc.title)head(doc);",
            "fill(doc);",
            "let e2=from;",
            "if(main)e2=place(cm,nm);",
            "else{",
            "swapping(from);",
            "for(const s of all(doc.body,\"script\"))s.remove();",
            "from.replaceChildren(...doc.body.childNodes);",
            "shown(from);",
            "}",
            "if(move){",
            "let to=wanted(e2);",
            "if(!to&&same)to=e2.querySelectorAll(\"form\")[index]",
            "?.querySelector(\"input:not([type=hidden]),textarea,select\");",
            "focus(to||e2.querySelector(\"h1\")||e2);",
            "}",
            "boot();",
            "}finally{",
            "if(busy===mine)busy=-1;",
            "f.removeAttribute(B);",
            "b?.removeAttribute(\"aria-disabled\");",
            "}",
            "});",
        )
    };
}

/// Without the enhanced forms: a form that the browser sends ends a request.
macro_rules! plain_forms {
    () => {
        concat!(
            "D.addEventListener(\"submit\",e=>{",
            "const own=n=>e.submitter?.getAttribute(\"form\"+n)??at(e.target,n);",
            "if(!e.defaultPrevented&&tab(own(\"target\"))",
            "&&own(\"method\")?.toLowerCase()!==\"dialog\")stop();",
            "});",
        )
    };
}

/// Links and enhanced forms.
const WITH_FORMS: &str = concat!(links!(), forms!(), "})();");

/// Links alone, with `App::enhance_forms(false)`.
const LINKS_ONLY: &str = concat!(links!(), plain_forms!(), "})();");

/// The script of a marked page.
pub(crate) fn script(forms: bool) -> &'static str {
    if forms { WITH_FORMS } else { LINKS_ONLY }
}
