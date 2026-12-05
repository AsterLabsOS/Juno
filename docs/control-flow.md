# Control Flow

## `if` / `else`

```juno
if (ready) {
  draw();
} else if (waiting) {
  wait();
} else {
  fail();
}
```

Parentheses around the condition are optional. Conditions must be `boolean`;
there is no implicit truthiness.

## `while`

```juno
while (i < 10) {
  i = i + 1;
}
```

## `do...while`

```juno
do {
  i = i + 1;
} while (i < 10);
```

The body always runs at least once. `continue` jumps to the condition check.

## `for`

```juno
for (let i = 0; i < 10; i = i + 1) {
  total = total + i;
}
```

All three header parts are optional:

```juno
for (;;) {
  break;
}
```

## `for...of`

```juno
for (const value of values) {
  total = total + value;
}
```

Arrays yield elements. Strings yield UTF-8 bytes as `number`. Maps yield a
two-element array `[key, value]`:

```juno
for (const [key, value] of map) {
  write(key);
  write(value);
}
```

The binding may be a destructuring pattern.

## `for...in`

```juno
for (const key in object) {
  write(key);
}
```

Objects use their static field set; maps yield their keys.

## Labels

```juno
outer: for (const row of rows) {
  for (const cell of row) {
    if (cell == target) {
      continue outer;
    }
    if (cell == stop) {
      break outer;
    }
  }
}
```

`break label` and `continue label` target the labelled loop or switch.

## `switch`

```juno
switch (value) {
  case 1:
    return "one";
  case 2:
    return "two";
  default:
    return "other";
}
```

Switch cases fall through unless they `break`, `return`, `throw`, or the switch
ends. Use `match` for no-fallthrough arms.

## `match`

```juno
match (status) {
  case "ready": {
    start();
  }
  case "waiting": {
    wait();
  }
  default: {
    fail();
  }
}
```

`match` accepts `:` or `=>` after an arm. An `=>` arm may be a block or a single
statement. Each arm jumps to the end; `break` is not required. Matching is value
equality, not a full pattern-matching engine.

## `break` and `continue`

`break` leaves the innermost loop or switch. `continue` continues the innermost
loop. Switch has its own break target but does not capture `continue`.

## `with`

```juno
with (point) {
  x = x + 1;
  write(`x=${x}`);
}
```

Inside the block, an unqualified name resolves to a field of the object when no
lexical binding exists. Closures created inside the block capture the with object,
so the same field resolution applies inside them too.

## `throw` / `try` / `catch` / `finally`

```juno
try {
  risky();
} catch (error) {
  write("failed");
} finally {
  cleanup();
}
```

`throw value` raises a value. `catch` binds the thrown value. `finally` runs on
the normal path, the caught path, and on return/break/continue that leaves the
protected region. A `return` inside `finally` overrides the original transfer.

## Blocks

A block introduces a scope. Consecutive statements execute in order.
