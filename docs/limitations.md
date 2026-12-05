# Limitations

These are current boundaries, not permanent design rules. Features listed here
are either intentionally deferred or require a VM capability that is not yet
implemented.

## Language

- No `interface`, `namespace`, decorators, or `implements`.
- No operator overloading.
- No full TypeScript type system: no conditional/mapped/template-literal types,
  `keyof`, or `readonly`.
- Optional chaining does not include a general non-null assertion (`value!`).
- Object structural narrowing is conservative. A union must be narrowed before
  member access.
- Generic functions and classes are erased to `any` at runtime. Generic type
  aliases with concrete arguments are substituted.
- User module linking merges declarations. Namespace imports and aliasing of
  generic/rest/default/destructured functions are not supported yet.
- `switch` falls through; `match` does not.
- Destructuring supports object/array patterns and rest; it does not support
  default values inside patterns.
- No `for...in`, labeled statements, `with`, or `delete`.
- No `??=` or `&&=`/`||=` compound forms.
- No `**` exponentiation operator.
- No tagged template literals.
- No `super(...)` call in derived class constructors.
- Pattern matching on enum payloads is not implemented; read `.tag` and payload
  fields explicitly.
- Closures capture by reference through heap boxes; they do not implement
  dynamic `this` rebinding for `function` expressions.

## Runtime and target

- Aster is the only target.
- The VM extension contract in [Targets](targets.md) must be implemented before
  packages using the newer operations load.
- Defaults and rest parameters require relaxed call arity in the VM.
- A `finally` block does not run when a return or break leaves a `try` while the
  finally is active.
- Async task scheduling, cancellation, and structured concurrency semantics are
  defined by the VM; the compiler only emits spawn/await operations.
- The current OS heap may be append-only until the VM collector lands.
- No debugger integration or source maps yet.

## Tooling

- Deterministic packages, but no publisher signature yet.
- No formatter, linter, or language server in this repository yet.
- `juno check` verifies module structure; it does not execute the program.
- The compiler reports the first error and stops.

## Workarounds

- Use a concrete helper function when a generic operation needs a specific
  representation.
- Use explicit field copies instead of runtime object key enumeration.
- Use `match` or `switch` on a tag for enum dispatch.
- Split very large functions to stay within the local-register budget.
