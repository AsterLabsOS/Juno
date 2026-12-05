# JSX

JSX lowers to the UI factory configured in `juno.json`.

```json
{
  "target": "aster",
  "ui": {
    "factory": "AsterUI.createElement",
    "fragment": "AsterUI.createFragment"
  }
}
```

## Elements

```juno
const view = <Panel title="Aster">
  <Text>Hello</Text>
  {message}
</Panel>;
```

An element lowers to a factory call shaped like:

```text
AsterUI.createElement(tag, props, children)
```

A self-closing element:

```juno
const button = <Button label="Save" disabled={saving} />;
```

## Fragments

```juno
const view = <>
  <Header />
  <Content />
</>;
```

A fragment lowers to:

```text
AsterUI.createFragment(children)
```

## Tags

A tag is passed to the factory as a value:

- If the tag names a top-level function, class, or imported function, the
  compiler passes a function reference.
- Otherwise it passes the tag name as a string, so the OS linker can resolve a
  registered component or intrinsic tag.

This lets projects define component functions in Juno and also use
linker-registered component names.

## Props

```juno
<Panel title="Aster" count={3} active />
```

- `title="Aster"` passes a string.
- `count={3}` passes an expression.
- `active` passes `true`.
- Props are passed to the target as a key/value array
  (`["title", value, "count", value, ...]`) to preserve names without runtime
  key enumeration.
- Spread props:

```juno
const extra = { title: "Aster", active: true };
const view = <Panel {...extra} />;
```

A spread must be an object expression. Object literals are expanded at compile
time; a typed object variable is expanded from its known fields.

## Children

Children may be text, `{expressions}`, or nested elements. Whitespace surrounding
text is trimmed.

```juno
<Text>Hello, {name}!</Text>
```

The target receives children as one managed array because AVM host imports have
a fixed arity. The source-level `...children` contract is preserved by the
factory convention:

```text
createElement(type, props, childrenArray)
createFragment(childrenArray)
```

## Linker boundary

Juno does not implement `AsterUI`. The Aster OS project supplies
`aster.ui/create_element` and `aster.ui/create_fragment` through its linker and
VM host table. The compiler emits imports for those symbols and records the
`ui.window` permission.

## No function-valued component registry

A tag that does not resolve to a Juno declaration is passed as a string. The
linker owns that name. If a component is defined in Juno, the compiler passes a
function reference; the linker or factory is responsible for invoking it.
