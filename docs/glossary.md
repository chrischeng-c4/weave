# Glossary

| Word | Meaning |
|---|---|
| App | A crate that uses weave. It has the folders `src/routes` and `src/islands`. |
| Page | An `async fn page` in a route file. It runs on the server and returns a view. |
| Route file | A file below `src/routes`. Its path gives the URL pattern. |
| Layout | The function `layout` in a `_layout.rs` file. It wraps each page of its folder and of the folders below it. |
| Catch-all route | A route file `[...name].rs`. It takes the rest of the path. |
| Static file | A file in the `public` folder of an app. The server serves it from the root of the site. |
| Hashed name | The name of a static file with a hash of its content, for example `style.0123456789abcdef.css`. `asset` gives it. |
| Development mode | The mode that `weave dev` turns on. Each page gets the script that loads the page again after a build. |
| Component style | The CSS file of a component, read by `styles!`. A page sends it when it renders one of its classes. |
| Head | The component `Head`. Its children go into the `<head>` element of the document. |
| Site | The value `Site`: the public URL of a site and the settings that search engines see. |
| Metadata | The value `Metadata`: the title, the description and the links of one page. Weave writes them into the `<head>`. |
| Canonical URL | The one URL that stands for a content. A search engine lists it in place of the other URLs of the same content. |
| Sitemap | The file `/sitemap.xml`. It lists the URLs that a search engine should know. |
| View | The tree that a page or a component returns. The server renders it to HTML. |
| Component | A function with `#[component]`. It returns a view and runs only where its caller runs. |
| Island | A function with `#[island]`. The server renders it, and the browser runs it again to make it interactive. |
| Props | The arguments of a component or an island. Island props go to the browser as JSON. |
| Signal | A value that records its readers. A write runs the effects that read it. |
| Effect | A function that runs again when a signal it read changes. |
| Scope | The owner of signals and effects. When it is disposed, they are removed. |
| Mount | The step in the browser that builds the DOM nodes of an island and attaches its events. |
| Content security policy | A response header that says which scripts, styles and other files a browser may use for a page. Weave builds it from `Csp`. |
| Form action | The function `pub async fn action` in a route file. It answers the POST of a form to the URL of the page. |
| Redirect after post | The answer to a successful post is a redirect, so a reload of the next page does not post the form again. Weave sends 303. |
| Small backend | The axum routes below `/api/` that `App::api` adds to the program of the pages, with the rules of Weave. It is for small apps. |
| Origin check | The test that a post comes from the site itself. It uses the headers `Origin`, `Sec-Fetch-Site` and `Host`. |
| App state | A value that `App::state` stores. Every page function can read it with `PageRequest::state`. |
| Inline hash | The SHA-256 of the text of a script or a `<style>` in a page. The policy lists it, so the browser accepts that text and no other. |
| App Check token | A JSON Web Token that Firebase App Check gives to a browser that runs the real app. The browser sends it in the header `x-firebase-appcheck`, and `weave-firebase` checks it on the server. |
| Package folder | The folder that holds the `.wasm` file and its JavaScript loader. The server serves it below `/_weave/`. |
| Hash folder | The folder below the package folder whose name is the hash of its content. `weave build` puts the browser package there. |
| Manifest | The file `weave-manifest.json` in the package folder. It names the hash folder that the server uses. |
| Boundary | A `<Suspense>` in a view. It shows its fallback until its content is ready. |
| Fallback | The view that a boundary shows while its content loads. |
| Part | The HTML of one boundary that the server sends after the first part of the page. |
| Streaming | Sending the page before all its data is ready, and each part when it is. |
| Shell | All of a page that is around its marked `<main>`. `data-weave-shell` gives it a name. |
| Region | The marked `<main>` of a page: the part that a soft navigation replaces. |
| Frame | A hash of what must be the same in two pages before the region of one can go into the other: for example the attributes of `<html>`, the stylesheets, the session and the browser package. |
| Shell key | A hash of the name of the shell, the HMAC of the session and the attributes of `<html>` and `<body>` (and of the new session, when the response changes it): a part of the frame. |
| Event stream | A response of the type `text/event-stream` that stays open. The server sends events on it (server-sent events). |
| Event source | The value of `event_source`: the connection of an island to an event stream. |
| Signed cookie | A cookie whose value has a signature of the server and an expiry. The client can read the value, but cannot change it. |
| Session | A signed value in one cookie that says who the user is. Weave keeps no copy on the server. |
| Signing key | The secret of the server that makes and checks signatures. |
| Static export | Writing the pages of an app as files, so that a static file host can serve them without the server. |
| Static entry | A path that `StaticSite::entries` returns, for a page route with a parameter. |
| Output mark | The file `.weave-static` in a folder that `weave build --static` wrote. The CLI replaces only a folder that is empty or has it. |
