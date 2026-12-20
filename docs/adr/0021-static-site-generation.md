# ADR 0021: static site generation

Status: accepted (2026-12-20, [issue 108](https://github.com/chrischeng-c4/weave/issues/108))

## Context

A site whose pages are the same for every visitor needs no server: a static file host can serve it. Weave renders pages only when a request comes.

## Decisions

### What an app writes

```rust
use weave::StaticSite;

app().static_site(
    StaticSite::new()
        .entries(posts)                        // async fn() -> Result<Vec<String>, E>: "/blog/first", ...
        .exclude(&["/search", "/admin/{id}"]), // a path, or the pattern of a route
)
```

```bash
weave build --release --static            # into <target>/weave/<app>/site
weave build --release --static --out dist
```

1. **The app writes the files itself,** because only it can run its page functions. `App::export(dir)` is the function. `weave::serve` calls it, and then returns, when `WEAVE_STATIC_DIR` is set. `weave build --static` builds as before and then runs the server binary with that variable. An app that does not use `weave::serve` calls `App::export` itself.
2. **Each page is a GET through the complete router** in the same process, without a socket, so layouts, middleware and metadata are the same as on the server. Streaming and compression are off, and the development mode is off. `App::timeout` applies to each page. At most 8 pages run at the same time.
3. **All problems are collected and reported together,** sorted by path. With one problem, nothing is written.

### Which pages

4. Each page route without a parameter, and each path of `entries`. A route with a parameter needs at least one entry or an `exclude`. An entry must match a page route with a parameter. An `exclude` is the pattern of a route or a path. One that matches nothing is an error, so a typing mistake is seen. The same entry twice is one page.
5. **A problem, unless excluded:** a route with an action; a status other than 200, so also a redirect and a page that fails or takes too long; a `set-cookie`; two sources for one file, also when only upper and lower case differ, because some file systems do not see it; a sitemap that needs more than one file.
6. **A warning on standard error:** the app has server functions or routes of `App::merge`, which a static host does not have; a page sets a response header that a file cannot keep.
7. **A `<Suspense>` that fails is a problem,** like a page with an error. The server shows its error view with the status 200. A file would keep that view until the next build.

### What a file keeps of the headers

8. `content-security-policy` becomes `<meta http-equiv="content-security-policy">`. It stands before each script and style. A `<meta charset>` of the document moves before it, to the start of the head, so it stays in the first 1024 bytes. `frame-ancestors`, `report-uri` and `sandbox` do not work in a `<meta>` and are removed. A report-only policy cannot be kept: a warning.
9. `x-robots-tag` of a page, or of `Site::indexable(false)`, becomes `<meta name="robots">`. A value for one crawler, `googlebot: noindex`, becomes `<meta name="googlebot">`. A value that is not text is a problem. A `noindex` is never lost without a message: a site that is not indexable also gets a warning for the files of `public/`, which cannot hold it.
10. A policy header that is not text is a problem, so a policy is never lost without a message.
11. **The charset.** The server says `charset=utf-8` in `content-type`. A document that declares no charset gets `<meta charset="utf-8">` as the first element of its head.
12. The other headers need the host. See [the operations](../operations/README.md#static-hosts).

### The files

13. `/` is `index.html`, and `/about` is `about/index.html`: this works on every file server. `StaticSite::html_files()` writes `about.html` for a host that serves it as `/about`.
14. `404.html` is the 404 page, in the layout of the app. Its `request.path()` is `/404.html`: the file does not know the address that a visitor asked for. A 404 page that fails is a problem.
15. `sitemap.xml` and `robots.txt` come from `App::site`. **The sitemap of an export lists only what the export writes.** `Sitemap::static_pages` leaves out the excluded pages. A URL of `Sitemap::entries` that is not written is left out, with a warning.
16. The files of `public/` have the rules of the server: no hidden files and no name with `\`. A symbolic link is followed. A link to a folder above it, which would repeat the files without an end, is a problem. The browser package is `_weave/<hash>/`, only the folder that the manifest names. A page that loads a package without a manifest is a problem. An empty `.nojekyll` is there because GitHub Pages otherwise leaves out `_weave`.
17. With `base_path` or `base_path_nested` the URLs in the files have the prefix, and the files are at the root of the output folder.
18. **A path is checked before it becomes a file name.** Refused: no `/` at the start, `.` and `..`, an empty part (so also a `/` at the end), a part that starts with `.`, `/` or `\`, a control character, `?` and `#`, also when they are percent-encoded. Also refused: a `%` without two hex digits, bytes that are not UTF-8 and a file name longer than 255 bytes. The file name is the decoded text.

### The output folder

19. `App::export` writes only into a folder that is empty or does not exist. It writes `.nojekyll` last. When writing fails, it removes only what it wrote.
20. The CLI gives it a staging folder beside the output folder and replaces the output with a rename when all is done. A failed build or export leaves the old output as it was.
21. **The mark lists what weave wrote.** `.weave-static` is JSON: `{"version":1,"files":[…]}`, the paths of the files, sorted. The same files give the same mark. The CLI only compares names with it. It never deletes a path because the mark names it.
22. **The CLI replaces an existing folder** when it is empty, or when it has a mark and holds nothing else than the listed files. A changed or missing file is no reason to refuse. It refuses, and names what it found: a file that is not listed, a folder that holds no listed file (for example `.git`), and a symbolic link. A `.DS_Store` file of macOS does not count. It also refuses a mark that it cannot read or that is larger than 16 MiB, a file and a symbolic link at the output, `public/` or a folder inside it, and the project root or a folder that holds it. The check runs before the build and again before the rename.
23. **A build that is stopped between the two renames** leaves the old output in its staging folder. The next build puts it back first. It removes a staging folder with an old output only when the output folder has a readable mark, so it never removes the only copy.
24. **When the binary does not start the export,** because `main` does not call `weave::serve`, the CLI stops its own child process after 60 seconds and says what to do. `WEAVE_STATIC_START_SECS` sets another limit, for a `main` that needs longer before `weave::serve`.
25. **When the binary does not end after the export,** the CLI stops its child process 30 seconds after the last file, and the build fails. The old output stays. `WEAVE_STATIC_END_SECS` sets another limit. The export itself has no limit besides `App::timeout`.

## Consequences

- A page is made once, at the build: without cookies, a query, a session or a signed-in user. Do not export a page that shows data of one user.
- `main` runs during the build, so the variables that it needs must be set there.
- Server functions, actions, event streams, sessions and middleware need a server. Middleware runs at the build.
- A tool that removes files from `target/` but keeps its folders, such as a cache action of CI, also removes the mark of the default output. The next build refuses that folder (decision 22). Give `--out` a folder outside `target/` there.
- `request.path()` and the other inputs of a page are those of a plain GET.

## Not in this work

ISR, only the pages that changed, redirects as files, configuration files of one host, a preview server.
