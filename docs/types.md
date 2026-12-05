# Types

Juno is structurally typed. There are no classes as types in the JavaScript
sense; a class also introduces a nominal instance type (see
[Classes and enums](classes-and-enums.md)).

## Primitive types

| Juno | Meaning | AVM representation |
|------|---------|--------------------|
| `number` | 32-bit signed integer | `i32` |
| `long` | 64-bit signed integer | `i64` |
| `float` | 64-bit float | `f64` |
| `boolean` | `true` / `false` | `bool` |
| `string` | UTF-8 text | managed string |
| `void` | no value | unit |
| `any` | dynamic escape hatch | any value |
| `null` | nullish reference | null reference |
| `undefined` | absent value | unit |

`number` is not an IEEE double. Use `float` for floating-point work. Legacy
spellings `Int`, `Long`, `Float`, `Bool`, `String`, and `Unit` are accepted for
existing Aster apps.

## Object types

```juno
type User = {
  id: number,
  name: string,
};

interface Named {
  name: string,
}
```

`interface` is an object type alias. A class can declare `implements Named`; the
compiler checks that its fields satisfy the interface.

`readonly` is enforced on class fields and object type fields. A class
constructor may initialize its readonly fields.

Object types are structural: any value with the required fields is assignable.

```juno
type Named = { name: string };

const user = { name: "Aster", id: 7 };
const named: Named = user; // allowed: extra fields are projected
```

Fields are canonicalised by name. Assignment to a narrower object creates a new
struct with the target field layout, so field indices remain stable.

## Optional fields

```juno
type Profile = {
  name: string,
  bio?: string,
};
```

An optional field may be omitted. Reading it produces `T | undefined`. Assigning
a value that may be `undefined` to a required field is an error.

## Intersections

`&` merges object field sets.

```juno
type Account = { id: number };
type User = Account & {
  username: string,
};
```

All intersection operands must resolve to object types. Duplicate fields must
have the same type.

## Unions

```juno
type Result = string | number | null;
```

`|` creates a union. A value is assignable to a union when it is assignable to
one member. A union is assignable to a target only when every member is
assignable to that target. Use `?.`, `??`, `switch`/`match`, or a type check to
narrow before using member-only operations.

`any` is assignable to and from every type. This is the dynamic escape hatch; it
does not insert runtime checks.

Union member access is allowed when every non-nullish member has the field and
the runtime layouts agree. Union values are normalised to the first object
member's layout, so use the common fields of the union rather than fields that
exist on only one variant.

`keyof T` produces the union of `T`'s field names as string literals:

```juno
type UserKey = keyof User; // "id" | "name"
```

## Arrays

```juno
const values: number[] = [1, 2, 3];
const names: Array<string> = ["a", "b"];
const matrix: number[][] = [[1, 2], [3, 4]];
```

`T[]` and `Array<T>` are equivalent. Arrays are invariant: assigning
`User[]` to `Animal[]` is an error even when `User` is structurally narrower.

Use `.length` and indexing:

```juno
const first = values[0];
const count = values.length;
values[0] = 10;
```

Arrays support spread:

```juno
const copy = [...values, 4, 5];
```

## Maps

```juno
const map = new Map<string, number>();
map.set("a", 1);
map.set("b", 2);

const value = map.get("a") ?? 0;
const has = map.has("b");
map.delete("b");
const size = map.size;
```

A map entry can also be read or written with `map[key]`.

## Function types

```juno
type Mapper = (value: number) => string;
let mapper: Mapper = (value: number): string => {
  return `value=${value}`;
};
```

Function values are closures. See [Closures and async](closures-async.md).

## Conditional, mapped, and template-literal types

```juno
type IsString<T> = T extends string ? number : boolean;

type User = { id: number, name: string };
type Flags = { [K in keyof User]: boolean };

type Route = `user-${string}`;
```

- Conditional types evaluate a concrete `extends` check.
- Mapped types expand a string-literal key union, commonly from `keyof`.
- Template-literal types match string literals against text and `${Type}`
  placeholders, including `${string}`, `${number}`, `${boolean}`, and
  string-literal placeholders.

## Type aliases

```juno
type Id = number;
type Pair<T> = { first: T, second: T };
type StringPair = Pair<string>;
```

Aliases can be generic. Type aliases cannot be recursive. Generic functions and
classes are monomorphised for concrete type arguments; type aliases with
concrete arguments are substituted.

## Assignability summary

- `any` accepts and provides everything.
- Object types are structural; extra fields are allowed and optional fields are
  respected.
- Arrays are invariant.
- Unions are checked member-wise.
- Classes and enums are nominal.
- String literals are assignable to `string`; `string` is also accepted where a
  string-literal union is expected, for compatibility with dynamic strings.
- There is no implicit numeric conversion (`number` to `float` requires an
  explicit conversion function).
