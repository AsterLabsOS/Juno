# Operators

## Arithmetic

```juno
a + b
a - b
a * b
a / b
a % b
a ** b
```

Operands must have the same type. There is no implicit coercion. `+` on two
strings concatenates. `%` is not defined for `float`. `**` is exponentiation and
is right-associative (`2 ** 3 ** 2` is `2 ** 9`). Division by zero traps in the
VM.

## Bitwise

```juno
a & b     // and
a | b     // or
a ^ b     // xor
~a        // bitwise not
a << b    // shift left
a >> b    // arithmetic shift right
a >>> b   // logical shift right
```

Bitwise operators require `number` or `long` operands.

## Comparison

```juno
a == b
a != b
a < b
a <= b
a > b
a >= b
```

Ordering comparisons are defined for numeric types. Equality is defined for
numbers, longs, floats, booleans, strings, references, classes, enums, and maps.
Reference equality compares object identity. Use a structural comparison helper
when you need value equality for objects.

## Logical

```juno
a && b
a || b
!a
```

Logical operands must be `boolean`. Both operators short-circuit.

## Nullish

```juno
value ?? fallback
```

Returns the left side unless it is `null` or `undefined`.

Optional chaining:

```juno
user?.name
user?.["name"]
callback?.()
```

An optional chain short-circuits the rest of the chain when the base is nullish.

A non-null assertion removes `null` and `undefined` from the static type:

```juno
const value: number = maybeNumber!;
```

It is a compile-time assertion only; accessing a nullish runtime value still
traps.

## Ternary

```juno
const label = ready ? "ready" : "waiting";
```

Only the selected branch is evaluated. The result type is the common type of the
branches, or a union when they differ.

## Compound assignment

```juno
a += b;
a -= b;
a *= b;
a /= b;
a %= b;
a &= b;
a |= b;
a ^= b;
a <<= b;
a >>= b;
a >>>= b;
a **= b;
a ??= b;
a &&= b;
a ||= b;
```

The target is evaluated once. `??=` writes the right side only when the current
value is nullish. `&&=` writes only when the current value is truthy, and `||=`
writes only when it is falsy.

## Increment and decrement

```juno
a++;
++a;
a--;
--a;
```

Postfix returns the old value; prefix returns the new value. The target must be a
mutable variable, field, array element, or map entry with a numeric type.

## Operator overloading

Classes can define `operator` methods:

```juno
class Vec {
  x: number;
  constructor(x: number) { this.x = x; }

  operator +(other: Vec): Vec { return new Vec(this.x + other.x); }
  operator -(other: Vec): Vec { return new Vec(this.x - other.x); }
  operator ==(other: Vec): boolean { return this.x == other.x; }
  operator -(): Vec { return new Vec(0 - this.x); }
}
```

- Binary `+ - * / % ** & | ^ << >> >>> == != < <= > >=` dispatch to the matching
  `operator` method when the left operand is a class value.
- `operator !`, `operator ~`, and zero-parameter `operator -` define unary
  operators.
- `!=` uses `operator !=` when declared, otherwise it negates `operator ==`.
- `>`, `>=`, and `<=` fall back to `operator <` when the corresponding operator
  method is absent.
- The method receives the right operand as its only parameter.

Index access and assignment can be overloaded:

```juno
class Grid {
  values: number[];
  constructor() { this.values = [1, 2, 3]; }
  operator [](index: number): number { return this.values[index]; }
  operator []=(index: number, value: number): void {
    this.values[index] = value;
  }
}
```

`operator []` receives the index; `operator []=` receives the index and the new
value. Compound assignment reads through `operator []` and writes through
`operator []=`.
- Index and assignment operators are not overloaded.

## Precedence

From lowest to highest:

1. `?:`
2. `??`
3. `||`
4. `&&`
5. `|`
6. `^`
7. `&`
8. `==`, `!=`
9. `<`, `<=`, `>`, `>=`
10. `<<`, `>>`, `>>>`
11. `+`, `-`
12. `*`, `/`, `%`
13. `**` (right-associative)
14. unary `-`, `!`, `~`, `await`, `++`, `--`
15. member access, indexing, calls, non-null `!`

Use parentheses when in doubt.
