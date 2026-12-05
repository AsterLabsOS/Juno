# Project Layout

Every Juno project contains:

```text
my-app/
  juno.json
  manifest.toml
  src/main.juno
```

Additional user modules may live anywhere under the project and are imported
with relative paths.

## `juno.json`

```json
{
  "target": "aster",
  "ui": {
    "factory": "AsterUI.createElement",
    "fragment": "AsterUI.createFragment"
  }
}
```

- `target` selects the compilation target. Only `aster` is available.
- `factory` is the function JSX elements lower to.
- `fragment` is the function JSX fragments lower to.

`juno build` requires `juno.json`. `juno check` falls back to the defaults when
the file is absent.

## `manifest.toml`

The package manifest declares identity, entry point, runtime, and permissions.
The minimum shape:

```toml
manifest-version = 1
id = "com.example.app"
name = "Example"
version = "0.1.0"
publisher = "Development"
entry = "app.main"
runtime = "avm1"
min-os = "0.1"
maximum-memory = 16777216

[[permissions]]
kind = "ui.window"
reason = "Draw the app window"
```

`entry` is `module.export`. The compiler requires the named export to exist.
Every permission used by a host import must be declared here.

## Source

The source path is discovered in this order:

1. `src/main.juno`
2. `src/app.juno`
3. `src/index.juno`
4. `app.juno`
5. `main.juno`

## Build output

By default the package is written to:

```text
my-app/build/<manifest-id>.avmpkg
```

Use `--out <file>` to choose another path.

## SDK

The SDK is supplied by the OS project:

```text
sdk/os/*.juno
```

Discovery order:

1. `--sdk <dir>`
2. `JUNO_SDK`
3. walk up from the project looking for `sdk/os`

## Generated packages

A `.avmpkg` contains the manifest and the compiled module under
`modules/<module>.avmb`. The OS never receives Juno source.
