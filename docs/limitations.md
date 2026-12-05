# Limitations

These are the current boundaries. Most are deliberate; the remaining deferred
items are listed explicitly so nothing is implied that the compiler does not do.

## Still deferred

- A generic base class inherited without explicit type arguments relies on matching
  type-parameter names. Write `extends Base<T>` or `extends Base<number>` when the
  names differ.
- Exported generic functions are compiled once with every type parameter erased
  to `any`. A body that needs a concrete representation should export a concrete
  wrapper instead.
- Async cancellation semantics are implemented by the compiler and documented in
  [Targets](targets.md#task-cancellation), but require the VM cancellation
  opcodes.

## Implemented but deliberately simple

- Generic functions are monomorphised at call sites. Type arguments are inferred
  from argument expressions or written explicitly as `fn<T>(...)`. An
  uninferable parameter falls back to `any`.
- Generic classes are monomorphised for `new Box<T>(...)` and `Box<T>`
  annotations. A generic class name used without type arguments is not a value.
- Generic inheritance supports concrete or parameterized base specializations:
  `extends Base<number>` and `extends Base<T>` both build a specialized base
  layout and method set.
- Function and method decorators wrap the closure built from the body per call.
  Class decorators receive the instance once per construction.
- Rest-parameter decorators forward the fixed arguments plus the rest array as a
  single final array argument, because the target has no dynamic-arity caller.
- Class-field decorators transform the field value after defaults run:
  `@dec value: T = initial` compiles to `this.value = dec(this.value)` in the
  constructor. Decorate a field with a default when the decorator expects an
  initialized value.
- A constructor decorator wraps the constructor; its return value is ignored.
- Non-arrow function expressions use dynamic `this`. Add a typed `this`
  parameter (`function (this: T, ...)`) to make field access statically typed.
  Function types can spell the convention as `(this: T, params) => R`.
  Arrow functions keep lexical `this`.
- `with (object) { ... }` resolves unqualified names to object fields, including
  inside closures created in the block. The with object is captured into the
  closure environment.
- Operators can be overloaded on classes with `operator +`, `operator ==`,
  `operator -` (unary and binary), `operator !`, `operator ~`, `operator []` /
  `operator []=`, and the other binary operators. `!=` falls back to
  `operator ==`, and `>`, `>=`, `<=` fall back to `operator <`, when the exact
  operator is absent.
- `namespace` declarations merge their declarations into the program. Access is
  supported for `Namespace.function(...)` calls; namespace-scoped types and
  classes share the program's name space.
- `with (object) { ... }` resolves unqualified names to object fields when no
  lexical binding exists.
- `finally` runs on return, break, and continue from the protected region. A
  finally block that returns overrides the original transfer, as in JavaScript.
- `super(...)` accepts defaults and rest parameters in the base constructor.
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
  task cancellation, template conversion, dynamic arguments, and exponentiation.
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
