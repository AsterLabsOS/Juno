//! Deterministic assembler used by tests and the development fixture.
//!
//! This is not a compiler and it is never linked into the kernel runtime. It
//! exists so the VM can be exercised with readable, hand-written AVM1 modules.

use crate::avm::format::{
    FuncType, MAGIC, Module, NO_ENTRY, Type, TypeDef, VERSION_MAJOR, VERSION_MINOR,
};
use crate::avm::isa::Op;
use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

pub struct Assembler {
    code: Vec<u8>,
    labels: BTreeMap<String, usize>,
    fixups: Vec<(usize, String)>,
    data: Vec<u8>,
    strings: BTreeMap<String, (u32, u32)>,
}

impl Default for Assembler {
    fn default() -> Self {
        Self::new()
    }
}

impl Assembler {
    pub fn new() -> Self {
        Self {
            code: Vec::new(),
            labels: BTreeMap::new(),
            fixups: Vec::new(),
            data: Vec::new(),
            strings: BTreeMap::new(),
        }
    }

    pub fn label(&mut self, name: &str) {
        self.labels.insert(name.to_string(), self.code.len());
    }

    /// Append bytes to the module's linear-memory initial data and return the
    /// offset. The caller is responsible for using a length that covers the
    /// object.
    pub fn bytes(&mut self, bytes: &[u8]) -> u32 {
        let offset = self.data.len() as u32;
        self.data.extend_from_slice(bytes);
        offset
    }

    pub fn string(&mut self, text: &str) -> (u32, u32) {
        if let Some(existing) = self.strings.get(text) {
            return *existing;
        }
        let offset = self.data.len() as u32;
        self.data.extend_from_slice(text.as_bytes());
        let value = (offset, text.len() as u32);
        self.strings.insert(text.to_string(), value);
        value
    }

    fn op(&mut self, op: Op, rd: u8, ra: u8, rb: u8, rc: u8) {
        let word = ((op as u32) << 24)
            | (((rd as u32) & 0x3F) << 18)
            | (((ra as u32) & 0x3F) << 12)
            | (((rb as u32) & 0x3F) << 6)
            | ((rc as u32) & 0x3F);
        self.code.extend_from_slice(&word.to_le_bytes());
    }

    fn imm(&mut self, value: &[u8]) {
        self.code.extend_from_slice(value);
    }

    pub fn simple(&mut self, op: Op) {
        self.op(op, 0, 0, 0, 0);
    }

    pub fn reg(&mut self, op: Op, rd: u8, ra: u8) {
        self.op(op, rd, ra, 0, 0);
    }

    pub fn reg3(&mut self, op: Op, rd: u8, ra: u8, rb: u8) {
        self.op(op, rd, ra, rb, 0);
    }

    pub fn select(&mut self, rd: u8, condition: u8, if_true: u8, if_false: u8) {
        self.op(Op::Select, rd, condition, if_true, if_false);
    }

    pub fn const_i32(&mut self, rd: u8, value: i32) {
        self.op(Op::ConstI32, rd, 0, 0, 0);
        self.imm(&value.to_le_bytes());
    }

    pub fn const_i64(&mut self, rd: u8, value: i64) {
        self.op(Op::ConstI64, rd, 0, 0, 0);
        self.imm(&value.to_le_bytes());
    }

    pub fn const_f32(&mut self, rd: u8, value: f32) {
        self.op(Op::ConstF32, rd, 0, 0, 0);
        self.imm(&value.to_bits().to_le_bytes());
    }

    pub fn const_f64(&mut self, rd: u8, value: f64) {
        self.op(Op::ConstF64, rd, 0, 0, 0);
        self.imm(&value.to_bits().to_le_bytes());
    }

    pub fn jump(&mut self, label: &str) {
        self.op(Op::Jump, 0, 0, 0, 0);
        let position = self.code.len();
        self.imm(&0i32.to_le_bytes());
        self.fixups.push((position, label.to_string()));
    }

    pub fn br_if(&mut self, condition: u8, label: &str) {
        self.op(Op::BrIf, 0, condition, 0, 0);
        let position = self.code.len();
        self.imm(&0i32.to_le_bytes());
        self.fixups.push((position, label.to_string()));
    }

    pub fn br_if_not(&mut self, condition: u8, label: &str) {
        self.op(Op::BrIfNot, 0, condition, 0, 0);
        let position = self.code.len();
        self.imm(&0i32.to_le_bytes());
        self.fixups.push((position, label.to_string()));
    }

    pub fn call(&mut self, function: u32, argc: u8) {
        self.op(Op::Call, 0, argc, 0, 0);
        self.imm(&(function as i32).to_le_bytes());
    }

    pub fn call_import(&mut self, import: u32, argc: u8) {
        self.op(Op::CallImport, 0, argc, 0, 0);
        self.imm(&(import as i32).to_le_bytes());
    }

    pub fn ret(&mut self) {
        self.simple(Op::Ret);
    }

    pub fn mem_load(&mut self, op: Op, rd: u8, base: u8, offset: i32) {
        self.op(op, rd, base, 0, 0);
        self.imm(&offset.to_le_bytes());
    }

    pub fn mem_store(&mut self, op: Op, base: u8, value: u8, offset: i32) {
        self.op(op, base, value, 0, 0);
        self.imm(&offset.to_le_bytes());
    }

    pub fn struct_new(&mut self, rd: u8, type_index: u32) {
        self.op(Op::StructNew, rd, 0, 0, 0);
        self.imm(&(type_index as i32).to_le_bytes());
    }

    pub fn array_new(&mut self, rd: u8, length: u8, type_index: u32) {
        self.op(Op::ArrayNew, rd, length, 0, 0);
        self.imm(&(type_index as i32).to_le_bytes());
    }

    pub fn string_new(&mut self, rd: u8, address: u8, length: u8) {
        self.op(Op::StringNew, rd, address, length, 0);
    }

    pub fn struct_get(&mut self, dest: u8, object: u8, field: u16) {
        self.op(Op::StructGet, dest, object, 0, 0);
        self.imm(&field.to_le_bytes());
    }

    pub fn struct_set(&mut self, object: u8, value: u8, field: u16) {
        self.op(Op::StructSet, object, value, 0, 0);
        self.imm(&field.to_le_bytes());
    }

    pub fn array_get(&mut self, dest: u8, array: u8, index: u8) {
        self.op(Op::ArrayGet, dest, array, index, 0);
    }

    pub fn array_set(&mut self, array: u8, index: u8, value: u8) {
        self.op(Op::ArraySet, array, index, value, 0);
    }

    pub fn array_len(&mut self, dest: u8, array: u8) {
        self.op(Op::ArrayLen, dest, array, 0, 0);
    }

    /// Append one value and return the new length in `dest`.
    pub fn array_push(&mut self, dest: u8, array: u8, value: u8) {
        self.op(Op::ArrayPush, dest, array, value, 0);
    }

    /// Remove and return the last value (or unit when empty).
    pub fn array_pop(&mut self, dest: u8, array: u8) {
        self.op(Op::ArrayPop, dest, array, 0, 0);
    }

    /// Remove and return the first value (or unit when empty).
    pub fn array_shift(&mut self, dest: u8, array: u8) {
        self.op(Op::ArrayShift, dest, array, 0, 0);
    }

    /// Insert one value at the front and return the new length in `dest`.
    pub fn array_unshift(&mut self, dest: u8, array: u8, value: u8) {
        self.op(Op::ArrayUnshift, dest, array, value, 0);
    }

    pub fn string_len(&mut self, dest: u8, string: u8) {
        self.op(Op::StringLen, dest, string, 0, 0);
    }

    /// Copy the byte range `[start, end)` of `string` into `dest`.
    pub fn string_slice(&mut self, dest: u8, string: u8, start: u8, end: u8) {
        self.op(Op::StringSlice, dest, string, start, end);
    }

    pub fn trap(&mut self, code: u16) {
        self.op(Op::Trap, 0, 0, 0, 0);
        self.imm(&code.to_le_bytes());
    }

    pub fn const_null(&mut self, rd: u8) {
        self.op(Op::ConstNull, rd, 0, 0, 0);
    }

    pub fn const_unit(&mut self, rd: u8) {
        self.op(Op::ConstUnit, rd, 0, 0, 0);
    }

    pub fn is_nullish(&mut self, dest: u8, value: u8) {
        self.op(Op::IsNullish, dest, value, 0, 0);
    }

    pub fn to_string(&mut self, dest: u8, value: u8) {
        self.op(Op::ToString, dest, value, 0, 0);
    }

    pub fn map_new(&mut self, dest: u8) {
        self.op(Op::MapNew, dest, 0, 0, 0);
    }

    pub fn map_get(&mut self, dest: u8, map: u8, key: u8) {
        self.op(Op::MapGet, dest, map, key, 0);
    }

    pub fn map_set(&mut self, map: u8, key: u8, value: u8) {
        self.op(Op::MapSet, map, key, value, 0);
    }

    pub fn map_has(&mut self, dest: u8, map: u8, key: u8) {
        self.op(Op::MapHas, dest, map, key, 0);
    }

    pub fn map_delete(&mut self, dest: u8, map: u8, key: u8) {
        self.op(Op::MapDelete, dest, map, key, 0);
    }

    pub fn map_len(&mut self, dest: u8, map: u8) {
        self.op(Op::MapLen, dest, map, 0, 0);
    }

    pub fn map_key_at(&mut self, dest: u8, map: u8, index: u8) {
        self.op(Op::MapKeyAt, dest, map, index, 0);
    }

    pub fn map_value_at(&mut self, dest: u8, map: u8, index: u8) {
        self.op(Op::MapValueAt, dest, map, index, 0);
    }

    pub fn arg_count(&mut self, dest: u8) {
        self.op(Op::ArgCount, dest, 0, 0, 0);
    }

    pub fn arg_at(&mut self, dest: u8, index: u8) {
        self.op(Op::ArgAt, dest, index, 0, 0);
    }

    pub fn ref_func(&mut self, dest: u8, function: u32) {
        self.op(Op::RefFunc, dest, 0, 0, 0);
        self.imm(&(function as i32).to_le_bytes());
    }

    pub fn closure_new(&mut self, dest: u8, env: u8, function: u32) {
        self.op(Op::ClosureNew, dest, env, 0, 0);
        self.imm(&(function as i32).to_le_bytes());
    }

    pub fn call_closure(&mut self, dest: u8, closure: u8, argc: u8) {
        self.op(Op::CallClosure, dest, closure, argc, 0);
    }

    pub fn spawn_closure(&mut self, dest: u8, closure: u8, argc: u8) {
        self.op(Op::SpawnClosure, dest, closure, argc, 0);
    }

    pub fn cancel_task(&mut self, dest: u8, task: u8) {
        self.op(Op::CancelTask, dest, task, 0, 0);
    }

    pub fn is_task_cancelled(&mut self, dest: u8, task: u8) {
        self.op(Op::IsTaskCancelled, dest, task, 0, 0);
    }

    pub fn push_handler(&mut self, label: &str) {
        self.op(Op::PushHandler, 0, 0, 0, 0);
        let position = self.code.len();
        self.imm(&0i32.to_le_bytes());
        self.fixups.push((position, label.to_string()));
    }

    pub fn pop_handler(&mut self) {
        self.simple(Op::PopHandler);
    }

    pub fn catch_value(&mut self, dest: u8) {
        self.op(Op::CatchValue, dest, 0, 0, 0);
    }

    pub fn throw(&mut self, value: u8) {
        self.op(Op::Throw, 0, value, 0, 0);
    }

    pub fn spawn(&mut self, dest: u8, function: u32, argc: u8) {
        self.op(Op::Spawn, dest, argc, 0, 0);
        self.imm(&(function as i32).to_le_bytes());
    }

    pub fn await_value(&mut self, dest: u8, task: u8) {
        self.op(Op::Await, dest, task, 0, 0);
    }

    /// Finish the function and return `(code, data)`.
    pub fn finish(mut self) -> (Vec<u8>, Vec<u8>) {
        for (position, label) in &self.fixups {
            let target = *self
                .labels
                .get(label)
                .unwrap_or_else(|| panic!("undefined label {label}"));
            let next = position + 4;
            let relative = target as i64 - next as i64;
            let bytes = (relative as i32).to_le_bytes();
            self.code[*position..*position + 4].copy_from_slice(&bytes);
        }
        (self.code, self.data)
    }
}

pub struct ModuleBuilder {
    types: Vec<TypeDef>,
    imports: Vec<(String, String, u32, u8)>,
    functions: Vec<(u32, u16)>,
    exports: Vec<(String, u32)>,
    codes: Vec<Option<Vec<u8>>>,
    data: Vec<(u32, Vec<u8>)>,
    memory: (u32, u32),
    flags: u32,
}

impl Default for ModuleBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl ModuleBuilder {
    pub fn new() -> Self {
        Self {
            types: Vec::new(),
            imports: Vec::new(),
            functions: Vec::new(),
            exports: Vec::new(),
            codes: Vec::new(),
            data: Vec::new(),
            memory: (0, 0),
            flags: 0,
        }
    }

    /// Mark this module as using the Juno managed object heap.
    pub fn managed_heap(&mut self) {
        self.flags |= crate::avm::format::FLAG_MANAGED_HEAP;
    }

    pub fn type_function(&mut self, params: &[Type], result: Option<Type>) -> u32 {
        self.types.push(TypeDef::Function(FuncType {
            params: params.to_vec(),
            result,
        }));
        self.types.len() as u32 - 1
    }

    pub fn type_struct(&mut self, fields: &[Type]) -> u32 {
        self.types.push(TypeDef::Struct(fields.to_vec()));
        self.types.len() as u32 - 1
    }

    pub fn import(&mut self, interface: &str, method: &str, type_index: u32, kind: u8) -> u32 {
        self.imports
            .push((interface.to_string(), method.to_string(), type_index, kind));
        self.imports.len() as u32 - 1
    }

    pub fn function(&mut self, type_index: u32, registers: u16) -> u32 {
        self.functions.push((type_index, registers));
        self.codes.push(None);
        self.functions.len() as u32 - 1
    }

    pub fn code(&mut self, function: u32, code: Vec<u8>) {
        self.codes[function as usize] = Some(code);
    }

    pub fn export(&mut self, name: &str, function: u32) {
        self.exports.push((name.to_string(), function));
    }

    pub fn memory(&mut self, initial_pages: u32, max_pages: u32) {
        self.memory = (initial_pages, max_pages);
    }

    pub fn data(&mut self, data: Vec<u8>) {
        if !data.is_empty() {
            self.data.push((0, data));
        }
    }

    pub fn data_at(&mut self, offset: u32, data: Vec<u8>) {
        self.data.push((offset, data));
    }

    pub fn build(self) -> Vec<u8> {
        let mut sections: Vec<(u8, Vec<u8>)> = Vec::new();

        if !self.types.is_empty() {
            let mut bytes = Vec::new();
            put_u32(&mut bytes, self.types.len() as u32);
            for ty in &self.types {
                match ty {
                    TypeDef::Function(signature) => {
                        bytes.push(0x60);
                        put_u32(&mut bytes, signature.params.len() as u32);
                        for param in &signature.params {
                            put_type(&mut bytes, param);
                        }
                        match &signature.result {
                            Some(result) => {
                                put_u32(&mut bytes, 1);
                                put_type(&mut bytes, result);
                            }
                            None => put_u32(&mut bytes, 0),
                        }
                    }
                    TypeDef::Struct(fields) => {
                        bytes.push(0x5F);
                        put_u32(&mut bytes, fields.len() as u32);
                        for field in fields {
                            put_type(&mut bytes, field);
                        }
                    }
                }
            }
            sections.push((0, bytes));
        }

        if !self.imports.is_empty() {
            let mut bytes = Vec::new();
            put_u32(&mut bytes, self.imports.len() as u32);
            for (interface, method, type_index, kind) in &self.imports {
                put_string(&mut bytes, interface);
                put_string(&mut bytes, method);
                put_u32(&mut bytes, *type_index);
                bytes.push(*kind);
                bytes.extend_from_slice(&[0, 0, 0]);
            }
            sections.push((1, bytes));
        }

        if !self.functions.is_empty() {
            let mut bytes = Vec::new();
            put_u32(&mut bytes, self.functions.len() as u32);
            for (type_index, registers) in &self.functions {
                put_u32(&mut bytes, *type_index);
                put_u16(&mut bytes, *registers);
                put_u16(&mut bytes, 0);
            }
            sections.push((2, bytes));
        }

        if !self.exports.is_empty() {
            let mut bytes = Vec::new();
            put_u32(&mut bytes, self.exports.len() as u32);
            for (name, function) in &self.exports {
                put_string(&mut bytes, name);
                put_u32(&mut bytes, *function);
            }
            sections.push((3, bytes));
        }

        {
            let mut bytes = Vec::new();
            put_u32(&mut bytes, self.codes.len() as u32);
            for (index, code) in self.codes.iter().enumerate() {
                let code = code
                    .as_ref()
                    .unwrap_or_else(|| panic!("function {index} has no code"));
                put_u32(&mut bytes, code.len() as u32);
                bytes.extend_from_slice(code);
            }
            sections.push((4, bytes));
        }

        if !self.data.is_empty() {
            let mut bytes = Vec::new();
            put_u32(&mut bytes, self.data.len() as u32);
            for (offset, data) in &self.data {
                put_u32(&mut bytes, *offset);
                put_u32(&mut bytes, data.len() as u32);
                bytes.extend_from_slice(data);
            }
            sections.push((5, bytes));
        }

        {
            let mut bytes = Vec::new();
            put_u32(&mut bytes, self.memory.0);
            put_u32(&mut bytes, self.memory.1);
            sections.push((6, bytes));
        }

        let table_size = 32 + sections.len() * 12;
        let mut file = Vec::new();
        file.extend_from_slice(MAGIC);
        put_u16(&mut file, VERSION_MAJOR);
        put_u16(&mut file, VERSION_MINOR);
        put_u32(&mut file, self.flags);
        put_u32(&mut file, sections.len() as u32);
        put_u64(&mut file, 0); // patched
        put_u32(&mut file, NO_ENTRY);
        put_u32(&mut file, 0);

        let mut data_start = table_size;
        for (id, bytes) in &sections {
            while !data_start.is_multiple_of(4) {
                data_start += 1;
            }
            put_u8(&mut file, *id);
            put_u8(&mut file, 0);
            put_u16(&mut file, 0);
            put_u32(&mut file, data_start as u32);
            put_u32(&mut file, bytes.len() as u32);
            data_start += bytes.len();
        }
        while file.len() % 4 != 0 {
            file.push(0);
        }
        for (_, bytes) in &sections {
            while file.len() % 4 != 0 {
                file.push(0);
            }
            file.extend_from_slice(bytes);
        }
        let size = file.len() as u64;
        file[16..24].copy_from_slice(&size.to_le_bytes());
        file
    }
}

/// Build and parse a module in one step. Used by tests.
pub fn parse(builder: ModuleBuilder) -> Module {
    let bytes = builder.build();
    Module::parse(&bytes).expect("assembled module must verify")
}

fn put_type(bytes: &mut Vec<u8>, ty: &Type) {
    match ty {
        Type::I32 => bytes.push(0x00),
        Type::I64 => bytes.push(0x01),
        Type::F32 => bytes.push(0x02),
        Type::F64 => bytes.push(0x03),
        Type::Bool => bytes.push(0x04),
        Type::Unit => bytes.push(0x05),
        Type::AnyRef => bytes.push(0x06),
        Type::Ref(index) => {
            bytes.push(0x07);
            put_u32(bytes, *index);
        }
        Type::Cap(index) => {
            bytes.push(0x08);
            put_u32(bytes, *index);
        }
        Type::Task(index) => {
            bytes.push(0x09);
            put_u32(bytes, *index);
        }
        Type::Array(index) => {
            bytes.push(0x0A);
            put_u32(bytes, *index);
        }
        Type::Map(key, value) => {
            bytes.push(0x0B);
            put_u32(bytes, *key);
            put_u32(bytes, *value);
        }
        Type::Function(index) => {
            bytes.push(0x0C);
            put_u32(bytes, *index);
        }
        Type::String => bytes.push(0x0D),
        Type::Bytes => bytes.push(0x0E),
        Type::Null => bytes.push(0x0F),
    }
}

fn put_string(bytes: &mut Vec<u8>, value: &str) {
    put_u32(bytes, value.len() as u32);
    bytes.extend_from_slice(value.as_bytes());
}

fn put_u8(bytes: &mut Vec<u8>, value: u8) {
    bytes.push(value);
}

fn put_u16(bytes: &mut Vec<u8>, value: u16) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

fn put_u32(bytes: &mut Vec<u8>, value: u32) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

fn put_u64(bytes: &mut Vec<u8>, value: u64) {
    bytes.extend_from_slice(&value.to_le_bytes());
}
