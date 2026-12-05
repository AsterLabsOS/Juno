# Diagnostics

Errors print `line:column: message`, or `juno: message` for project-level
failures.

## Common errors

### `unknown type 'T'`

The name is not a primitive, alias, class, enum, or type parameter in scope.
Declare an alias or add the type parameter to the function or class.

### `generic type 'Box' needs 1 type arguments`

Use `Box<string>` rather than `Box` when the alias is declared with parameters.

### `missing field 'name'`

An object value assigned to a structural type does not contain a required field.
Add the field or mark it optional with `name?: T`.

### `field 'name' may be undefined`

An optional field is being assigned to a required field. Narrow it first.

### `cannot assign ... to ...`

The value type is not structurally compatible with the target. Check field
types, array invariance, union membership, and class/enum identity.

### `cannot assign to immutable binding`

The binding was declared with `const` or is a function parameter. Declare it with
`let` or mutate a field/element instead.

### `no implicit coercion: X and Y are different types`

Both operands of an arithmetic, bitwise, comparison, or logical operator must
have the same type. Convert explicitly.

### `if condition must be boolean, but it is ...`

Juno has no truthiness. Compare explicitly (`value != 0`, `value != null`).

### `type ... has no field '...'`

The static type does not contain the field. `any` values must be narrowed before
member access.

### `cannot index ...`

Only arrays, strings, and maps support indexing.

### `cannot spread ...`

Object and JSX spread need an object-typed value. Array spread needs an array.
Call spread needs a rest parameter; at present, use a rest parameter explicitly.

### `unknown function '...'`

Import the function from the SDK or declare it in the project.

### `module '...' has no function '...'`

The SDK file does not declare that function. Run `juno sdk` to list the API.

### `the app calls a ... capability but the manifest does not declare it`

Add a `[[permissions]]` entry with the matching `kind` and a `reason`.

### `unknown compilation target '...'`

Only `aster` is available. Check `juno.json`.

### `cannot find the SDK`

Pass `--sdk <dir>`, set `JUNO_SDK`, or place the project under a tree containing
`sdk/os`.

### `too many local variables`

Split the function or reduce nesting. The target currently provides 16 local
registers per function.

### `expression is too complex`

Split the expression into named intermediate values.

## Runtime traps

A valid module can still trap at runtime:

- null or undefined dereference,
- array or map index failure,
- division by zero,
- type mismatch in a host call,
- a missing capability (denied by the VM),
- a reference-returning function falling through.

The VM reports the trap; the compiler cannot prove all of these statically.
