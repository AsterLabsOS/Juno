# Limitations

These are the current boundaries. Most are deliberate; the remaining deferred
items are listed explicitly so nothing is implied that the compiler does not do.

## Still deferred

- Decorators.
- Operator overloading.
- Generic function and class monomorphization. Generic functions and classes are
  erased to `any` at runtime. Generic type aliases, conditional types, and mapped
  types with concrete arguments are evaluated.
- Functions with rest parameters cannot be re-exported under another name yet.
- Dynamic `this` rebinding for non-arrow `function` expressions. Non-arrow
  function values use lexical `this`, like arrows.
- Async cancellation and structured-concurrency policy are defined by the VM;
  the compiler emits spawn/await operations.

## Implemented but deliberately simple

- `namespace` declarations merge their declarations into the program. Access is
  supported for `Namespace.function(...)` calls; namespace-scoped types and
  classes share the program's name space.
- `with (object) { ... }` resolves unqualified names to object fields when no
  lexical binding exists. It does not extend into closures created inside the
  block.
- `finally` runs on return, break, and continue from the protected region. A
  finally block that returns overrides the original transfer, as in JavaScript.
- Conditional types evaluate concrete `extends` checks.
- Mapped types expand string-literal key unions, typically produced by `keyof`.
- Template-literal types without interpolation are string-literal types; a
  template-literal type with interpolation is treated as `string`.
- `readonly` is enforced on class fields and object type fields. Constructors may
  initialize readonly class fields.
- `for...in` over an object uses the static field set. It cannot enumerate keys
  added at runtime, which is consistent with fixed-layout AVM structs.
- `delete` on an object field sets the slot to `undefined`; it does not remove
  the field from the layout.
- `switch` falls through and `match` does not. This is intentional.
- Pattern matching supports enum variants and simple value arms. It is not a
  general structural pattern matcher.
- A function has a bounded local-register budget; split complex functions into
  smaller steps.

## Runtime and target

- Aster is the only target.
- Packages using the newer operations require the VM extensions in
  [Targets](targets.md): nullish values, maps, closures, async, exceptions,
  template conversion, dynamic arguments, and exponentiation.
- Defaults and rest parameters require relaxed call arity in the VM.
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
