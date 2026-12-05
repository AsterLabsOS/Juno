# Limitations

These are the current boundaries. Most are deliberate; the remaining items are
listed explicitly so nothing is implied that the compiler does not do.

## Still deferred

- `namespace` declarations and decorators.
- Operator overloading.
- Conditional, mapped, and template-literal types.
- Generic functions and classes are erased to `any` at runtime. Generic type
  aliases with concrete arguments are substituted.
- Functions with rest parameters cannot be re-exported under another name yet.
- `with` is not implemented.
- `function` expressions use lexical `this`, like arrows. Dynamic `this`
  rebinding for non-arrow function values is not implemented.
- `readonly` on object type fields is parsed but not enforced; `readonly` on
  class fields is enforced. Constructors may initialize readonly fields.
- A `finally` block does not run when a return or break leaves a `try` while the
  finally is active.
- `switch` falls through and `match` does not. This is intentional.
- Pattern matching supports enum variants and simple value arms. It is not a
  general structural pattern matcher.
- Closures capture by reference through heap boxes. Captured variables are
  shared, but a captured binding is value-boxed at closure creation.
- `for...in` over an object uses the static field set. It cannot enumerate keys
  added at runtime, which is consistent with fixed-layout AVM structs.
- `delete` on an object field sets the slot to `undefined`; it does not remove
  the field from the layout.
- A function has a bounded local-register budget; split complex functions into
  smaller steps.

## Runtime and target

- Aster is the only target.
- Packages using the newer operations require the VM extensions in
  [Targets](targets.md): nullish values, maps, closures, async, exceptions,
  template conversion, dynamic arguments, and exponentiation.
- Defaults and rest parameters require relaxed call arity in the VM.
- Async task scheduling, cancellation, and structured concurrency semantics are
  defined by the VM; the compiler emits spawn/await operations.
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
- Use a class or a tagged enum when a runtime discriminant is needed.
- Use `for...in` only with a statically known object or a map.
- Split very large functions to stay within the local-register budget.
