# Targets

Aster is the only compilation target in this build.

```text
aster   runtime avm1   memory TracingGc   permissions BlockingThread
```

## Aster

The target lives under `src/compilation/targets/aster/`:

- `mod.rs` exposes the target and the VM host catalogue.
- `codegen.rs` lowers Juno to AVM1.
- `src/avm/` vendors the module/package writer and the host-import catalogue.

`juno.json` selects the target:

```json
{ "target": "aster" }
```

## Memory

The target declares `TracingGc`. Juno source has no pointers, `new` for raw
memory, `alloc`, or `free`. Strings, objects, arrays, maps, closures, tasks, and
enum values are opaque managed references.

The current Aster bring-up heap may be append-only; collection is a VM milestone.
It does not change Juno source or bytecode. Existing packages become reclaimable
when the VM gains its collector.

Captured closure variables are boxed and shared. The outer function and every
closure that captures the binding read and write the same box.

## Permissions

The VM checks every host import on the calling process thread. A missing grant
blocks that thread while the trusted consent sheet is shown. The compiler records
the permission of each import and the manifest must declare it.

The compiler is not a security boundary. A function that is not backed by a VM
host import is not importable from the SDK.

## UI linker symbols

The Aster target reserves:

| Source path | VM interface | Method | Permission |
|-------------|--------------|--------|------------|
| `AsterUI.createElement` | `aster.ui` | `create_element` | `ui.window` |
| `AsterUI.createFragment` | `aster.ui` | `create_fragment` | `ui.window` |

`create_element` receives `(type, props, children)` and `create_fragment`
receives `(children)`. `props` is a key/value array; `children` is an array.
Juno does not implement these functions. The OS linker and VM host table supply
them.

## VM extension contract

Modules that use the newer language features require the following AVM
operations. The vendored ISA and assembler already emit them; the VM must
implement them before loading such a package.

### Nullish values

| Opcode | Semantics |
|--------|-----------|
| `ConstNull rd` | Write the null reference (`Ref(0)`) |
| `ConstUnit rd` | Write `Unit` (undefined) |
| `IsNullish rd, ra` | `true` for `Ref(0)` or `Unit` |
| `ToString rd, ra` | Convert any value to a managed string |

`ToString` is used by template literals.

### Maps

| Opcode | Semantics |
|--------|-----------|
| `MapNew rd` | Create an empty map |
| `MapGet rd, ra, rb` | Read `map[ra]` as `rb`; missing entries yield `Unit` |
| `MapSet rd, ra, rb` | Set `map[ra] = rb` |
| `MapHas rd, ra, rb` | Membership test |
| `MapDelete rd, ra, rb` | Remove a key and return whether it existed |
| `MapLen rd, ra` | Number of entries |
| `MapKeyAt rd, ra, rb` | Key at insertion index `rb` |
| `MapValueAt rd, ra, rb` | Value at insertion index `rb` |

Keys compare by value for primitives and strings, and by reference for objects.

### Arguments, defaults, and rest

| Opcode | Semantics |
|--------|-----------|
| `ArgCount rd` | Number of arguments in the current frame |
| `ArgAt rd, ra` | Argument at dynamic index `ra` |

The VM must allow a local or closure call whose argument count differs from the
signature parameter count:

- fewer arguments are allowed for trailing defaulted parameters;
- more arguments are allowed when the callee has a rest parameter.

The callee uses `ArgCount` and `ArgAt` to fill defaults and build the rest array.
`ArgCount` includes the implicit `this`/environment argument for methods and
closures.

### Closures and function values

| Opcode | Semantics |
|--------|-----------|
| `RefFunc rd, imm` | Create a closure over function index `imm` with no captures |
| `ClosureNew rd, ra, imm` | Create a closure over function index `imm` with environment array `ra` |
| `CallClosure rd, ra, rb` | Call closure `ra` with `rb` arguments from registers `0..rb-1` |
| `SpawnClosure rd, ra, rb` | Start closure `ra` as a task with `rb` arguments |

A closure object stores a function index and an environment array. `CallClosure`
passes the environment as the function's first argument; the user arguments
follow. `rd` receives the result.

A non-arrow function expression with dynamic `this` has a hidden `this`
parameter after the environment parameter. At the call site the receiver is
placed in register `0` before the user arguments, so the callee sees
`env, this, ...args`. Calling the value without a receiver passes `Unit`.

### Async and exceptions

| Opcode | Semantics |
|--------|-----------|
| `Spawn rd, imm, ra` | Start function `imm` as a task from registers `0..ra-1` |
| `Await rd, ra` | Await task `ra` and write its result |
| `Throw ra` | Raise the value in `ra` |
| `PushHandler imm` | Push a handler at the branch target `imm` |
| `PopHandler` | Pop the current handler |
| `CatchValue rd` | Write the value that triggered the active handler |

Handlers are per task. `Throw` unwinds to the nearest handler, stores the thrown
value, and jumps to the handler target. `CatchValue` retrieves it. `PopHandler`
removes a handler when its protected region finishes normally.

`PushHandler` carries a branch-relative immediate like `Jump`; add it to the
verifier's branch-target resolution (`is_branch`).

### Opcode numbers

| Opcode | Byte | Immediate |
|--------|------|-----------|
| `Throw` | `0x11` | none |
| `Spawn` | `0x12` | function index (`i32`) |
| `Await` | `0x13` | none |
| `ConstNull` | `0xB6` | none |
| `ConstUnit` | `0xB7` | none |
| `IsNullish` | `0xB8` | none |
| `ToString` | `0xB9` | none |
| `MapNew` | `0xBA` | none |
| `MapGet` | `0xBB` | none |
| `MapSet` | `0xBC` | none |
| `MapHas` | `0xBD` | none |
| `MapDelete` | `0xBE` | none |
| `MapLen` | `0xBF` | none |
| `MapKeyAt` | `0xC0` | none |
| `MapValueAt` | `0xC1` | none |
| `ArgCount` | `0xC2` | none |
| `RefFunc` | `0xC3` | function index (`i32`) |
| `ClosureNew` | `0xC4` | function index (`i32`) |
| `CallClosure` | `0xC5` | none |
| `PushHandler` | `0xC6` | branch offset (`i32`) |
| `PopHandler` | `0xC7` | none |
| `CatchValue` | `0xC8` | none |
| `SpawnClosure` | `0xC9` | none |
| `ArgAt` | `0xCA` | none |
| `I32Pow` | `0xCB` | none |
| `I64Pow` | `0xCC` | none |
| `F64Pow` | `0xCD` | none |
| `CancelTask` | `0xCE` | none |
| `IsTaskCancelled` | `0xCF` | none |

### Task cancellation

`CancelTask rd, ra` requests cancellation of task `ra` and writes whether the
request was accepted. `IsTaskCancelled rd, ra` reports whether cancellation was
requested. Cancellation is cooperative and per task:

- cancelling a completed task is a no-op and writes `false`;
- cancelling a pending task marks it cancelled and completes it with `Unit`;
  awaiting it yields `Unit` and does not run the body;
- cancelling a running task marks it, but the task finishes cooperatively; it can
  poll `isCancelled()` and return early;
- `Await` on a task that already finished yields its stored result.

## Call arity

The current VM enforces exact arity for local calls. Defaults and rest
parameters require the relaxed rule above. Packages that do not use them keep the
existing exact-arity behavior.

## Adding a host operation

1. Add the operation to the Aster VM host table.
2. Implement it in the Aster host.
3. Add the matching `extern function` to the SDK file.
4. Declare the permission in the manifest.
5. Update `src/avm/abi.rs` in this repository.

The fixture SDK test fails if a declaration and the target table drift apart.
