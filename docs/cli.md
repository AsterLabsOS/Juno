# Command Line

The binary is named `juno`.

## `juno build`

```text
juno build <project> [--out <file>] [--sdk <dir>]
```

Loads `juno.json`, the manifest, and the source; resolves user modules and SDK
imports; compiles; validates exports and permissions; and writes an `.avmpkg`.

## `juno check`

```text
juno check <file-or-project> [--sdk <dir>]
```

Parses, type-checks, and verifies the generated module without writing a
package. Relative user modules are loaded.

## `juno init`

```text
juno init <project> [--id <reverse.dns>] [--name <name>]
```

Creates `juno.json`, `manifest.toml`, `src/main.juno`, and a README. It refuses
to overwrite existing files.

## `juno sdk`

```text
juno sdk [--sdk <dir>]
```

Lists the available SDK modules and their functions.

## `juno targets`

Lists compiled target names, runtimes, memory models, and permission models.

## `juno version`

```text
juno version
juno --version
juno -V
```

Prints the installed compiler version. Release builds embed the release tag
(for example `v1.0.0`).

## `juno help`

Prints usage and a short language summary.

## Exit status

`0` on success. A compile, manifest, or I/O error returns `1` and prints
`juno: <error>` to stderr. Diagnostics include line and column when the error is
tied to source.

## SDK discovery

All commands except `targets` use the SDK discovery rules in
[Project layout](project-layout.md).
