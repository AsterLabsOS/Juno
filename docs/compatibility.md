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
- There is no prototype chain, `this` is lexical for arrows and implicit for
  class methods.
- No automatic truthiness: conditions must be `boolean`.
- No `undefined` coercion; use `??`, `?.`, or an explicit check.
- No `eval`, `Function`, or dynamic `import()`.
- No `switch` fallthrough in `match`; `switch` still falls through.
- Template literals use the VM's string conversion; there are no tagged
  templates.
- Generic function and class parameters are erased to `any` at runtime.
- Optional chaining short-circuits nullish values; it does not call a missing
  method that is `undefined` unless the call itself is optional (`fn?.()`).

## Differences from TypeScript

- No `interface`, `enum` string values, decorators, namespaces, or `implements`.
- No structural function overloads.
- No discriminated-union narrowing engine beyond union assignability and runtime
  checks.
- No `readonly`, `keyof`, conditional types, mapped types, or template literal
  types.
- Classes are nominal instance types; structural object types remain separate.

## Package compatibility

Packages that use only the original opcodes load on the existing Aster VM.
Packages that use nullish values, maps, closures, async functions, exceptions,
template literals, or rest/default parameters require the VM extensions in
[Targets](targets.md).
