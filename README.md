# Juno

Juno is a JavaScript-like language for the Aster OS. It compiles ahead of time
to verified AVM1 bytecode and packages the result as an `.avmpkg`. The OS never
sees Juno source at runtime.

This repository is the standalone compiler. The Aster OS project consumes it as
the `junolang` crate and builds its apps with the `aster` target.

> **Target scope:** Aster is the only compilation target in this build. The
> target is selected by `juno.json`.

## Install a release

Releases are published from tags such as `v1.0.0`. Every release attaches a
binary archive for Windows, Linux, macOS (Intel), and macOS (Apple silicon),
plus `SHA256SUMS` and the installer scripts.

### Windows

```powershell
irm https://raw.githubusercontent.com/AsterLabsOS/Juno/master/install.ps1 -OutFile install.ps1
.\install.ps1
```

The default install directory is `%LOCALAPPDATA%\Juno\bin`, and the installer
adds it to the user PATH.

```powershell
.\install.ps1 -Upgrade             # upgrade to the latest release
.\install.ps1 -SelfUpdate          # fetch and run the latest installer
.\install.ps1 -Version v1.0.0      # pin a release
.\install.ps1 -InstallDir C:\tools\juno\bin
.\install.ps1 -NoPath
```

### Linux and macOS

```bash
curl -fsSL https://raw.githubusercontent.com/AsterLabsOS/Juno/master/install.sh | bash
```

The default install directory is `~/.juno/bin`, and the installer adds it to the
appropriate shell profile.

```bash
./install.sh --upgrade             # upgrade to the latest release
./install.sh --self-update         # fetch and run the latest installer
./install.sh --version v1.0.0      # pin a release
./install.sh --dir "$HOME/bin"
./install.sh --no-path
```

`JUNO_HOME` changes the install root and `JUNO_VERSION` changes the default
release tag. Both installers verify the archive against `SHA256SUMS`, replace the
binary atomically, and are safe to re-run.

### Release assets

- `juno-windows-x86_64.zip`
- `juno-linux-x86_64.tar.gz`
- `juno-macos-x86_64.tar.gz`
- `juno-macos-aarch64.tar.gz`
- `SHA256SUMS`
- `install.sh`
- `install.ps1`

## Build from source

```text
cargo build --release
cargo run -- init hello
cargo run -- check hello
cargo run -- build hello
cargo run -- sdk --sdk /path/to/aster/sdk
cargo run -- targets
cargo run -- --version
```

The binary is named `juno`.

## Documentation

The full language reference is in [`docs/`](docs/README.md):

- [Getting started](docs/getting-started.md)
- [Variables](docs/variables.md)
- [Types](docs/types.md)
- [Functions](docs/functions.md)
- [Operators](docs/operators.md)
- [Control flow](docs/control-flow.md)
- [Collections](docs/collections.md)
- [Classes and enums](docs/classes-and-enums.md)
- [Closures and async](docs/closures-async.md)
- [Modules](docs/modules.md)
- [JSX](docs/jsx.md)
- [Project layout](docs/project-layout.md)
- [CLI](docs/cli.md)
- [Targets](docs/targets.md)
- [Diagnostics](docs/diagnostics.md)
- [Compatibility](docs/compatibility.md)
- [Limitations](docs/limitations.md)

## A project

Every project has three things:

```text
hello/
  juno.json          target and UI factory configuration
  manifest.toml      package identity, entry point, permissions
  src/
    main.juno        application entry point
    components/
      card.juno      ordinary Juno component module
      card.css       its stylesheet
  tests/             compiler and interaction checks
```

`juno.json`:

```json
{
  "target": "aster",
  "ui": {
    "factory": "AsterUI.createElement",
    "fragment": "AsterUI.createFragment"
  }
}
```

`target` defaults to `aster`. The `ui` entries default to the two Aster UI
symbols above. A project can point them at another factory; the target resolves
the path through a namespace import or the target's linker symbols.

Relative imports resolve `.juno` modules beside the importing file. A `.css`
sidecar is embedded as a compile-time string:

```juno
import { css as cardCss } from "./components/card.css";
import { Card } from "./components/card.juno";

styleSheet(cardCss());
```

The stylesheet only exports `css` and `styles`, both zero-argument strings.

Arrays support `push`, `pop`, `shift`, and `unshift`. Any free function can also
act as an extension method when its first parameter accepts the receiver:

```juno
function first(values: number[]): number {
  return values[0];
}

const head = values.first();
```

## The language

Juno is deliberately closer to JavaScript/TypeScript than to Rust. The current
surface includes:

```juno
import { width, height, clear, text, present } from "os:ui";
import * as ui from "os:ui";

type Account = { id: number };
type User = Account & {
  username: string
};

export function draw(user: User): number {
  const cx = width() / 2;
  const cy = height() / 2;

  clear(0x0d1117);
  text(cx, cy, 2, 0xf2f2f2, user.username);
  present();
  return 0;
}
```

### Types

- Primitive names are lowercase: `number`, `long`, `float`, `boolean`,
  `string`, `void`, and `any`.
- Object types are structural: `{ username: string, id: number }`.
- `&` intersects object types. Fields are merged and canonicalised by name.
- `|` unions and `field?: T` optional fields are supported.
- Type aliases are declared with `type Name = ...` and can be generic.
- Arrays (`T[]`/`Array<T>`), maps (`Map<K,V>`), object literals, array literals,
  member access, indexing, destructuring, and spread of typed values are
  supported.
- Classes, enums (including payload variants), functions with defaults and rest
  parameters, closures, first-class functions, async/await, and try/catch are
  supported.
- There is no implicit numeric coercion. Use the declared type deliberately.

### Memory management

Juno has no pointers, `new`, `alloc`, `free`, or manual lifetime annotations.
Strings, objects, and arrays are opaque managed references. The target runtime
owns allocation and collection; the Aster target declares a tracing-GC memory
model. The compiler only emits reference operations that the VM already
understands. A function that can fall through while returning a reference traps
instead of inventing an invalid value.

The current Aster bring-up heap is append-only; collecting those objects is a
VM milestone. It does not change Juno source or bytecode: when the VM gains its
collector, existing packages become reclaimable without recompilation.

### JSX

JSX is lowered during parsing to the configured UI factory:

```juno
export function main(): number {
  const view = <Panel title="Aster">
    <Text>Hello</Text>
    {message}
  </Panel>;
  return 0;
}
```

With the default configuration this becomes a call shaped like:

```text
AsterUI.createElement("Panel", props, children)
```

and a fragment `<>...</>` becomes:

```text
AsterUI.createFragment(children)
```

A tag resolves to a function reference when it names a Juno function, class, or
imported function; otherwise it is passed to the factory as a string name. The OS
linker owns the name registry and decides how a string component name renders.
The compiler does **not** implement Aster UI.

Because AVM host imports have a fixed arity, the Aster target packs variadic JSX
children into one managed array and passes props as a key/value array
(`["title", value, ...]`). This preserves property names without requiring
runtime key enumeration.

## The Aster target

The target lives under `src/compilation/targets/aster/`:

- `mod.rs` selects the target.
- `codegen.rs` lowers Juno to AVM1.
- `src/avm/` vendors the module/package writer and the host-import catalogue
  the compiler validates against.

The target's contract is the VM's host ABI, mirrored in `src/avm/abi.rs`.
That file is the single place to update when the Aster VM gains or changes a
host operation; the fixture SDK test fails if a declaration and the table drift
apart.

- every SDK import must resolve to a VM host import;
- every host import has a permission, if it needs one;
- the compiler records the permissions a package uses, and the manifest must
  declare them;
- the VM checks the permission on every call. A missing grant blocks the
  calling process thread while the trusted consent sheet is shown. Other
  languages and services therefore see the same synchronous contract and do
  not need special handling.

The compiler is not a security boundary. The VM is.

`juno.json` is required for `juno build`; `juno check` can run without one.

## Current limits

- Aster is the only target.
- Packages using nullish values, maps, closures, async functions, task
  cancellation, exceptions, template literals, or rest/default parameters require
  the VM extensions in [docs/targets.md](docs/targets.md).
- Generic functions and classes are monomorphised for concrete type arguments;
  an uninferable type argument is a compile error. Exported generic functions are
  exported as concrete specializations.
- Non-arrow function expressions use dynamic `this`; the VM extension is in
  [docs/targets.md](docs/targets.md).
- A function has a bounded local-register budget; split complex functions into
  smaller steps.
- See [docs/limitations.md](docs/limitations.md) for the complete list.
