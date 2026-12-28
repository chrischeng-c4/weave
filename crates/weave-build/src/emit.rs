//! Writes the Rust code of `weave_app.rs`.

use std::fmt::Write as _;
use std::path::Path;

use crate::scan::{Folder, IslandFile, ServerScan};

fn module(out: &mut String, indent: usize, name: &str, file: &Path) {
    let pad = "    ".repeat(indent);
    let _ = writeln!(out, "{pad}#[path = {:?}]", file.display().to_string());
    let _ = writeln!(out, "{pad}pub mod r#{name};");
}

fn route_modules(out: &mut String, indent: usize, folder: &Folder) {
    if let Some(layout) = &folder.layout {
        module(out, indent, "_layout", layout);
    }
    if let Some(not_found) = &folder.not_found {
        module(out, indent, "_404", not_found);
    }
    if let Some(error) = &folder.error {
        module(out, indent, "_error", error);
    }
    for page in &folder.pages {
        module(out, indent, &page.module, &page.file);
    }
    for (name, child) in &folder.folders {
        let pad = "    ".repeat(indent);
        let _ = writeln!(out, "{pad}pub mod r#{name} {{");
        route_modules(out, indent + 1, child);
        let _ = writeln!(out, "{pad}}}");
    }
}

/// One `.page_with(…)` call for each page. `layouts` are the layout functions
/// of the folders above, from the outside to the inside.
fn route_calls(out: &mut String, prefix: &str, folder: &Folder, layouts: &[String]) {
    let mut layouts = layouts.to_vec();
    if folder.layout.is_some() {
        layouts.push(format!(
            "::weave::IntoLayout::into_layout({prefix}::r#_layout::layout)"
        ));
    }
    for page in &folder.pages {
        let _ = writeln!(
            out,
            "        .page_with({:?}, {prefix}::r#{}::page, &[{}])",
            page.pattern,
            page.module,
            layouts.join(", ")
        );
        if page.action {
            let _ = writeln!(
                out,
                "        .action({:?}, {prefix}::r#{}::action)",
                page.pattern, page.module
            );
        }
    }
    for (name, child) in &folder.folders {
        route_calls(out, &format!("{prefix}::r#{name}"), child, &layouts);
    }
}

pub(crate) fn app(
    package: &str,
    routes: &Folder,
    islands: &[IslandFile],
    server: &ServerScan,
) -> String {
    let mut out = String::from("// Written by weave-build. Do not edit.\n\n");

    out.push_str("/// The pages of the app: one module for each file below `src/routes`.\n");
    out.push_str("#[cfg(feature = \"ssr\")]\n#[allow(missing_docs)]\npub mod routes {\n");
    route_modules(&mut out, 1, routes);
    out.push_str("}\n\n");

    out.push_str("/// The islands of the app: one module for each file below `src/islands`.\n");
    out.push_str("#[allow(missing_docs)]\npub mod islands {\n");
    for file in islands {
        module(&mut out, 1, &file.module, &file.file);
    }
    out.push_str("}\n\n");

    if !server.server_modules.is_empty() {
        out.push_str(
            "/// The server function modules of the app: one module for each file below `src/server`.\n",
        );
        out.push_str("#[allow(missing_docs)]\npub mod server {\n");
        for file in &server.server_modules {
            module(&mut out, 1, &file.module, &file.file);
        }
        out.push_str("}\n\n");
    }

    out.push_str("/// The table that the browser uses to find an island by its name.\n");
    out.push_str("pub static ISLANDS: &[::weave::IslandEntry] = &[\n");
    for file in islands {
        for island in &file.islands {
            let _ = writeln!(
                out,
                "    ::weave::IslandEntry {{ name: {island:?}, build: islands::r#{}::__weave_island_{island} }},",
                file.module
            );
        }
    }
    out.push_str("];\n\n");

    out.push_str("/// The app with every page below `src/routes`.\n");
    out.push_str("#[cfg(feature = \"ssr\")]\npub fn app() -> ::weave::App {\n");
    let _ = writeln!(
        out,
        "    ::weave::App::new()\n        .package({package:?})"
    );
    if islands.iter().any(|file| !file.islands.is_empty()) {
        out.push_str("        .with_islands()\n");
    }
    if routes.layout.is_some() {
        out.push_str("        .layout_with(routes::r#_layout::layout)\n");
    }
    if routes.not_found.is_some() {
        out.push_str("        .not_found(routes::r#_404::page)\n");
    }
    if routes.error.is_some() {
        out.push_str("        .error(routes::r#_error::page)\n");
    }
    route_calls(&mut out, "routes", routes, &[]);
    for function in &server.functions {
        let _ = writeln!(out, "        .server_fn({}())", function.descriptor_path);
    }
    out.push_str("}\n\n");

    out.push_str(
        "/// Starts the islands of the page. The browser calls it when the module loads.\n",
    );
    out.push_str("#[cfg(target_arch = \"wasm32\")]\n");
    out.push_str("#[::weave::__private::wasm_bindgen::prelude::wasm_bindgen(start, wasm_bindgen = ::weave::__private::wasm_bindgen)]\n");
    out.push_str("pub fn __weave_start() {\n    ::weave::__private::mount_islands(ISLANDS);\n}\n");
    out
}
