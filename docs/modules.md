# Modules

## SDK imports

SDK modules describe the target's host capabilities.

```juno
import { width, height, clear, text, present } from "os:ui";
import { read_text, write_text } from "os:fs";
```

The SDK directory contains one declaration file per module:

```text
sdk/os/ui.juno
sdk/os/fs.juno
sdk/os/log.juno
```

`os:fs` maps to the target interface `aster.fs`. Every imported function must be
backed by a VM host import. The compiler refuses to expose an unenforced
capability.

## Namespace imports

```juno
import * as ui from "os:ui";

export function main(): number {
  return ui.width() + ui.height();
}
```

A default import has the same effect:

```juno
import ui from "os:ui";
```

## User modules

A project can split source across files with relative imports.

```juno
// src/util.juno
export function add(a: number, b: number): number {
  return a + b;
}
```

```juno
// src/main.juno
import { add, add as plus } from "./util.juno";

export function main(): number {
  return plus(1, 2);
}
```

- Relative modules are resolved from the importing file's directory.
- A missing `.juno` extension is added.
- Declarations from every reachable user module are linked into one program.
- Named imports are validated against the child module.
- A function can be re-exported under a different name; the compiler generates a
  thin wrapper. Generic, defaulted, and destructured functions are supported.
  Rest parameters cannot be aliased yet.
- Namespace imports of user modules work for function calls:
  `import * as util from "./util.juno"; util.add(1, 2);`.
- Cycles are rejected.

## Namespaces

```juno
namespace Math {
  export function add(a: number, b: number): number {
    return a + b;
  }
}

export function main(): number {
  return Math.add(1, 2);
}
```

Namespace declarations are merged into the program. `Namespace.function(...)`
calls are resolved to the merged function. Namespace-scoped types and classes
share the program's name space.

## Export

`export` marks a function as part of the module export table. `main` must be
exported. Classes, enums, and type aliases are available to the linked program
and do not currently carry a separate export flag.

## Permissions

The compiler records the permission of every host import used by the package.
The manifest must declare each one.

```toml
[[permissions]]
kind = "files.read"
reason = "Read the saved greeting"
```

The VM checks the permission on every call. A missing grant blocks the calling
process thread while the trusted consent sheet is shown. The compiler is not a
security boundary.
