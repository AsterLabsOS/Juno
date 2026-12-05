# Juno Language Reference

Juno is a JavaScript-like language that compiles ahead of time to Aster AVM1
bytecode. This reference documents the implemented language, the project format,
and the Aster target contract.

## Start here

1. [Getting started](getting-started.md) — project layout, first program, CLI.
2. [Variables](variables.md) — `let`, `const`, assignment, scope.
3. [Types](types.md) — primitives, structural objects, intersections, unions,
   optionals, arrays, maps, generics.
4. [Functions](functions.md) — declarations, defaults, rest parameters,
   generics, async functions, closures.
5. [Operators](operators.md) — arithmetic, bitwise, comparison, logical,
   nullish, ternary, compound assignment, increment/decrement.
6. [Control flow](control-flow.md) — `if`, `while`, `do...while`, `for`,
   `for...of`, `switch`, `match`, `try`/`catch`.
7. [Collections](collections.md) — arrays, objects, maps, spread, destructuring.
8. [Classes and enums](classes-and-enums.md) — constructors, methods, variants.
9. [Closures and async](closures-async.md) — first-class functions, captures,
   `async`/`await`, exceptions.
10. [Modules](modules.md) — SDK imports, namespace imports, user modules.
11. [JSX](jsx.md) — elements, props, children, fragments, UI factory.
12. [Project layout](project-layout.md) — `juno.json`, `manifest.toml`, source.
13. [CLI](cli.md) — `build`, `check`, `init`, `sdk`, `targets`.
14. [Targets](targets.md) — Aster, memory, permissions, VM extensions.
15. [Diagnostics](diagnostics.md) — common errors and fixes.
16. [Compatibility](compatibility.md) — legacy syntax and JavaScript differences.
17. [Limitations](limitations.md) — deliberate current boundaries.

## A complete program

```juno
import { width, height, clear, text, present } from "os:ui";

type Account = { id: number };
type User = Account & {
  username: string,
  tags: string[]
};

class Greeter {
  greeting: string = "Hello";

  greet(user: User): string {
    return `${this.greeting}, ${user.username}`;
  }
}

export function main(): number {
  const user: User = {
    id: 7,
    username: "aster",
    tags: ["os", "vm"]
  };

  const greeter = new Greeter();
  const message = greeter.greet(user);

  clear(0x0d1117);
  text(width() / 2, height() / 2, 2, 0xf2f2f2, message);
  present();
  return 0;
}
```

## Design rules

- Source compiles ahead of time. The OS never evaluates Juno source.
- Objects are structural. `A & B` merges their fields.
- Memory is managed by the target runtime. Juno has no pointers, `alloc`, or
  `free`.
- Capabilities are declarations plus runtime checks. The VM checks every host
  import on the calling process thread; the compiler only records which
  capabilities a package uses.
- Aster is the only current target.
