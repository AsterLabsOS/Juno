# Closures, First-Class Functions, and Async

## Function values

Functions and closures are first-class values with type `(params) => result`.

```juno
function double(value: number): number {
  return value * 2;
}

const operation: (number) => number = double;
const result = operation(5);
```

A top-level function used as a value becomes a function reference. A closure
expression creates a closure object.

## Arrow functions

```juno
const add = (a: number, b: number): number => a + b;
const square = (value: number) => value * value;
const run = (): void => {
  write("running");
};
```

An expression body is an implicit return. Arrow functions keep the enclosing
`this`.

## Function expressions

A non-arrow `function` expression has dynamic `this`. When it is stored in an
object field and called as a method, the receiver becomes `this`:

```juno
const counter = {
  value: 1,
  add: function (this: { value: number }, by: number): number {
    this.value = this.value + by;
    return this.value;
  }
};

const result = counter.add(2);
```

The optional `this: T` parameter gives `this` a static type. Function types spell
the same convention as `(this: T, params) => R`:

```juno
type Counter = {
  value: number,
  add: (this: Counter, number) => number
};
```

Calling `function (this: T, ...)` through a plain variable passes `undefined` as
`this`.

## Captures

```juno
function makeCounter(start: number): () => number {
  let value = start;
  return (): number => {
    value = value + 1;
    return value;
  };
}
```

Captured variables are boxed on the heap and shared. The outer function and the
closure read and write the same box, so mutation is visible on both sides.

Captures are computed from the closure body and the enclosing scope. A referenced
name that is in scope at the closure creation site becomes a capture. Names that
resolve to top-level functions, classes, enums, or imports are not captured.

## Calling function values

```juno
function apply(fn: (number) => number, value: number): number {
  return fn(value);
}
```

The VM calls a closure with its environment as an implicit first argument. The
compiler's `CallClosure` convention is documented in [Targets](targets.md).

## Async functions

```juno
async function fetchValue(): number {
  return 42;
}

async function run(): number {
  const value = await fetchValue();
  return value;
}
```

- An `async function` returning `T` produces a `Task<T>` when called.
- `await` unwraps a `Task<T>` or `Promise<T>` to `T`.
- `main` cannot be async; the AVM entry point is synchronous.
- Async closures are supported by the target's spawn-closure operation.

Async functions are compiled to normal AVM functions plus `Spawn`/`Await`
operations. The VM owns task scheduling.

## Cancellation

Tasks expose `cancel()` and `isCancelled()`:

```juno
async function work(): number {
  return 1;
}

export function main(): number {
  const task = work();
  if (task.isCancelled()) {
    return 0;
  }
  task.cancel();
  return 1;
}
```

Cancellation is cooperative. `cancel()` requests cancellation, `isCancelled()`
reports the request, and cancelling a completed task is a no-op. Cancelling a
pending task prevents its body from running; awaiting it traps with `CANCELLED`.
Cancelling a running task only marks it, so the body should poll
`isCancelled()`. The VM opcode contract is in
[Targets](targets.md#task-cancellation).

## Exceptions

```juno
function risky(): number {
  throw "failed";
}

export function main(): number {
  try {
    return risky();
  } catch (error) {
    return 1;
  }
}
```

`throw` raises a value. `try`/`catch`/`finally` use a VM handler stack. A
`finally` block runs on the normal and caught paths. Returns and breaks that
leave a `try` while a `finally` is active do not currently run the finally block.
