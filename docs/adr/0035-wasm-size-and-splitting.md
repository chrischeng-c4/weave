# ADR 0035: the size of the WebAssembly file, and when to split it

Status: accepted (2026-12-25, [issue 172](https://github.com/chrischeng-c4/weave/issues/172), epic [168](https://github.com/chrischeng-c4/weave/issues/168))

## Context

`weave build` puts all islands of an app into one `<app>_bg.wasm`. A page with one island downloads the code of all of them. The concern of issue 172 is an app with 50 to 100 screens.

`/console` of `surface-showcase` has 371,591 bytes of WebAssembly in CI, and its Lighthouse limit is 375,808 bytes ([ADR 0027](0027-lighthouse-check.md), [ADR 0032](0032-signals-in-surface-components.md)). The limit does not go up. It is a limit of this example only, not of an app.

## Decision

1. **Weave does not split the WebAssembly file now.**
2. **First, make the one file smaller.** The measurements below show savings that need no split: a size profile for the browser build (-28%, [issue 224](https://github.com/chrischeng-c4/weave/issues/224)), and the icon table of Surface (about -40 KB on `/console`), by a request to Surface.
3. **Weave looks at splitting again when a real app has a browser file over 300 KB with Brotli** (level 11 since [ADR 0039](0039-brotli-files-at-build.md), which is what a browser downloads from a release build; earlier, level 6 from [ADR 0036](0036-compress-static-files-once.md), measured after the size profile). The limit is 300,000 bytes, and a file of exactly 300,000 bytes is not over it. The limit does not change: it is of the size that the browser downloads. `weave build --release` prints the raw size and the Brotli level 11 size of the WebAssembly file, and warns above the limit, so that an app sees it ([issue 225](https://github.com/chrischeng-c4/weave/issues/225), [ADR 0039](0039-brotli-files-at-build.md)). The numbers in the measurements below are at Brotli level 4.
4. **The design to try then is one core file and lazy chunks that share one memory.** It is the only design of the four that keeps `shared_signal` and also helps an app that is one large island.
5. **Until then, the boundary for a very large app is more than one Weave app,** each on its own `base_path`. It needs no new code in the framework.

## Measurements

### Method

Measured on 2026-12-25 on an Apple silicon Mac, commit 41c69bd, Rust 1.99.1, wasm-bindgen 0.2.130, binaryen 133. The scripts are in a comment of [pull request 221](https://github.com/chrischeng-c4/weave/pull/221).

- Each build is the browser half of `weave build --release`: `cargo build --release --lib --target wasm32-unknown-unknown --no-default-features --features hydrate`, then `wasm-bindgen --target web --no-typescript`, then `wasm-opt -Oz` with the feature flags of `crates/weave-cli/src/optimize.rs`.
- Another profile is set with environment variables, for example `CARGO_PROFILE_RELEASE_OPT_LEVEL=z`, so no file changes.
- **Raw** is the size of the file. **gzip** is `gzip -6`, and **Brotli** is `brotli -q 4`. These are the levels of the compression of `tower-http`, which the server of Weave uses. The server uses other encoders, so its bytes can differ a little. Since [ADR 0036](0036-compress-static-files-once.md), the server uses level 6 for static files; the numbers here are of level 4.
- The groups of functions come from the name section (`wasm-opt -g`), without the crate hashes. The first group that fits takes a function: the app, Surface, `serde`, `weave`, `wasm-bindgen`, `fmt` and panic, the allocator, then the rest. So a generic function counts for the app when its name has a type of the app.
- The local file of `surface-showcase` has 370,314 bytes. CI reported 371,591 for the same page ([ADR 0032](0032-signals-in-surface-components.md)). The cause of the difference of 1,277 bytes was not looked for.

### What is in the file today

`surface-showcase`, three islands: 370,314 bytes, 145,507 with gzip, 137,797 with Brotli.

| Part | Bytes | Share of the file |
|---|---|---|
| Code: `weave`, `weave-view`, `weave-reactive`, `weave-async` | 118,454 | 32% |
| Data: strings and tables | 81,838 | 22% |
| Code: the islands and code made for their types | 54,446 | 15% |
| Code: `serde`, `serde_json` | 25,148 | 7% |
| Code: Surface components and the bridge | 24,869 | 7% |
| Code: `fmt` and panic, outside of the groups above | 24,359 | 7% |
| Code: `std`, `core`, `alloc` | 16,675 | 5% |
| Code: the allocator | 8,522 | 2% |
| Code: `wasm-bindgen`, `web-sys`, `js-sys` | 8,275 | 2% |
| All other sections | 7,728 | 2% |

Two things stand out:

- **About 40 KB of the data are SVG paths of Material icons** (27,401 and 12,514 bytes), for all symbols. `IconSource::path` of `surface-material-html` looks the path up with a value that is known only when it runs, so the compiler keeps the whole table. Without these bytes, the file is 9.6 KB smaller with Brotli.
- **One function, `<f64 as Display>::fmt`, has 14,060 bytes.** The likely user is the error text of `serde` for a number of the wrong type. This is an inference: the call graph was not traced to the end.

### How it grows

Throwaway apps with 1, 10 and 50 islands, not in the repository, all built in one workspace. Each island has its own props type.

- **Similar:** a `div` with a `span` and a button that counts.
- **Screen:** a list screen of its own: a row type with 4 to 6 fields, a search field, two buttons, a `<Show>` and a keyed `<For>` table.
- **Surface:** a `text_field` and a `button` of `weave-surface` with a live value and a live flag. The screens are alike.

The size profile is `opt-level="z"`, `lto="fat"`, `codegen-units=1`. The measured builds also set `panic="abort"`, which changes nothing: this target already aborts.

| App | Islands | Today: raw | gzip | Brotli | Size profile: raw | gzip | Brotli |
|---|---|---|---|---|---|---|---|
| Similar | 1 | 222,447 | 96,571 | 92,552 | 160,149 | 73,175 | 72,009 |
| Similar | 10 | 224,370 | 97,110 | 93,019 | 162,209 | 73,549 | 72,241 |
| Similar | 50 | 236,943 | 101,075 | 96,118 | 170,515 | 75,891 | 74,169 |
| Screen | 1 | 249,120 | 107,118 | 101,308 | 178,900 | 80,501 | 78,835 |
| Screen | 10 | 437,791 | 140,967 | 128,841 | 275,665 | 103,002 | 97,966 |
| Screen | 50 | 1,242,359 | 273,134 | 223,372 | 671,280 | 181,836 | 161,880 |
| Surface | 1 | 311,685 | 124,891 | 119,000 | 230,800 | 96,654 | 94,614 |
| Surface | 10 | 320,436 | 128,191 | 121,451 | 234,254 | 97,863 | 95,751 |
| Surface | 50 | 334,781 | 133,073 | 125,049 | 249,595 | 101,977 | 98,932 |

The cost of one more island, from the rows above:

| | Raw, today | Raw, size profile | Brotli, size profile |
|---|---|---|---|
| Like one that is there (Similar) | 0.2 to 0.3 KB | about 0.2 KB | about 0.05 KB |
| The same Surface components again (Surface) | 0.4 to 1.0 KB | about 0.4 KB | about 0.1 KB |
| A screen of its own (Screen) | 20 KB | 10 KB | 1.6 KB |
| The first `text_field` and `button` of Surface (one time) | 89 KB | 71 KB | 23 KB |

- **The base is large and an island is small.** One island already costs 160 to 230 KB.
- **The cost of a screen is code made for its types.** In the Screen app with 50 islands and the size profile, 68% of the code is in functions that name a type of the app. The largest is the reader of a `Vec` in the props: about 2.4 KB for each row type, 120 KB in all. Screens that share a row type share this function.
- **The compressed numbers of a screen are too low for real screens.** The 50 screens are made by one generator, so they compress far better than code that people write. With the size profile, the file of `surface-showcase` compresses to 41% with Brotli, the added screens to 17%.

### A dependency costs more than many screens

Each app here has two islands: the similar one, and one that reads a text and gives it to a crate. The numbers are the size profile, less the app with one similar island. So they also count the second island, which is small.

| Crate, features and what the island calls | Raw | gzip | Brotli |
|---|---|---|---|
| `regex` 1, default features: compile and search | 791 KB | 279 KB | 249 KB |
| `toml` 0.8, default features: read a table and write it | 194 KB | 84 KB | 82 KB |
| `pulldown-cmark` 0.13, `html`: Markdown to HTML | 170 KB | 74 KB | 71 KB |
| `url` 2, default features: parse and join | 169 KB | 72 KB | 73 KB |
| `chrono` 0.4, `alloc`: parse and format a date | 30 KB | 11 KB | 11 KB |
| `rust_decimal` 1, no default features: parse and multiply | 19 KB | 7 KB | 7 KB |
| `semver` 1, default features: parse and print | 9 KB | 3 KB | 3 KB |

In raw bytes, one `regex` is as much as about 80 screens.

## Is a split needed?

**Not for an app of today, and probably not up to about 50 screens. Near 100 screens it can be.**

The numbers for 100 screens are **estimates**: a straight line from the Screen app, without Surface and without dependencies.

| 100 screens | Raw | Brotli |
|---|---|---|
| Today | about 2.2 MB | about 340 KB |
| Size profile, screens that compress like the generated ones | about 1.2 MB | about 240 KB |
| Size profile, screens that compress like the showcase (41%) | about 1.2 MB | about 480 KB |

Surface adds 71 KB raw for the first field and button, and more for each further family of components. A real screen can be larger than a generated one: in the showcase, the functions of the console island alone have about 39 KB today.

With the last row, 50 screens are near the number of the decision (about 280 to 300 KB) and 100 screens pass it. The file has a hash in its URL, so a browser gets it one time for each deployment ([ADR 0017](0017-hashed-browser-package.md)). **The time to compile and start it was not measured,** on no phone and in no browser. The number of the decision is about the download: 300 KB take 1.5 seconds at 1.6 Mbit/s.

No app of this repository has more than a few islands.

## Savings without a split

| Change | Raw on `/console` | Brotli | State | Risk | Issue |
|---|---|---|---|---|---|
| `opt-level="z"` alone | -91,830 (-25%) | -24,987 | measured | Speed | [#224](https://github.com/chrischeng-c4/weave/issues/224) |
| `lto` and `codegen-units=1` alone | -29,953 (-8%) | -7,168 | measured | Build time | [#224](https://github.com/chrischeng-c4/weave/issues/224) |
| Size profile: both | -103,621 (-28%) | -28,260 | measured | Speed; browser tests not run | [#224](https://github.com/chrischeng-c4/weave/issues/224) |
| The same with `opt-level="s"` | -85,308 (-23%) | -24,092 | measured | Less speed risk than `"z"`; measured in issue 224 | [#224](https://github.com/chrischeng-c4/weave/issues/224) |
| Icon table of Surface | about -39,000 | about -9,000 | measured size of the table; the fix is not written | A change in the Surface API | a request to Surface |
| `-Cpanic=immediate-abort`, on top of the size profile | -28,683 | -9,225 | measured with a nightly compiler of 2026-07-24 | Nightly and `-Zbuild-std`; no panic messages | none: Weave builds with stable Rust |
| Fewer or smaller dependencies | see the table above | | measured for seven crates | The app loses the crate | [#226](https://github.com/chrischeng-c4/weave/issues/226) (guide) |
| Work on the server with `#[server]` | the size of the code that moves | | not measured | A request for each use | [#226](https://github.com/chrischeng-c4/weave/issues/226) (guide) |
| Shared row types in the props | about 2.4 KB for each type that goes | not measured | estimate | None; a rule for apps | [#226](https://github.com/chrischeng-c4/weave/issues/226) (guide) |
| `wasm-opt --converge`, on top of the size profile | -242 | -188 | measured | None; not worth it | none: too small |

- At the time of this measurement, the repository set no release profile and `weave build` passed none. So a Weave app had the defaults of Cargo: `opt-level=3`, no full LTO, 16 code units.
- The size profile is for the browser build only. `weave build` runs the build for the browser and the build for the server as two commands, so the server can keep its speed.
- `immediate-abort` stays unstable ([tracking issue](https://github.com/rust-lang/rust/issues/147286)). It was built with `-Zbuild-std=std,panic_abort` and `RUSTFLAGS="-Zunstable-options -Cpanic=immediate-abort"`, and the nightly compiler itself can explain a part of the number.
- **Build time:** a clean build of the 17 generated apps with their dependencies took 31 seconds today and 30 seconds with the size profile. One run each, on a shared machine. The build time of a large real app was not measured.
- What `opt-level="z"` does to the speed of an island was not measured here. [Issue 224](#the-size-settings-of-weave-build---release-issue-224) measured it.

## The size settings of `weave build --release` (issue 224)

Built after the decision above ([issue 224](https://github.com/chrischeng-c4/weave/issues/224)). The numbers of the measurement are in the issue, and the tool is in [pull request 233](https://github.com/chrischeng-c4/weave/pull/233).

**A correction to the measurements above.** Cargo does not run LTO for a library that also builds an `rlib`, and it says nothing. An app of Weave has `crate-type = ["cdylib", "rlib"]`, so no build above ran LTO: the "size profile", the row "`lto` and `codegen-units=1` alone" (its savings come from `codegen-units=1`) and the build times. `weave build` therefore builds the browser half with `cargo rustc --lib --crate-type cdylib`.

### The settings

A release build of the browser half, and only that build, gets these keys of the release profile:

| Key | Value |
|---|---|
| `opt-level` | `"s"` |
| `lto` | `"fat"` |
| `codegen-units` | `1` |

- `"s"` and not `"z"`: in headless Chromium, the script time to update a list of 1,000 rows was 24% more with `"z"` than with the defaults of Cargo, over the limit of 20% of the issue. With a forced layout it was 6% to 7% more. In Firefox the noise was larger than the difference. With `"s"` and LTO the update was 14% faster.
- The server build and `weave dev` get no setting.

### A setting of the app wins

`weave build` sets a key only when nothing sets it. It looks where Cargo looks:

1. The variables `CARGO_PROFILE_RELEASE_OPT_LEVEL`, `CARGO_PROFILE_RELEASE_LTO` and `CARGO_PROFILE_RELEASE_CODEGEN_UNITS`.
2. `[profile.release]` of the files `.cargo/config.toml` (or `.cargo/config`) in the current folder and its parents, then in `CARGO_HOME`, with the files that they `include`.
3. `[profile.release]` of the `Cargo.toml` of the workspace. Cargo ignores a profile in a member, and so does Weave.

So an app turns the small build off with the defaults of Cargo in the `Cargo.toml` of its workspace:

```toml
[profile.release]
opt-level = 3
lto = false
codegen-units = 16
```

With `lto = false` or `"off"`, the browser half is built with `cargo build`, as before.

### When LTO is left out

With `-C embed-bitcode=no` or `-C prefer-dynamic` in the rustflags, LTO makes the build fail. `weave build` looks for both in the variables whose name ends with `RUSTFLAGS` and in the `rustflags` of the config files. When it finds one, it builds with `cargo build`, adds no `lto` and says so.

### What is not supported

- A setting from `cargo --config`: `weave build` has no such option.
- A custom profile. `weave build` uses `release`.
- Settings of one package, such as `[profile.release.package.<name>]`, still win over the value for all packages, because Cargo does that. They do not stop `weave build` from setting the value for the other packages.
- LTO fails when two dependencies export the same `#[no_mangle]` name. Set `lto = false`.
- A build script that reads `OPT_LEVEL` as a number fails with `"s"`. Set `opt-level = 3`.
- A build script that runs Cargo itself gives that run the variables that `weave build` added.
- A library that has only `crate-type = ["rlib"]` now builds a browser file too.

## The designs

### A. A package for each route or island group

Each group is its own `wasm-bindgen` module, with its own memory.

### B. A package for each island

A with one island in each group. A page with three islands downloads and starts three copies of the base of 160 to 230 KB. **Rejected.**

### C. One core and lazy chunks

One memory and one function table. A tool cuts the linked file into a core and chunks, and a chunk is fetched when a function in it is called first.

### D. More than one Weave app

Each part of the product is its own crate and app, with its own `base_path` ([ADR 0010](0010-base-path.md)). This works today.

### Effects

"Code" means the code of this repository at 41c69bd, but the row of soft navigation is read at 0d490f6, where links are swapped. Nothing in A and C was built or run.

| | A. Package for each group | C. Core and chunks | D. More than one app |
|---|---|---|---|
| `shared_signal` across groups | **Lost.** Each module has its own thread-local registry, so a shell island and a screen island no longer share a signal. | Works: one memory. | Lost between apps. A navigation between apps loads a new document. |
| `weave-manifest.json` | Format change: it names one package today. A hash for each package is needed, or one change makes a browser get all of them again. | No change of format when the chunks are files in the hash folder. The server checks only `.js` and `_bg.wasm`, and serves every file below the folder. | Each app has its own package folder. `WEAVE_PKG_DIR` is one variable, so two apps in one process need `App::package_dir`. |
| `Csp` | Each page needs a loader for its groups. The server hashes each inline script for each page, so this needs no new rule. | The default policy has `script-src 'self'` and, with WebAssembly, `'wasm-unsafe-eval'`. Chunks of the same origin should pass. Not tested. | Each app sets its own `Security`. |
| `base_path` | The loader has the base path, as today. | A chunk must be fetched relative to the module. `wasm_split_cli_support` does so ([source](https://github.com/WorldSEnder/wasm-split-prototype/blob/main/crates/wasm_split_cli/src/js.rs)). | This is what separates the apps. |
| `StaticSite` | The export copies the hash folder of one package. More folders need new code. | The export copies the whole hash folder, so the chunks go with it. | One export for each app. |
| Soft navigation ([ADR 0031](0031-soft-navigation.md): links are swapped, late parts are not built) | The frame has the address of the package, so a link to a page of another group loads the whole page. To swap, the frame and the scripts must change. The scripts of links and of enhanced forms add the loader of an answer at most once in a document, so the islands of a further group would not start. | The package is the same for all pages, so a swap works. The islands of the new region start when their chunk is there, so `mount_islands` must wait. | Always a whole page load between apps. |
| `wasm-bindgen` | One run for each group. The JavaScript glue (20 KB to 34 KB here, not minified) is there for each group. | No support in `wasm-bindgen` itself ([issue 3939](https://github.com/wasm-bindgen/wasm-bindgen/issues/3939), open). The tool must run before it and depends on its internals. | No change. |
| Build | One Cargo build and one `wasm-opt` for each group. `weave-build` must pick the islands of a group. | The linker keeps relocations (`--emit-relocs`), then split, `wasm-bindgen`, and `wasm-opt` for each file. `wasm-opt` removes the relocations, so it cannot come before the split. The order of `crates/weave-cli/src/bundle.rs` changes. Time not measured. | One `weave build` for each app. It builds one app each run, so a server that holds two apps needs its own build. Otherwise a proxy sends each path to its own server. |
| Download and cache | The base again for each group. A user who visits all groups downloads it many times. | The base one time. With one hash for the folder, a deployment makes a browser get the core and its chunks again. | The base again for each app. Each app has its own deployment and cache. |
| An app that is one island | No help. | Helps, when the split is at a function and not at an island. | No help. |

For 50 screens with the size profile, C could give a first page of about 190 KB raw in place of 670 KB, and about 85 KB with Brotli in place of 160 KB. This is an **estimate** of the best case: the base and one screen. It leaves out the code of the tool and the generic code that stays in the core.

### Tools for C, on 2026-12-25

| Tool | State | Source |
|---|---|---|
| `wasm-split` of binaryen (133 and newer) | The source calls the splitting experimental. Calls go through placeholder imports, and the loader is the work of the user. | [source](https://github.com/WebAssembly/binaryen/blob/main/src/ir/module-splitting.h) |
| `wasm_split_cli_support` 0.2.5 (2026-11-06), used by Leptos | Works from the relocations. Version 0.2.3 had to follow a change in `wasm-bindgen`. Its integration tests pin 0.2.129. It can run without Node. | [repository](https://github.com/WorldSEnder/wasm-split-prototype) |
| Leptos | `#[lazy]`, `#[lazy_route]` and `#[island(lazy)]`, released in 0.8.5 (2025-07-21). | [release](https://github.com/leptos-rs/leptos/releases/tag/v0.8.5) |
| Dioxus | `--wasm-split` is experimental. Open reports of builds that differ for the same input, and, from reading the source, of a failed load that never ends. | [flag](https://github.com/DioxusLabs/dioxus/blob/main/packages/dx/src/cli/target.rs), [6090](https://github.com/DioxusLabs/dioxus/issues/6090), [5993](https://github.com/DioxusLabs/dioxus/issues/5993) |

A load of a chunk that is fetched late is asynchronous, but `IslandEntry::build` and hydration are not. A synchronous load would need a fetch that blocks the main thread. So C changes how an island starts.

C also has a risk that the one file does not have: **a tab from before a deployment asks for a chunk.** The server keeps one earlier package folder ([ADR 0017](0017-hashed-browser-package.md)), and a new container has none. A chunk that is gone must end in a whole page load.

### Why not now

- No app is near the number of the decision. Up to about 15 screens the base is more than half of the file, and no split makes the base smaller.
- The tools are young, and the one that fits depends on internals of `wasm-bindgen`.
- The time to compile and start a large file was not measured, so the gain for a user is not known.
- The size profile gives 28% today with a small change.

## An app that is one large island

Some apps have one island that draws the whole page. A split by route or by island does nothing for them. They can:

1. Use the size profile.
2. Look at the dependencies first. One large crate can cost more than all screens.
3. Move work to the server with `#[server]`, or use the browser through `js-sys` and `web-sys`, for example for dates, numbers and URLs.
4. Keep fewer types in props and answers, or share them.
5. Become more than one app, when the parts share no state in the browser.
6. Later, with C, load a part at a function call. This is why C is the design to try.

## Choices of the maintainer

Decided on 2026-12-25. The maintainer took the recommendation each time.

| Choice | Decided |
|---|---|
| **1. Split now?** | No. Make the one file smaller first. |
| **2. The size profile** | `weave build --release` makes the browser file small by default, and an app can turn it off. The speed is measured first, and [issue 224](https://github.com/chrischeng-c4/weave/issues/224) says which `opt-level` follows from it. |
| **3. When to look again** | A browser file over 300 KB with Brotli. |
| **4. The follow-up work** | All of it: the three issues below and the request to Surface. |

The design to try at that size (decision 4 above) was not asked as a question of its own. It is the proposal of this ADR, and the trial checks it.

## Follow-up work

Each issue holds its own acceptance criteria.

- [Issue 224](https://github.com/chrischeng-c4/weave/issues/224): a small browser file by default in `weave build --release`.
- [Issue 225](https://github.com/chrischeng-c4/weave/issues/225): `weave build` prints the size of the browser file.
- [Issue 226](https://github.com/chrischeng-c4/weave/issues/226): a guide to keep the browser file small, and two apps on one host.
- A request to Surface: include only the icons that an app uses, so that `/console` of `surface-showcase` is at least 30,000 bytes smaller and no path of an unused symbol is in the file.

Later, when a real app passes 300 KB, a trial of lazy chunks on a branch that is not merged. It has no issue yet. It checks that `surface-showcase` with one lazy part hydrates under its strict policy in Chromium and Firefox, that `shared_signal` works between the core and a chunk, that a chunk that cannot be fetched ends in a whole page load, and it records the sizes and the build time in a new ADR.

## Not checked

- The time to compile and start a file on a phone. The speed of a desktop browser is in [issue 224](https://github.com/chrischeng-c4/weave/issues/224).
- Designs A and C: nothing was built. The effects come from the code and from the sources.
- Two apps in one process.
- The build time of a large app with LTO.
