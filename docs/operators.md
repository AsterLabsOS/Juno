# Operators

## Arithmetic

```juno
a + b
a - b
a * b
a / b
a % b
```

Operands must have the same type. There is no implicit coercion. `+` on two
strings concatenates. `%` is not defined for `float`. Division by zero traps in
the VM.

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
```

The target is evaluated once.

## Increment and decrement

```juno
a++;
++a;
a--;
--a;
```

Postfix returns the old value; prefix returns the new value. The target must be a
mutable variable, field, array element, or map entry with a numeric type.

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
13. unary `-`, `!`, `~`, `await`, `++`, `--`
14. member access, indexing, calls

Use parentheses when in doubt.
