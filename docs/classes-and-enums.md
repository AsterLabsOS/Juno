# Classes and Enums

## Classes

```juno
class Counter {
  value: number = 0;
  step: number;

  constructor(start: number, step: number = 1) {
    this.value = start;
    this.step = step;
  }

  add(amount: number): number {
    this.value = this.value + amount * this.step;
    return this.value;
  }
}
```

Create an instance with `new`:

```juno
const counter = new Counter(2, 3);
counter.add(4);
const value = counter.value;
```

Class rules:

- Fields are mutable and may have defaults.
- Fields marked `readonly` can be assigned in the constructor but not afterwards.
- Constructors run after field defaults.
- Methods receive `this` implicitly.
- `new` returns the instance.
- Classes are nominal: two classes with identical fields are not the same type.
- Inheritance with `extends` merges base fields and methods.
- A derived constructor may call `super(args)`. The base constructor body runs
  against the same `this`.
- `implements Interface` checks that the class fields satisfy the interface.
- Generic classes are currently erased to `any` at runtime.

Field access and method calls use the class's canonical field layout. A method
call compiles to a direct call with the receiver as the hidden first argument.

## Enums

Simple enum:

```juno
enum Color { Red, Green, Blue }

const color = Color.Green;
switch (color) {
  case Color.Red: return 1;
  case Color.Green: return 2;
  default: return 3;
}
```

Variants are numbered in declaration order.

Payload enum:

```juno
enum Maybe { None, Some(number) }

const value = Maybe.Some(42);
const tag = value.tag;   // number
const payload = value.p0; // number
```

A payload variant is represented as a struct with a synthetic `tag` field and
`p0`, `p1`, ... payload fields. `match` can destructure a variant:

```juno
match (value) {
  case Maybe.Some(item): return item;
  case Maybe.None: return 0;
}
```

Payload bindings must be simple names. Read `.tag` and `.p0` directly when a
more complex condition is needed.

## Generics

```juno
type Box<T> = { value: T };
class Cell<T> {
  value: T;
  constructor(value: T) { this.value = value; }
}
```

Generic type aliases substitute concrete arguments. Generic function and class
type parameters are erased to `any` at runtime. Use concrete helper functions
when an operation needs a specific representation.
