# Operations

## Build and run an app

```bash
weave build --manifest-path path/to/app/Cargo.toml
weave dev --manifest-path path/to/app/Cargo.toml
```

`weave dev` builds the app, then runs the server with `WEAVE_PKG_DIR` set to the package folder and `WEAVE_PUBLIC_DIR` set to the `public` folder of the app.
It watches the files of the app. After a change it builds again and starts the server again, and the browser loads the page again.

- `--watch <path>` adds a file or a folder to the watch. You can give it more than one time.
- `--no-watch` builds and runs one time.
- A `public` folder that you make while `weave dev` runs is not watched. Start `weave dev` again.
- If you stop `weave dev` with a signal other than the interrupt of the terminal, the server process can stay. Stop it yourself.

In production, start the server binary yourself. Set `WEAVE_PKG_DIR` and `WEAVE_PUBLIC_DIR`, and do not set `WEAVE_DEV_BUILD`.

## Environment variables

| Variable | Meaning | Default |
|---|---|---|
| `WEAVE_ADDR` | The address the server listens on. | `127.0.0.1:3000` |
| `WEAVE_PKG_DIR` | The folder with the `.wasm` file and its loader. | `pkg` |
| `WEAVE_PUBLIC_DIR` | The folder with the static files of the app. | `public` |
| `WEAVE_DEV_BUILD` | The build number of `weave dev`. It turns on the reload script. | not set |
