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
            "const D=document,L=location,H=history,",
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
            "isHtml=r=>(r.headers.get(\"content-type\")||\"\").toLowerCase().includes(\"text/html\"),",
            // The field of the new region that asks for the focus.
            "wanted=e=>e.querySelector(\"[aria-invalid=true],[autofocus]\"),",
            "anchor=e=>e.composedPath().find(a=>a instanceof HTMLAnchorElement&&a.hasAttribute(\"href\"));",
            "if([...D.querySelectorAll(\"script[type=module]\")]",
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
            "manual;",
            "const on=(type,run,first)=>addEventListener(type,run,first),",
            "mark=()=>H.replaceState({...H.state,weave:cur},\"\"),",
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
            "on(\"pageshow\",()=>{if(manual)H.scrollRestoration=\"manual\"});",
            // A handler of `beforeunload` that objects, in each of its ways.
            "const ask=()=>{",
            "const e=D.createEvent(\"BeforeUnloadEvent\");",
            "e.initEvent(\"beforeunload\",false,true);",
            "dispatchEvent(e);",
            "return e.defaultPrevented||!!e.returnValue;",
            "},",
            "stop=()=>{if(wait){wait.c.abort();region()?.removeAttribute(\"aria-busy\");wait=0}},",
            // The address of a Back that waits is not the one of the content.
            "end=()=>{if(wait?.back){stop();push(here)}},",
            // For Back, the entry gets a document of its own: see the form script.
            "whole=(t,back)=>{",
            "if(back){const u=bare(t);H.replaceState(H.state,\"\",u+(u.includes(\"?\")?\"&\":\"?\"));L.replace(t)}",
            "else L.assign(t)",
            "},",
            "parse=html=>new DOMParser().parseFromString(html,\"text/html\"),",
            // Component styles, and the late parts of an answer that is taken.
            "fill=doc=>{",
            "for(const s of doc.querySelectorAll(\"style[data-weave-css]\"))",
            "css(s.dataset.weaveCss,s.textContent);",
            "for(const p of doc.querySelectorAll(\"weave-part\")){",
            "for(const[i,t]of Object.entries(JSON.parse(p.dataset.weaveCss||\"{}\")))css(i,t);",
            "const s=doc.querySelector(`[data-weave-id=\"${p.dataset.weaveId}\"]`);",
            "if(s){s.removeAttribute(\"data-weave-id\");s.removeAttribute(\"aria-busy\");",
            "s.replaceChildren(...p.childNodes);}",
            "p.remove();",
            "}",
            "},",
            "metas=d=>[...d.head.querySelectorAll(",
            "'meta[name]:not([name^=\"weave-\"],[http-equiv]),meta[property]:not([http-equiv]),link[rel=canonical]')],",
            // The links of the shell, outside of the region and of the islands.
            "menu=d=>[...d.querySelectorAll(\"a[href]\")]",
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
            "for(const s of e.querySelectorAll(\"weave-suspense\"))s.style.display=\"contents\";",
            "emit(e,\"weave:after-swap\");",
            "},",
            "place=(from,to)=>{",
            // A script that would not run on a whole page, and the content of a
            // `<noscript>`, which the parser of the answer reads as elements.
            "for(const s of to.querySelectorAll(\"script,noscript\"))",
            "if(s.localName!==\"script\"",
            "||/^$|module|map|rules|script/i.test((at(s,\"type\")||\"\").trim()))",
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
            "if(!framed())return whole(url,back);",
            "stop();",
            "nav++;",
            "const c=new AbortController(),w=wait={c,back},t=setTimeout(()=>c.abort(),60000);",
            "region().setAttribute(\"aria-busy\",\"true\");",
            "let res,html;",
            "try{",
            "res=await fetch(url,{headers:{accept:\"text/html\"},signal:c.signal});",
            "if(new URL(res.url).origin===L.origin&&isHtml(res))",
            "html=await res.text();",
            "}catch{}finally{clearTimeout(t);}",
            // Another navigation took the place of this one.
            "if(wait!==w)return;",
            "wait=0;",
            "region().removeAttribute(\"aria-busy\");",
            "const to=res?.redirected?res.url:url,",
            "doc=html==null?null:parse(html),",
            "next=doc?.querySelector(S);",
            "if(!next||at(next,\"data-weave-frame\")!==F)return whole(to,back);",
            "const a=D.activeElement,",
            "move=!a||a===D.body||a===link||region().contains(a);",
            "if(back){cur=H.state?.weave||fresh();H.replaceState({...H.state,weave:cur},\"\",to);}",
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
            "const target=at(a,\"target\")??at(D.querySelector(\"base[target]\"),\"target\")??\"\";",
            // The request goes on: this tab stays.
            "if(a.hasAttribute(\"download\")||!isSelf(target.toLowerCase()))return;",
            "const u=new URL(a.href);",
            "if(!/^https?:$/.test(u.protocol))return;",
            "if(u.href.includes(\"#\")&&bare(u.href)===bare(L.href))return;",
            // The browser loads the page, or asks the user first.
            "if(a.closest(\"[data-weave-reload]\")||u.origin!==L.origin",
            "||!(u.pathname+\"/\").startsWith(BASE+\"/\")||!framed()||ask())",
            "return stop();",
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
            "if(framed()&&ask()){",
            // The browser asks. The address and the content belong together when
            // the user stays.
            "push(here);",
            "L.replace(t);",
            "if(bare(t)===bare(here))L.reload();",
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
            "let busy;",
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
            "||url.origin!==L.origin){",
            // The browser loads the page in this tab.
            "if(self&&own(\"method\").toLowerCase()!==\"dialog\")stop();",
            "return;",
            "}",
            "e.preventDefault();",
            "if(busy===nav||f.hasAttribute(\"aria-busy\"))return;",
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
            "f.setAttribute(\"aria-busy\",\"true\");",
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
            "if(next.origin!==L.origin)return L.assign(next);",
            "const doc=parse(html),",
            "nm=doc.querySelector(\"main\");",
            // A redirect to another shell, for example after a login.
            "if(res.redirected&&key(doc.querySelector(S))!==KEY)",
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
            "move=from.contains(f)&&(!a||a===D.body||from.contains(a)),",
            "index=[...from.querySelectorAll(\"form\")].indexOf(f);",
            "head(doc);",
            "fill(doc);",
            "let e2=from;",
            "if(main)e2=place(cm,nm);",
            "else{",
            "swapping(from);",
            "for(const s of doc.body.querySelectorAll(\"script,noscript\"))s.remove();",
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
            "f.removeAttribute(\"aria-busy\");",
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
            "const own=n=>e.submitter?.getAttribute(\"form\"+n)??e.target.getAttribute(n)??\"\";",
            "if(!e.defaultPrevented&&isSelf(own(\"target\"))",
            "&&own(\"method\").toLowerCase()!==\"dialog\")stop();",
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
