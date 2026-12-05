# Collections

## Arrays

```juno
const values = [1, 2, 3];
const mixed = [1, "two", true]; // any[]
```

Element types are inferred. If the elements differ, the literal type is `any[]`.

Access, write, and length:

```juno
const first = values[0];
values[1] = 10;
const count = values.length;
```

Spread copies elements:

```juno
const combined = [...values, 4, 5];
const copy = [...values];
```

Spread works with a runtime array; the generated code computes the destination
length and copies each element.

## Objects

```juno
const user = {
  id: 7,
  name: "Aster",
  tags: ["os", "vm"]
};
```

Object literals support shorthand:

```juno
const name = "Aster";
const user = { name };
```

and spreads:

```juno
const base = { id: 7, name: "Aster" };
const admin = { ...base, role: "admin" };
```

A spread value may be any expression with a known object type. The compiler
copies the known fields at compile time; runtime key enumeration is not needed.

## Property access

```juno
user.name
user["name"]
```

Field names are resolved against the static type. `any` values cannot be
accessed without narrowing.

## Maps

```juno
const map = new Map<string, number>();
map.set("a", 1);
map.set("b", 2);

map.get("a");    // number | undefined
map.has("a");    // boolean
map.delete("a"); // boolean
map.size;        // number
```

Index syntax is equivalent:

```juno
map["a"] = 3;
const value = map["a"];
```

Iteration yields `[key, value]` arrays.

`delete` removes a map entry and returns whether it existed. On an object field
it sets the slot to `undefined`, and on an array it sets the element to
`undefined`:

```juno
const removed = delete map["a"];
delete user.nickname;
delete values[2];
```

## Destructuring

Object:

```juno
const { id, name } = user;
const { name: displayName } = user;
const { id, ...rest } = user;
```

Array:

```juno
const [first, second] = values;
const [head, ...tail] = values;
```

Nested patterns are supported.

## `length` and object fields

`.length` reads the string or array length. An object may define its own field
named `length`; field lookup takes precedence for non-array, non-string values.

## Equality

Array and object `==` compares references. Compare fields explicitly when value
equality is required.
