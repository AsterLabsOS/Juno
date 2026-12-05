# Functions

## Declaration

```juno
function add(a: number, b: number): number {
  return a + b;
}

export function main(): number {
  return add(1, 2);
}
```

- `export` makes a function part of the module export table. `main` must be
  exported.
- The return type is optional. A function without a return type is `void`
  (except `main`, which defaults to `number`).
- A parameter without a type is `any`.
- `fn name(...) -> Type` is the legacy spelling and is still accepted.

## Return

```juno
function log(message: string): void {
  write(message);
  return;
}
```

A non-void function must return a value on every reachable path. A reference
return that can fall through traps at runtime instead of producing an invalid
value.

## Recursion

```juno
function factorial(n: number): number {
  if (n <= 1) {
    return 1;
  }
  return n * factorial(n - 1);
}
```

## Default parameters

```juno
function greet(name: string = "world"): string {
  return `Hello, ${name}`;
}
```

Defaults are evaluated in the callee, so they can reference earlier parameters.
Callers may omit trailing defaulted arguments.

## Rest parameters

```juno
function sum(...values: number[]): number {
  let total = 0;
  for (const value of values) {
    total = total + value;
  }
  return total;
}
```

A rest parameter is an array. Extra call arguments are collected by the callee
using the VM's argument-count and argument-at operations. See
[Targets](targets.md).

## Destructured parameters

```juno
function draw({ x, y }: { x: number, y: number }): void {
  text(x, y, 1, 0xffffff, "point");
}
```

Object and array patterns are accepted wherever a binding pattern is accepted.

## Generic functions

```juno
function identity<T>(value: T): T {
  return value;
}

function first<T>(values: T[]): T {
  return values[0];
}

const number = identity(5);
const text = identity<string>("hello");
```

Generic functions are monomorphised. The compiler creates a concrete function
for each distinct set of type arguments. Type arguments are inferred from the
call arguments when they are not written explicitly:

```juno
const number = identity(5);          // identity<number>
const text = identity<string>("x");  // explicit
```

If a type parameter cannot be inferred it falls back to `any`. Exported generic
functions are exported as concrete specializations such as `identity<number>`.
When there is exactly one specialization it is also exported under the source
name; with multiple specializations only the concrete names are exported.

## Decorators

A decorator wraps a function value. Apply `@name` or `@name(args)` before a
function, method, class, or constructor.

```juno
function logged<T>(fn: T): T {
  return fn;
}

@logged
function add(a: number, b: number): number {
  return a + b;
}
```

For functions and methods the decorator is applied to a closure built from the
function body each time the function is called. Multiple decorators compose from
the bottom up. This is intentionally simpler than TypeScript's class-definition
decorators and works without module-level mutable state:

```juno
@logged
@trace("math")
function scale(value: number): number {
  return value * 2;
}
```

A class decorator receives the instance (`this`) once per construction and may
mutate it. A constructor decorator wraps the constructor and ignores the
decorator's return value.

`this` may be named in a non-arrow function expression to give it a static type:

```juno
const counter = {
  value: 1,
  add: function (this: { value: number }, by: number): number {
    this.value += by;
    return this.value;
  }
};
```

A decorator on a rest-parameter function receives the fixed arguments followed by
the rest array as one final argument. The target has no dynamic-arity caller, so
the compiled wrapper passes the collected array rather than spreading it.

Class fields can be decorated. The decorator transforms the field value after
defaults run:

```juno
function twice(value: number): number { return value * 2; }

class Counter {
  @twice value: number = 3;
}
```

This compiles to a constructor assignment `this.value = twice(this.value)`.

## Function values

A function name used as a value becomes a closure reference.

```juno
const mapper = (value: number): number => value * 2;
const result = mapper(4);
```

See [Closures and async](closures-async.md) for captures, first-class functions,
and async functions.

## Overloading

There is no overloading. Two functions with the same name in the same program are
an error. Use distinct names or a union parameter and branching.
