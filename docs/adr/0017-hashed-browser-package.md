# ADR 0017: a browser package with a content hash, made smaller by wasm-opt

Status: accepted (2026-12-19, [issue 33](https://github.com/chrischeng-c4/weave/issues/33))

## Context

The browser package had fixed names, `/_weave/<app>.js` and `/_weave/<app>_bg.wasm`. A browser had to ask the server about them on each visit, and after a deployment it could combine a JavaScript file of one build with a WebAssembly file of another. The WebAssembly file was as large as wasm-bindgen wrote it.

## Decisions

1. **`weave build` puts the package into one folder that has the hash in its name:** `<package folder>/<hash>/<app>.js`, `<hash>/<app>_bg.wasm` and the `snippets/` of wasm-bindgen. A folder, not `<app>.<hash>.js`: the three always belong together, and the relative imports of wasm-bindgen still work.
2. **The hash is the first 16 hex digits of a SHA-256** over the path and the bytes of every file of the folder, in the order of the paths, after `wasm-opt`. The same content gives the same hash.
3. **A manifest names the folder:** `<package folder>/weave-manifest.json`, with `version` (1), `package`, `hash` and, when there is one, `previous`. It is written last, after the server was built, with a rename. A build that fails or stops leaves the manifest and the folder of the old package as they were.
4. **A build keeps the folder of the manifest before it** (`previous`) and removes each other folder whose name is 16 hex digits. It also removes the plain files of an older Weave or of `weave dev` (`<app>.js`, `<app>_bg.wasm`, `snippets/`). It touches nothing else.
   **One build at a time writes into a package folder.** `weave build` holds a lock on `<package folder>/.weave-lock` from the staging folder until the package is published, and `weave dev` holds it while it removes the manifest and writes the files, not while its server runs. A second build says on standard error that it waits. The system releases the lock when the process ends, so a stopped build blocks nothing and the file can stay. Cargo's own lock is only taken inside this one, never around it.
5. **The server reads the manifest when `App::into_router` runs.** The content of the manifest goes into a script of the page, so the check is strict: at most 4 KiB, exactly those fields, `version` 1, `package` equal to the name of the app, hashes of 16 lower-case hex digits, and `<hash>/<app>.js` and `<hash>/<app>_bg.wasm` must be files. When a check fails, the server writes a fixed reason to the standard error stream and uses the plain names. It writes no text of the manifest to the log or to a page.
6. **Only the files of the folder that the manifest names get `cache-control: public, max-age=31536000, immutable`,** with status 200 and 304. They keep their weak `etag`. A 404 never gets the header. The folder of `previous` is served with the `etag` alone.
7. **`weave dev` uses the plain names, as before.** It removes the manifest before it builds, so no server can use the package of an older build in the development mode. `App::dev` does not read a manifest either. It does not run `wasm-opt`.
8. **`weave build --release` runs `wasm-opt -Oz`** after wasm-bindgen. `--wasm-opt auto|off|require`, `auto` at the start.
   - `auto`: when `wasm-opt` is not in `PATH`, or it fails, the build says so and uses the file that is not optimized.
   - `require`: both are errors, and nothing is published. `require` without `--release` is an error.
   - A build without `--release` does not run `wasm-opt`.
9. **The WebAssembly features are named one by one.** The command is `wasm-opt -Oz --mvp-features` with `--enable-bulk-memory`, `--enable-multivalue`, `--enable-mutable-globals`, `--enable-nontrapping-float-to-int`, `--enable-reference-types` and `--enable-sign-ext`. These are the features that Rust 1.99.1 turns on for `wasm32-unknown-unknown` (`rustc --print cfg --target wasm32-unknown-unknown`), so an optimized file needs no newer browser than a file that is not optimized. A newer toolchain with another default needs a change here. An app that turns on more features, for example SIMD, gets the file that is not optimized under `auto`.

## Consequences

- **A deployment copies the whole package folder,** with the manifest and the hash folders. See [the upgrade notes](../operations/README.md#upgrading-to-the-next-release).
- **A direct reference to `/_weave/<app>.js` no longer works** after `weave build`. See the same notes.
- **An open page when a new version is deployed.**
  - A page whose islands already run keeps them. Enhanced forms still work.
  - A page that has not loaded its files yet asks for the old folder. A server whose package folder has that folder (one build back, in the same target folder) sends it. A server from a clean build answers 404: the page stays as the server rendered it, and a reload fixes it.
  - With `Csp`, an open page that has no island yet, and gets its first one from the answer to an enhanced form after the deployment, blocks the new loader script: its policy has the hash of the old one. The HTML is there, the island does not react, and a reload fixes it. Weave does not reload the page by itself: a reload loses the error messages of the answer, a message that is shown once and what the user typed, which is worse than an island that waits.
  - A page that already runs the islands of the old version, and gets new markup from an answer of the new version, still handles it with the old WebAssembly until the page is loaded again.
  - While two versions serve at the same time, a page of one can ask the other for its files and get 404.
- **Do not build into the folder of a running server two times.** A build keeps only the folder of the manifest before it, so the second build removes the folder that the server uses, and its pages get 404 for the package. In production, deploy into a new folder, or start the server again after each build.
- **An app that runs wasm-bindgen itself changes nothing.** Without a manifest the names and the headers are as before. When such an app writes into a folder that `weave build` used, it has to remove `weave-manifest.json`.
- `wasm-opt` is not part of Weave. A machine or an image that builds a release installs [binaryen](https://github.com/WebAssembly/binaryen). CI pins version 133.

## Alternatives

- **A hash in each file name.** It needs a rewrite of the imports that wasm-bindgen writes.
- **A hash that the server computes at the start.** The files could then change under a name that the browser keeps for a year.
- **The `wasm-opt` crate.** It builds binaryen from C++ with the CLI, which makes the install slow and needs a C++ compiler.

Not in this work: hashes for the files of `public/`, preload hints, and splitting the WebAssembly file.
