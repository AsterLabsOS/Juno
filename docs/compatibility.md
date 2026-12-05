# Compatibility

## Legacy Juno syntax

Existing Aster apps used Rust-like spellings. They remain accepted so the
existing `apps/os/welcome` and `apps/user/hello` sources compile while they
migrate.

| Legacy | Preferred |
|--------|-----------|
| `fn name(...) -> T` | `function name(...): T` |
| `Int` | `number` |
| `Long` | `long` |
| `Float` | `float` |
| `Bool` | `boolean` |
| `String` | `string` |
| `Unit` | `void` |
| `extern fn` | `extern function` |
| `var` | `let` |

`juno check` accepts either style. New code should use the JavaScript-like form.

## Differences from JavaScript

- `number` is a 32-bit signed integer, not an IEEE double. Use `float`.
- Strings are UTF-8; `.length` and indexing are byte-oriented.
- Arrays are invariant.
- Objects are structural and have a canonical field layout.
- `==` on objects and arrays compares references.
- There is no prototype chain. `this` is lexical for arrows, implicit for class
  methods, and dynamic for non-arrow function expressions.
- No automatic truthiness: conditions must be `boolean`.
- No `undefined` coercion; use `??`, `?.`, or an explicit check.
- No `eval`, `Function`, or dynamic `import()`.
- No `switch` fallthrough in `match`; `switch` still falls through.
- Tagged template literals receive a strings array plus the interpolated values.
- Generic functions and classes are monomorphised for concrete type arguments.
- Optional chaining short-circuits nullish values; it does not call a missing
  method that is `undefined` unless the call itself is optional (`fn?.()`).

## Differences from TypeScript

- Decorators are supported, but function decorators wrap the body per call and
  class decorators receive instances rather than replacing the class.
- Namespaces flatten into the program; namespace-scoped values share one name
  space.
- No structural function overloads.
- No discriminated-union narrowing engine beyond union assignability and runtime
  checks.
- Conditional, mapped, and template-literal types are evaluated;
  template-literal types match string literals against their placeholders.
- Classes are nominal instance types; structural object types remain separate.

## Package compatibility

Packages that use only the original opcodes load on the existing Aster VM.
Packages that use nullish values, maps, closures, async functions, exceptions,
template literals, or rest/default parameters require the VM extensions in
[Targets](targets.md).
