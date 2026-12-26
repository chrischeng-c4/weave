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
            "idle=a=>!a||a==D.body,",
            "all=(e,s)=>[...e.querySelectorAll(s)],",
            // Short, because the text has a size limit.
            "Q=(e,s)=>e.querySelector(s),",
            "R=(e,a)=>e?.removeAttribute(a),",
            "A=(e,a,v=\"true\")=>e.setAttribute(a,v),",
            "B=\"aria-busy\",C=\"aria-current\",G=\"data-weave-frame\",",
            "S=\"main[data-weave-shell-key]\",",
            // The region.
            "rg=()=>Q(D,S),",
            "at=(e,a)=>e?.getAttribute(a),",
            // The frame and the key of the page. A swap replaces `<main>` and not
            // the shell, so they are read one time.
            "frame=()=>at(rg(),G),",
            "F=frame(),",
            "key=e=>at(e,\"data-weave-shell-key\"),",
            "KEY=key(rg()),",
            // The page has a frame, so it can swap.
            "fm=()=>F&&frame(),",
            "BASE=Q(D,'meta[name=\"weave-base-path\"]')?.content||\"\",",
            // Whether an address can be one of this app.
            "ours=u=>u.origin==O&&(u.pathname+\"/\").startsWith(BASE+\"/\"),",
            // Adds an element to the page.
            "mk=(t,o)=>D.body.appendChild(Object.assign(D.createElement(t),o)),",
            "CODE=D.currentScript?.dataset.weaveLoader,",
            "bare=u=>u.split(\"#\")[0],",
            "uid=()=>Math.random().toString(36).slice(2),",
            "emit=(e,n,d)=>e.dispatchEvent(new CustomEvent(n,{bubbles:1,detail:d})),",
            "fresh=()=>({s:uid(),r:uid()}),",
            "sw=e=>emit(e,\"weave:before-swap\"),",
            "me=t=>/^(_self)?$/.test(t),",
            "web=u=>/^https?:$/.test(u.protocol),",
            // This tab, by the `target` of a link or a form, or else by the one
            // of `<base>`.
            "tab=t=>me((t??at(Q(D,\"base[target]\"),\"target\")??\"\").toLowerCase()),",
            "hd=(r,n)=>r.headers.get(n)||\"\",",
            "ht=r=>/text\\/html/i.test(hd(r,\"content-type\")),",
            // The field of the new region that asks for the focus.
            "wt=e=>Q(e,\"[aria-invalid=true],[autofocus]\"),",
            // The link of a click.
            "an=e=>e.composedPath().find(a=>a instanceof HTMLAnchorElement&&a.hasAttribute(\"href\"));",
            "if(all(D,\"script[type=module]\")",
            ".some(s=>/^import init from /.test(s.textContent)))",
            "self.__weaveLoader=1;",
            // `cur` is the mark of the entry that is shown: `s` for its scroll
            // position, `r` for its region. `here` is the address of the content.
            "let old=H.state?.weave,",
            "cur=old||fresh(),",
            "here=L.href,",
            // The request of a click or of Back that is on its way.
            "wait,",
            // The answer that can still bring late parts.
            "late,",
            // Sets the position again after a late part. The user ends it.
            "fix,",
            // Counts the navigations to another region.
            "nav=0,",
            // The count when the post that is on its way was sent.
            "busy,",
            // `history.scrollRestoration` was set to `manual`.
            "mn,",
            // Back left this document with a page load: the timer that starts it,
            // or -1 when the browser can ask the user first.
            "out;",
            // A function of the window can be called without it.
            "const on=addEventListener,",
            "mark=u=>H.replaceState({...H.state,weave:cur},\"\",u),",
            "push=u=>H.pushState({weave:cur},\"\",u),",
            // The region and each element around it can scroll.
            "chain=e=>{const a=[];for(;e;e=e.parentElement)a.push(e);return a},",
            "save=()=>{try{sessionStorage.setItem(\"weave:\"+cur.s,",
            "JSON.stringify(chain(rg()).map(e=>[e.scrollLeft,e.scrollTop])))}catch{}},",
            "saved=()=>{try{return JSON.parse(sessionStorage.getItem(\"weave:\"+cur.s))}catch{}},",
            "scroll=p=>chain(rg()).forEach((e,i)=>",
            "e.scrollTo({left:p?.[i]?.[0]||0,top:p?.[i]?.[1]||0,behavior:\"instant\"})),",
            // The browser would scroll before the content is there.
            "st=_=>{H.scrollRestoration=\"manual\";mn=1};",
            "mark();",
            // An entry with a mark was here before, for example before a reload.
            "if(old){st();const p=saved();p&&scroll(p)}",
            "on(\"pagehide\",()=>{save();if(mn)H.scrollRestoration=\"auto\"});",
            // A document that Back left can be shown again, and Firefox can show a
            // kept document at an entry of another page: see the form script.
            "on(\"pageshow\",e=>{if(e.persisted&&(out||",
            "self.navigation&&self.navigation.currentEntry?.url!=L.href))L.reload();else mn&&st()});",
            // A handler of `beforeunload` that objects, in each of its ways.
            "const ask=()=>{",
            "const e=D.createEvent(\"BeforeUnloadEvent\");",
            "e.initEvent(\"beforeunload\",0,1);",
            "dispatchEvent(e);",
            "return e.defaultPrevented||e.returnValue",
            "},",
            // A request that is aborted does not count: no region came of it.
            "stop=()=>{if(wait){wait.c.abort();R(rg(),B);nav=wait.n;wait=0}},",
            // The address of a Back that waits is not the one of the content.
            "end=()=>{if(wait?.back){stop();push(here)}},",
            // `replace` and `assign` load nothing for another fragment alone.
            "hop=(t,how)=>{L[how](t);if(t.includes(\"#\")&&bare(t)==bare(here))L.reload()},",
            // For Back, the entry gets a document of its own: see the form script.
            "wh=(t,back)=>{",
            "if(back){const u=bare(t);H.replaceState(H.state,\"\",u+(/\\?/.test(u)?\"&\":\"?\"));out=setTimeout(_=>L.replace(t))}",
            "else hop(t,\"assign\")",
            "},",
            // As a `<noscript>` the parser of the answer would read its content,
            // and an image there ends the head. In a `<template>` it does nothing.
            "parse=h=>new DOMParser().parseFromString(",
            "h.replace(/(\\x3cscript[\\s\\S]*?\\x3c\\/script>)|<(\\/?)noscript\\b/gi,",
            // The text of a script stays.
            "(m,s,e)=>s||\"<\"+e+\"template\"),\"text/html\"),",
            // A node is complete when a node follows it: the parser closes an
            // element that the answer has only in part.
            "nx=n=>{while(n&&!n.nextSibling)n=n.parentNode;return n},",
            // A script that would not run on a whole page.
            "nr=e=>all(e,\"script\").map(s=>",
            "/^$|module|map|rules|script/i.test((at(s,\"type\")||\"\").trim())&&s.remove()),",
            // Under strict style attributes the page can lack the rule for these.
            "sh=e=>{",
            "all(e,\"weave-suspense\").map(s=>s.style.display=\"contents\");",
            "emit(e,\"weave:after-swap\")",
            "},",
            // Component styles, and the late parts of `doc`, into the boundaries of
            // `to`. `x`: the answer is complete. In `doc` itself nothing is shown:
            // a `style` attribute there would come with the region.
            "fill=(doc,to,x)=>{",
            "let n;",
            "all(doc,\"style[data-weave-css]\")",
            ".map(s=>(x||nx(s))&&css(s.dataset.weaveCss,s.textContent));",
            "for(const p of all(doc,\"weave-part\")){",
            "if(!x&&!nx(p))continue;",
            "Object.entries(JSON.parse(p.dataset.weaveCss||\"{}\")).map(a=>css(...a));",
            "const s=Q(to,`[data-weave-id=\"${p.dataset.weaveId}\"]`);",
            "if(s){n=1;nr(p);sw(s);R(s,\"data-weave-id\");R(s,B);",
            "s.replaceChildren(...p.childNodes);to==doc||sh(s)}",
            "p.remove()",
            "}",
            "return n",
            "},",
            "metas=d=>all(d.head,",
            "'meta[name]:not([name^=\"weave-\"],[http-equiv]),meta[property]:not([http-equiv]),link[rel=canonical]'),",
            // The links of the shell, outside of the region and of the islands.
            "menu=d=>all(d,\"a[href]\")",
            ".filter(a=>!a.closest(\"weave-island\")&&!a.closest(S)),",
            // The `aria-current` of the links of the shell. It is set again when the
            // answer is complete: a link after `<main>` can come in a later piece.
            "cu=doc=>{",
            "const want=menu(doc);",
            "for(const a of menu(D)){",
            "const i=want.findIndex(w=>at(w,\"href\")==at(a,\"href\"));",
            "if(i<0)continue;",
            "const v=at(want.splice(i,1)[0],C);",
            "v==null?R(a,C):A(a,C,v)",
            "}",
            "},",
            "head=doc=>{",
            "D.title=doc.title;",
            "const want=metas(doc);",
            "metas(D).map(o=>{",
            "const i=want.findIndex(w=>w.isEqualNode(o));",
            "i<0?o.remove():want.splice(i,1)",
            "});",
            "want.map(w=>D.head.append(D.importNode(w,1)));",
            "cu(doc)",
            "},",
            "place=(from,to)=>{",
            "nr(to);",
            "sw(from);",
            "const e=D.importNode(to,1);",
            "from.replaceWith(e);",
            "sh(e);",
            "return e",
            "},",
            // The first island of the page came with this answer.
            "boot=()=>{",
            "CODE&&Q(D,\"weave-island\")",
            "&&(self.__weaveLoader||=mk(\"script\",{type:\"module\",textContent:CODE}))",
            "},",
            "focus=t=>{",
            "if(!t.matches(\"a[href],button,input,select,textarea,[tabindex]\"))A(t,\"tabindex\",-1);",
            "t.focus({preventScroll:1})",
            "},",
            // The element of the fragment of an address.
            "aim=u=>{",
            "let h=new URL(u).hash.slice(1);",
            "try{h=decodeURIComponent(h)}catch{}",
            "return h?D.getElementById(h)||D.getElementsByName(h)[0]:null",
            "};",
            // Loads the region of `url`, for a click on `link` or for Back.
            "const go=async(url,back,link)=>{",
            // Also a whole load ends what was asked before.
            "stop();",
            "late?.abort();",
            "nav++;",
            "if(!fm())return wh(url,back);",
            "const c=late=new AbortController(),w=wait={c,back,n:nav-1},t=setTimeout(()=>c.abort(),6e4);",
            "A(rg(),B);",
            // `e` is the new region, when it is in the page.
            "let res,to=url,e;",
            // Takes what `doc` has of the answer. `x`: it is complete. False when
            // nothing of it can be taken.
            "const take=(doc,x)=>{",
            "if(e){",
            // Before `fill` takes the parts of the shell out of `doc`. Not when an
            // answer to a form took the place of the region.
            "x&&e.isConnected&&cu(doc);",
            "if(fill(doc,e,x)){boot();fix&&fix()}",
            "return 1",
            "}",
            "if(wait!=w)return;",
            "const next=Q(doc,S);",
            "if(!x&&!(next&&nx(next)))return 1;",
            "if(!next||at(next,G)!=F)return;",
            // The time limit is for the region, and not for the late parts.
            "wait=0;clearTimeout(t);",
            "R(rg(),B);",
            "const a=D.activeElement,",
            "move=idle(a)||a==link||rg().contains(a);",
            "if(back){cur=H.state?.weave||fresh();mark(to)}",
            "else{",
            "save();st();",
            // The link to the address that is shown adds no entry.
            "const same=to==L.href;",
            "cur={s:same?cur.s:uid(),r:uid()};",
            "same?mark():push(to)",
            "}",
            "here=L.href;",
            "head(doc);",
            "fill(doc,doc,x);",
            "e=place(rg(),next);",
            "boot();",
            // After Back the position is set again after each part. A fragment
            // that a part brings is scrolled to one time.
            "const p=back&&saved();",
            "let f;",
            "fix=back?p&&(()=>scroll(p))",
            ":()=>{if(f=aim(to)){f.scrollIntoView({behavior:\"instant\"});fix=0}};",
            "scroll(p);",
            "back||fix();",
            "if(move)focus(f||wt(e)",
            "||Q(e,\"h1\")||e);",
            "return 1",
            "};",
            "try{",
            "res=await fetch(url,{headers:{accept:\"text/html\"},signal:c.signal});",
            "if(new URL(res.url).origin==O){",
            // `fetch` does not show a fragment, so the one of the link stays.
            "if(res.redirected)to=res.url+new URL(url).hash;",
            // What a whole page would not show in the tab.
            "if(ht(res)&&!/^(?!inline)./i.test(hd(res,\"content-disposition\"))",
            "&&!/(^|[;,])\\s*sandbox/i.test(hd(res,\"content-security-policy\"))){",
            // While the page streams, each piece is read at once. A browser without
            // `body` gives all of it in one.
            "const r=res.body?.getReader(),d=new TextDecoder();",
            "for(let h=\"\",v={};!v.done;){",
            "v=r?await r.read():{done:1,value:await res.arrayBuffer()};",
            "h+=d.decode(v.value,{stream:!v.done});",
            "if((v.done||h.includes(\"data-weave-id\"))&&!take(parse(h),v.done))break",
            "}",
            "}",
            "}",
            "}catch{}",
            "clearTimeout(t);",
            // The region is in place, or another navigation took the place of this one.
            "if(wait!=w)return;",
            "wait=0;",
            "R(rg(),B);",
            // The request of an answer that is not taken goes no further.
            "c.abort(),wh(to,back)",
            "};",
            // The browser leaves: the answer to a post is dropped, unless a
            // handler of the app objects. When in doubt, it is shown.
            "const leave=()=>{if(busy==nav&&!ask())nav++};",
            // Before the handlers of the app.
            "on(\"click\",e=>{",
            // A click here: the user did not leave after all.
            "out=0;",
            "if(an(e))end();",
            // An island can change the query.
            "if(!wait?.back)here=L.href",
            "},1);",
            "on(\"submit\",end,1);",
            // After the handlers of the app.
            "on(\"click\",e=>{",
            "const a=an(e);",
            "if(!a||e.defaultPrevented||e.button||e.ctrlKey||e.metaKey||e.shiftKey||e.altKey)return;",

            // The request goes on: this tab stays.
            "if(a.isContentEditable||a.hasAttribute(\"download\")||!tab(at(a,\"target\")))return;",
            "const u=new URL(a.href);",
            "if(!web(u)||u.href.includes(\"#\")&&bare(u.href)==bare(L.href))return;",
            // The browser loads the page, or asks the user first.
            "if(a.closest(\"[data-weave-reload]\")||!ours(u)||!fm())",
            "return stop(),leave();",
            "if(ask())return stop();",
            "e.preventDefault();",
            "go(u.href,0,a)",
            "});",
            // The user moved: the position stays where it is.
            "[\"wheel\",\"keydown\",\"pointerdown\"].map(t=>on(t,()=>fix=0,1));",
            "on(\"popstate\",()=>{",
            // The page load of the last Back: see the form script. The own `stop`
            // hides the one of the window.
            "if(out>0){clearTimeout(out);self.InternalError&&self.stop()}",
            "out=fix=0;",
            "const t=L.href,m=H.state?.weave;",
            "save();",
            // A click on a fragment, or an entry of an island: nothing to load.
            "if(!m&&bare(t)==bare(here)){cur={s:uid(),r:cur.r};mark();here=t;return}",
            "stop();",
            "if(m&&m.r==cur.r){cur=m;here=t;const p=saved();p&&scroll(p);return}",
            "if(ask()){",
            // The browser asks. The address and the content belong together when
            // the user stays.
            "push(here);",
            // Without a gesture the browser does not ask, and leaves.
            "out=-1;",
            // In a task of its own: in Firefox, a `replace` in the task of the
            // `pushState` adds an entry.
            "setTimeout(hop,0,t,\"replace\");",
            "return",
            "}",
            "go(t,1)",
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
            "V=n=>at(b,\"form\"+n)??at(f,n)??\"\",",
            "m=V(\"method\").toLowerCase(),",
            "y=V(\"enctype\").toLowerCase(),",
            "N=y==\"multipart/form-data\",",
            "U=new URL(V(\"action\")||L,L);",
            "if(m!=\"post\"",
            "||f.hasAttribute(\"data-weave-reload\")||!me(V(\"target\"))",
            "||y&&!N&&y!=\"application/x-www-form-urlencoded\"",
            "||!ours(U)){",
            // The browser loads the page in this tab.
            "if(tab(at(b,\"formtarget\")??at(f,\"target\"))",
            "&&m!=\"dialog\"){",
            "stop();",
            "if(web(U))leave()",
            "}",
            "return",
            "}",
            "e.preventDefault();",
            "if(busy==nav||f.hasAttribute(B))return;",
            "stop();",
            // A later navigation to another region drops the answer.
            // `M` is the navigation of this post.
            "const M=busy=nav,E=\"data-weave-error\",X=\"aria-disabled\",er=s=>{",
            "A(f,E,s||\"network\");",
            "emit(f,\"weave:error\",{status:s})",
            "};",
            "try{",
            "let h,d,r,z=U;",
            "const F=new FormData(f,b),",
            "body=N?F:new URLSearchParams([...F].map(([k,v])=>[k,v.name??v])),",
            "c=new AbortController(),Z=()=>c.abort(),t=setTimeout(Z,6e4),",
            // Posts the form. The form script says why these headers, and
            // why `keepalive` and the second call.
            "K=self.InternalError,P=async(l,u=K&&!navigator.serviceWorker?.controller)=>{",
            "let p=fetch(z,{",
            "method:\"POST\",",
            "headers:{accept:\"text/html\",...l},",
            "referrerPolicy:\"same-origin\",",
            "body,",
            "signal:c.signal,",
            "keepalive:u",
            "}),n,i=9;",
            "u&&on(\"pagehide\",Z,c);",
            "for(p.catch(()=>n=u);i--;)await 0;",
            "return n?P(l,0):p",
            "},",
            "W=u=>L.assign(u);",
            "R(f,E);",
            "A(f,B);",
            "b&&A(b,X);",
            "try{",
            "h=await P({\"content-language\":\"x-weave\"});",
            "if(r=h.redirected)z=new URL(h.url);",
            // Another app refused the post: see the form script. When the user
            // is at another region now, the page stays, and the app gets the
            // post all the same.
            "if(z.origin==O&&hd(h,\"weave-refused\")){",
            "if(nav!=M)return await P();",
            "const g=mk(\"form\",{method:\"post\",action:z,enctype:y,target:\"_self\",onformdata(e){",
            "e.stopPropagation();[...F].map(a=>e.formData.append(...a))}});",
            "g.submit();g.remove();",
            "return await new Promise(r=>on(\"pageshow\",e=>e.persisted&&r(),setTimeout(r,6e4)))}",
            "if(nav!=M)return;",
            "if(!ours(z))return W(z);",
            "if(!h.ok&&h.status!=422)",
            "return r?W(z):er(h.status);",
            "if(!ht(h))return W(h.url||U);",
            "d=parse(await h.text())",
            "}catch{return er(0)}finally{clearTimeout(t);K&&c.abort()}",
            "if(nav!=M)return;",
            "const n=Q(d,S),",
            "j=n||Q(d,\"main\");",
            // A redirect to another shell, for example after a login.
            "if(r&&key(n)!=KEY)",
            "return W(z);",
            "const q=z.pathname==L.pathname;",
            "save();",
            "if(z!=L.href){st();cur=fresh();push(z)}",
            "else{cur={s:cur.s,r:uid()};mark()}",
            "here=L.href;",
            "const m=j&&(rg()||Q(D,\"main\")),o=m||D.body,",
            "a=D.activeElement,",
            "v=o.contains(f)&&(idle(a)||o.contains(a)),",
            "i=all(o,\"form\").indexOf(f);",
            // An answer without a title is a fragment.
            "if(d.title)head(d);",
            "fill(d,d,1);",
            "let x=o;",
            "if(m)x=place(m,j);",
            "else{",
            "sw(o);",
            "all(d.body,\"script\").map(s=>s.remove());",
            "o.replaceChildren(...d.body.childNodes);",
            "sh(o)",
            "}",
            "if(v)focus(wt(x)||q&&all(x,\"form\")[i]",
            "?.querySelector(\"input:not([type=hidden]),textarea,select\")",
            "||Q(x,\"h1\")||x);",
            "boot()",
            "}finally{",
            "if(busy==M)busy=-1;",
            "R(f,B);",
            "R(b,X)",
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
            "&&own(\"method\")?.toLowerCase()!=\"dialog\")stop();",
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
