# Limits and Semantics

This page records the remaining platform dependency and the exact language
semantics. Everything listed under “Language semantics” is the specified behavior
of Juno, not an approximation.

## Still deferred

- Async closure tasks use `SpawnClosure`. The OS VM implements `Spawn`/`Await`
  and cancellation for function tasks, but not closure objects yet.

## Language semantics

### Generics

- Generic functions are monomorphized per concrete type argument. Type arguments
  are inferred from the call arguments or written explicitly as `fn<T>(...)`.
  If any type parameter cannot be inferred, compilation fails and asks for the
  explicit type arguments.
- Exported generic functions are exported as concrete specializations such as
  `identity<number>`. The unspecialized name has no single AVM signature and is
  therefore not exported.
- Generic classes are monomorphized for `new Box<T>(...)` and `Box<T>`
  annotations. Using a generic class name without type arguments as a value is a
  type error.
- Generic inheritance supports `extends Base<number>` and `extends Base<T>`.
  When type arguments are omitted, base parameters bind positionally to the
  derived class’s type parameters, so the names do not need to match.

### Decorators

- Function and method decorators are invocation wrappers: the decorator receives
  the function value built from the body for that invocation. This is the Juno
  decorator model and works without module-level mutable state.
- A rest-parameter decorator receives the fixed arguments followed by one rest
  array argument. The AVM has no dynamic-arity caller, so this is the decorator
  ABI rather than spread forwarding.
- A class decorator runs once per construction and receives the new instance.
- A field decorator transforms the initialized field value:
  `@dec value: T = initial` becomes `this.value = dec(this.value)` in the
  constructor, after field defaults.
- A constructor decorator wraps the constructor; its return value is ignored, as
  in JavaScript constructors.

### Calls and functions

- Non-arrow function expressions use dynamic `this`. A typed `this` parameter
  (`function (this: T, ...)`) gives `this` a static type, and a function type can
  spell the same convention as `(this: T, params) => R`.
- Arrow functions keep lexical `this`.
- `super(...)` accepts defaults and rest parameters in the base constructor.

### Namespaces and scopes

- `namespace` declarations are declaration groups merged into the module.
  `Namespace.function(...)` resolves to the merged function, and namespace-scoped
  types and classes share the module’s declared-name space.
- `with (object) { ... }` resolves an unqualified name to an object field when no
  lexical binding exists. Closures created in the block capture the with object,
  so the same resolution applies inside them.

### Control flow and matching

- `finally` runs on return, break, and continue from the protected region. A
  `finally` block that returns overrides the original transfer.
- `switch` falls through; `match` does not. This is the specified distinction.
- Pattern matching covers enum variants and constant equality arms. Structural
  destructuring in `match` is not part of the language; use patterns in
  `let`/parameters or explicit field checks.
- `delete` on an object field writes `undefined`. Fixed-layout AVM structs keep
  the slot; subsequent reads see `undefined`.
- `for...in` over an object iterates the static field set. Runtime-added keys are
  not representable in a fixed-layout struct.

### Types and operators

- Conditional types evaluate concrete `extends` checks.
- Mapped types expand string-literal key unions, typically produced by `keyof`.
- Template-literal types support text and `${Type}` placeholders. String
  literals are checked against the pattern, including `${string}`, `${number}`,
  `${boolean}`, and string-literal placeholders.
- `readonly` is enforced on class fields and object type fields. Constructors may
  initialize readonly class fields.
- Operators overload on classes via `operator` methods, including `operator []`
  and `operator []=`. `!=` derives from `operator ==`; `>`, `>=`, and `<=` derive
  from `operator <` when the exact operator is absent.

### Async cancellation

- `Task.cancel()` and `Task.isCancelled()` compile to `CancelTask` /
  `IsTaskCancelled`.
- Cancelling a completed task returns `false`.
- Cancelling a pending task prevents the body from running; awaiting that task
  traps with `CANCELLED`.
- Cancelling a running task marks it cooperatively. The body can poll
  `isCancelled()` and return early.
- Awaiting a completed task returns its stored result.

## Runtime and target

- Aster is the only target.
- Packages using the newer operations require the VM extensions in
  [Targets](targets.md): nullish values, maps, closures, async, exceptions, task
  cancellation, template conversion, dynamic arguments, and exponentiation.
- Defaults and rest parameters use relaxed call arity in the VM.
- The current OS heap may be append-only until the VM collector lands.
- No debugger integration or source maps yet.
- A function has a bounded local-register budget; split complex functions into
  smaller steps.

## Tooling

- Deterministic packages, but no publisher signature yet.
- No formatter, linter, or language server in this repository yet.
- `juno check` verifies module structure; it does not execute the program.
- The compiler reports the first error and stops.
