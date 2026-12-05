# Getting Started

## Install a release

The repository ships two standalone installers:

- `install.ps1` for Windows PowerShell.
- `install.sh` for Linux and macOS.

They download the release for the current OS and architecture, verify
`SHA256SUMS`, install `juno` under a user directory, and add it to PATH. Re-run
the same script with the upgrade flag to update, or use the self-update flag to
fetch the latest installer.

```powershell
.\install.ps1 -Upgrade
.\install.ps1 -SelfUpdate
```

```bash
./install.sh --upgrade
./install.sh --self-update
```

See the repository README for the full option list and release asset names.

## Requirements for building from source

- Rust stable (2024 edition).
- A host linker for your Rust toolchain.
- The Aster SDK directory when building an app (`sdk/` in the OS repository).
- The Aster VM must support the target extensions listed in [Targets](targets.md)
  if the app uses closures, async functions, maps, exceptions, template
  literals, optional/nullish values, or rest/default parameters.

## Create a project

```text
cargo run -- init hello
cd hello
```

`juno init` writes:

```text
hello/
  juno.json
  manifest.toml
  src/main.juno
  README.md
```

Build it with the SDK from the Aster repository:

```text
juno build . --sdk /path/to/aster/sdk
```

The package is written to `build/<app-id>.avmpkg`.

## First program

```juno
import { width, height, clear, text, present } from "os:ui";
import { write } from "os:log";

export function main(): number {
  const cx = width() / 2;
  const cy = height() / 2;

  clear(0x0d1117);
  text(cx - 72, cy, 2, 0xf2f2f2, "Hello, Aster");
  present();
  write("hello: drew frame");
  return 0;
}
```

`main` must be exported, take no parameters, and return `number`. The AVM entry
signature is `() -> i32`.

## Check without packaging

```text
juno check src/main.juno --sdk /path/to/aster/sdk
```

`check` parses, type-checks, and verifies the generated module without writing a
package.

## SDK discovery

`find_sdk` looks in this order:

1. `--sdk <dir>`
2. the `JUNO_SDK` environment variable
3. a `sdk/os` directory found by walking up from the project

## Next

- [Variables](variables.md)
- [Types](types.md)
- [Functions](functions.md)
