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
- Constructors run after field defaults.
- Methods receive `this` implicitly.
- `new` returns the instance.
- Classes are nominal: two classes with identical fields are not the same type.
- Inheritance with `extends` merges base fields and methods. Calling `super`
  explicitly is not implemented yet; a derived class should initialize its own
  state.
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
`p0`, `p1`, ... payload fields. The compiler does not yet destructure a variant
by pattern; match on `.tag` and read payload fields.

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
