# ADR 0022: content hashes and caching for the files of `public/`

Status: accepted (2026-12-20, [issue 113](https://github.com/chrischeng-c4/weave/issues/113))

## Context

A file of `public/` has one name forever, so a browser must ask the server about it on each use, and after a deployment a cache can hold the old content. [ADR 0017](0017-hashed-browser-package.md) gave the browser package a hash folder, but refused hashes that a server makes itself: a file could change under a name that a browser keeps for a year.

## Decisions

### What an app writes

```rust
use weave::asset;

view! { <link rel="stylesheet" href=asset("/style.css")/> }   // /style.0123456789abcdef.css
```

1. **`asset(path)` gives a value for an attribute.** A layout can have only the page (see [ADR 0040](0040-layout-request.md) for layouts that take the request), so the server finds the URL while it writes the HTML, and adds the base path. `PageRequest::asset(path)` gives the same URL as a `String`, for a prop of an island or for JSON.
2. **It is explicit.** Weave does not rewrite a plain `href="/style.css"`.

### The URL

3. The hash is the first 16 hex digits of a SHA-256 of the content. It goes before the last extension: `/css/site.css` is `/css/site.<hash>.css`. A name without an extension is `/name.<hash>`. The folder stays the same, so a relative `url()` of a CSS file still works.
4. A `?` or a `#` and what follows stay at the end: `/icons.svg#menu`.
5. The path is a URL, as for `href`: `%20` in it is a space. The URL of the answer keeps the text of the app.

### The server

6. It makes the hash when a page needs it, and keeps it with the size and the modification time of the file, on Unix also with its inode and its change time (`ino`, `ctime`). When one of these changes, it makes the hash again. A file that is replaced or written under a running server gets another inode or change time, also when its size and its modification time stay. Other systems have only the size and the modification time: there, a file with other content and the same two values keeps the old hash in the pages until the server starts again. The answer for that old URL has `no-cache` (decision 9), but a browser that already holds the old content does not ask. On the multi-thread runtime of Tokio, reading the file for a page does not hold back the other tasks (`block_in_place`).
7. **A real file with exactly the requested name wins** and is sent as before. Otherwise the server takes the hash out and finds the plain file by the existing rules: no hidden file, no `..`.
8. **`immutable` only when the hash of the bytes that the answer is made from is the hash in the URL.** The server reads and hashes the file for each request with a hashed name. This answers the refusal of ADR 0017: the header depends on the bytes of each answer, not on a value from the start.
9. With another hash, for example from a page of the version before, the server sends the present file with `cache-control: no-cache`. An open page still has its styles after a deployment, and no cache keeps wrong content.
10. **The weak `etag` of a hashed name is made from the content,** not from the size and the modification time. A tag from the time can be the same for two contents, for example when a build tool sets one fixed time on all files. A 304 then could put `immutable` on the old content that a cache holds. With a tag from the content, a 304 follows the rule of decision 8. `if-none-match: *` never gets `immutable`.
11. Compression, `HEAD` and 304 work as for the plain name. A plain name gets no new header, and keeps its `etag`.

### When there is no hash

12. The path is not a file of `public/`, for example it does not exist, it is `/` or a folder, or the file cannot be read: the plain URL with the base path, and one message on standard error for each path, not for each request. The server remembers at most 1024 paths for this; after that it says nothing more. In a static export it is a problem that names the page.
13. An external URL, `//host`, a relative path, `#x` and `?x` stay as they are, as with `PageRequest::href`.
14. `App::dev`: the plain names, as for the browser package.
15. **In an island: the plain name with the base path,** on the server and in the browser. The browser does not know the hash, and the two must be equal. For the hashed URL, give the island a prop made with `PageRequest::asset`.

### Static export

16. Each file that a page asks for with `asset` is written under its hashed name too. That name is the one that the URL of the page decodes to, because a static host looks for that file. For `/a%2Ecss` it is `a.css.<hash>`, not `a.<hash>.css`. The plain name stays, because a `url()` in CSS or a link from outside can use it.
17. The hashed copy is made from bytes that are hashed again: when a file changes during the export, that is a problem, and nothing is written.

## Consequences

- A host of a static site can send `cache-control: public, max-age=31536000, immutable` for the hashed names. See [static hosts](../operations/README.md#static-hosts).
- A server of another build can get a request for a hash that it does not have. It sends its own file, with `no-cache`.
- A request for a hashed name reads and hashes the file each time. A browser asks for an immutable file one time, so this is rare. Put a cache in front of the server for large files that many clients ask for.
- `url()` and `@import` inside CSS files ask for the plain names, with `etag`.

## Not in this work

Rewriting `url()` and `@import` inside CSS files, `cache-control` for plain names, `last-modified`, minifying, subresource integrity and preload hints.
