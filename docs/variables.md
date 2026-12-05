# Variables

## `let` and `const`

```juno
let count = 0;          // mutable binding
const name = "Aster";   // immutable binding
var total = 0;          // synonym for let
```

A type annotation is optional; it is inferred from the initializer.

```juno
let count: number = 0;
const user: { name: string } = { name: "Aster" };
```

`const` freezes the binding, not the value. Fields and array elements of a
`const` object can still be assigned.

```juno
const user = { name: "Aster" };
user.name = "Nova"; // allowed

const user2 = { name: "Aster" };
user2 = { name: "Nova" }; // error: immutable binding
```

Function parameters are immutable bindings. Loop variables declared by `for`
and `for...of` follow the `let`/`const` keyword used in the header.

## Assignment

```juno
let value = 1;
value = 2;
value += 3;   // compound
value++;      // increment
--value;      // decrement
```

Assignments can target a variable, an object field, an array element, or a map
entry.

```juno
user.name = "Nova";
values[0] = 10;
map["key"] = 1;
```

## Scope

Bindings are block scoped.

```juno
let outer = 1;
if (true) {
  let inner = 2;
  outer = inner + 1; // outer is visible
}
// inner is not visible here
```

A name cannot be declared twice in the same scope. Inner blocks can shadow an
outer binding.

## Semicolons

Semicolons are optional before `}`, end of file, and the next declaration or
statement keyword. They are required to separate two assignments on one line.
The formatter and examples use semicolons consistently.

## Initialization

A binding must be initialized. There is no uninitialized local syntax. Missing
or absent values are represented by `undefined` and `null` (see
[Types](types.md)).
