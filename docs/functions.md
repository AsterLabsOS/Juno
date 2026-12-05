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
```

Generic type parameters are currently erased to `any` at runtime. Type aliases
with concrete arguments are substituted; generic operations that require a
concrete representation should be written with a non-generic helper.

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
