# Operations

## Build and run an app

```bash
weave build --manifest-path path/to/app/Cargo.toml
weave dev --manifest-path path/to/app/Cargo.toml
```

`weave dev` builds the app, then runs the server with `WEAVE_PKG_DIR` set to the package folder.

## Environment variables

| Variable | Meaning | Default |
|---|---|---|
| `WEAVE_ADDR` | The address the server listens on. | `127.0.0.1:3000` |
| `WEAVE_PKG_DIR` | The folder with the `.wasm` file and its loader. | `pkg` |
