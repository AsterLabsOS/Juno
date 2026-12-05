//! AVM1 module container, section parsing, and structural verification.

use crate::avm::isa::{DecodeError, Instr, decode};
use alloc::string::{String, ToString};
use alloc::vec::Vec;

pub const MAGIC: &[u8; 4] = b"AVM1";
pub const VERSION_MAJOR: u16 = 1;
pub const VERSION_MINOR: u16 = 0;
pub const NO_ENTRY: u32 = u32::MAX;
/// The module uses the Juno managed object heap and its collector.
pub const FLAG_MANAGED_HEAP: u32 = 0x08;

const MAX_SECTIONS: usize = 64;
const MAX_TYPES: usize = 65_535;
const MAX_FUNCTIONS: usize = 65_535;
const MAX_IMPORTS: usize = 4_096;
const MAX_EXPORTS: usize = 4_096;
const MAX_REGISTERS: u32 = 64;
const MAX_PAGES: u32 = 65_536;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Type {
    I32,
    I64,
    F32,
    F64,
    Bool,
    Unit,
    AnyRef,
    String,
    Bytes,
    Null,
    Ref(u32),
    Cap(u32),
    Task(u32),
    Array(u32),
    Map(u32, u32),
    Function(u32),
}

#[derive(Clone, Debug)]
pub struct FuncType {
    pub params: Vec<Type>,
    pub result: Option<Type>,
}

#[derive(Clone, Debug)]
pub enum TypeDef {
    Function(FuncType),
    Struct(Vec<Type>),
}

#[derive(Clone, Debug)]
pub struct ImportDecl {
    pub interface: String,
    pub method: String,
    pub type_index: u32,
    pub kind: u8,
}

#[derive(Clone, Debug)]
pub struct FuncDecl {
    pub type_index: u32,
    pub registers: u16,
}

#[derive(Clone, Debug)]
pub struct ExportDecl {
    pub name: String,
    pub function: u32,
}

#[derive(Clone, Debug)]
pub struct DataSegment {
    pub offset: u32,
    pub bytes: Vec<u8>,
}

#[derive(Debug)]
pub struct Module {
    pub types: Vec<TypeDef>,
    pub imports: Vec<ImportDecl>,
    pub functions: Vec<FuncDecl>,
    pub exports: Vec<ExportDecl>,
    pub codes: Vec<Vec<Instr>>,
    pub data: Vec<DataSegment>,
    pub memory_initial_pages: u32,
    pub memory_max_pages: u32,
    /// Managed (Juno) object heap versus a foreign runtime's own memory.
    pub managed_heap: bool,
    pub entry_function: Option<u32>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ModuleError {
    TooSmall,
    BadMagic,
    BadVersion(u16),
    UnsupportedFlags(u32),
    TooManySections,
    SectionOutOfBounds,
    DuplicateSection(u8),
    BadSection,
    BadUtf8,
    TooManyTypes,
    TooManyFunctions,
    TooManyImports,
    TooManyExports,
    TooManyRegisters,
    BadTypeIndex(u32),
    BadFunctionIndex(u32),
    BadImportIndex(u32),
    BadExport,
    BadEntry(u32),
    BadMemory(u32, u32),
    DataOutOfBounds,
    UnsupportedType(u8),
    UnsupportedImportKind(u8),
    UnknownImport(String, String),
    Decode(DecodeError),
    DuplicateExport(String),
    FunctionCodeMismatch,
    NoMain,
    BadMainSignature,
}

struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    fn take(&mut self, count: usize) -> Result<&'a [u8], ModuleError> {
        let end = self.at.checked_add(count).ok_or(ModuleError::BadSection)?;
        if end > self.bytes.len() {
            return Err(ModuleError::BadSection);
        }
        let slice = &self.bytes[self.at..end];
        self.at = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, ModuleError> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, ModuleError> {
        let bytes = self.take(2)?;
        Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    fn u32(&mut self) -> Result<u32, ModuleError> {
        let bytes = self.take(4)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn string(&mut self) -> Result<String, ModuleError> {
        let len = self.u32()? as usize;
        let bytes = self.take(len)?;
        core::str::from_utf8(bytes)
            .map(|value| value.to_string())
            .map_err(|_| ModuleError::BadUtf8)
    }

    fn type_ref(&mut self) -> Result<Type, ModuleError> {
        let tag = self.u8()?;
        Ok(match tag {
            0x00 => Type::I32,
            0x01 => Type::I64,
            0x02 => Type::F32,
            0x03 => Type::F64,
            0x04 => Type::Bool,
            0x05 => Type::Unit,
            0x06 => Type::AnyRef,
            0x07 => Type::Ref(self.u32()?),
            0x08 => Type::Cap(self.u32()?),
            0x09 => Type::Task(self.u32()?),
            0x0A => Type::Array(self.u32()?),
            0x0B => Type::Map(self.u32()?, self.u32()?),
            0x0C => Type::Function(self.u32()?),
            0x0D => Type::String,
            0x0E => Type::Bytes,
            0x0F => Type::Null,
            other => return Err(ModuleError::UnsupportedType(other)),
        })
    }
}

struct Section<'a> {
    id: u8,
    bytes: &'a [u8],
}

impl Module {
    pub fn parse(bytes: &[u8]) -> Result<Self, ModuleError> {
        if bytes.len() < 32 {
            return Err(ModuleError::TooSmall);
        }
        if &bytes[0..4] != MAGIC {
            return Err(ModuleError::BadMagic);
        }
        let version_major = u16::from_le_bytes([bytes[4], bytes[5]]);
        let _version_minor = u16::from_le_bytes([bytes[6], bytes[7]]);
        if version_major != VERSION_MAJOR {
            return Err(ModuleError::BadVersion(version_major));
        }
        let flags = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
        if flags & !0x0F != 0 || flags & 0x10 != 0 {
            return Err(ModuleError::UnsupportedFlags(flags));
        }
        let managed_heap = flags & FLAG_MANAGED_HEAP != 0;
        let section_count =
            u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
        if section_count > MAX_SECTIONS {
            return Err(ModuleError::TooManySections);
        }
        let declared_size = u64::from_le_bytes([
            bytes[16], bytes[17], bytes[18], bytes[19], bytes[20], bytes[21], bytes[22], bytes[23],
        ]);
        if declared_size != bytes.len() as u64 {
            return Err(ModuleError::BadSection);
        }
        let entry_raw = u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]);
        let table_end = 32usize
            .checked_add(section_count.saturating_mul(12))
            .ok_or(ModuleError::BadSection)?;
        if table_end > bytes.len() {
            return Err(ModuleError::SectionOutOfBounds);
        }

        let mut sections: Vec<Section<'_>> = Vec::new();
        for index in 0..section_count {
            let at = 32 + index * 12;
            let id = bytes[at];
            let _flags = bytes[at + 1];
            let _reserved = u16::from_le_bytes([bytes[at + 2], bytes[at + 3]]);
            let offset =
                u32::from_le_bytes([bytes[at + 4], bytes[at + 5], bytes[at + 6], bytes[at + 7]])
                    as usize;
            let size =
                u32::from_le_bytes([bytes[at + 8], bytes[at + 9], bytes[at + 10], bytes[at + 11]])
                    as usize;
            let end = offset.checked_add(size).ok_or(ModuleError::BadSection)?;
            if offset < table_end || end > bytes.len() {
                return Err(ModuleError::SectionOutOfBounds);
            }
            if id != 9 && sections.iter().any(|section| section.id == id) {
                return Err(ModuleError::DuplicateSection(id));
            }
            sections.push(Section {
                id,
                bytes: &bytes[offset..end],
            });
        }

        let mut module = Module {
            types: Vec::new(),
            imports: Vec::new(),
            functions: Vec::new(),
            exports: Vec::new(),
            codes: Vec::new(),
            data: Vec::new(),
            memory_initial_pages: 0,
            memory_max_pages: 0,
            managed_heap,
            entry_function: if entry_raw == NO_ENTRY {
                None
            } else {
                Some(entry_raw)
            },
        };
        let mut raw_codes: Vec<&[u8]> = Vec::new();

        for section in &sections {
            let mut cursor = Cursor::new(section.bytes);
            match section.id {
                0 => module.types = parse_types(&mut cursor)?,
                1 => module.imports = parse_imports(&mut cursor)?,
                2 => module.functions = parse_functions(&mut cursor)?,
                3 => module.exports = parse_exports(&mut cursor)?,
                4 => raw_codes = parse_codes(&mut cursor)?,
                5 => module.data = parse_data(&mut cursor)?,
                6 => {
                    module.memory_initial_pages = cursor.u32()?;
                    module.memory_max_pages = cursor.u32()?;
                }
                7 => parse_capabilities(&mut cursor)?,
                8 | 9 => {}
                _ => return Err(ModuleError::BadSection),
            }
        }

        module.verify(entry_raw, &raw_codes)?;
        Ok(module)
    }

    fn verify(&mut self, _entry_raw: u32, raw_codes: &[&[u8]]) -> Result<(), ModuleError> {
        if self.types.len() > MAX_TYPES {
            return Err(ModuleError::TooManyTypes);
        }
        if self.functions.len() > MAX_FUNCTIONS {
            return Err(ModuleError::TooManyFunctions);
        }
        if self.imports.len() > MAX_IMPORTS {
            return Err(ModuleError::TooManyImports);
        }
        if self.exports.len() > MAX_EXPORTS {
            return Err(ModuleError::TooManyExports);
        }
        for import in &self.imports {
            if import.type_index as usize >= self.types.len() {
                return Err(ModuleError::BadTypeIndex(import.type_index));
            }
            if import.kind > 2 {
                return Err(ModuleError::UnsupportedImportKind(import.kind));
            }
            if !matches!(self.types[import.type_index as usize], TypeDef::Function(_)) {
                return Err(ModuleError::BadTypeIndex(import.type_index));
            }
        }
        for function in &self.functions {
            if function.registers as u32 > MAX_REGISTERS || function.registers == 0 {
                return Err(ModuleError::TooManyRegisters);
            }
            if function.type_index as usize >= self.types.len() {
                return Err(ModuleError::BadTypeIndex(function.type_index));
            }
            if !matches!(
                self.types[function.type_index as usize],
                TypeDef::Function(_)
            ) {
                return Err(ModuleError::BadTypeIndex(function.type_index));
            }
        }
        let mut export_names: Vec<&str> = Vec::new();
        for export in &self.exports {
            if export.function as usize >= self.functions.len() {
                return Err(ModuleError::BadFunctionIndex(export.function));
            }
            if export_names.contains(&export.name.as_str()) {
                return Err(ModuleError::DuplicateExport(export.name.clone()));
            }
            export_names.push(&export.name);
        }
        if self.functions.len() != raw_codes.len() {
            return Err(ModuleError::FunctionCodeMismatch);
        }
        if let Some(entry) = self.entry_function
            && entry as usize >= self.functions.len()
        {
            return Err(ModuleError::BadEntry(entry));
        }
        if self.memory_initial_pages > self.memory_max_pages || self.memory_max_pages > MAX_PAGES {
            return Err(ModuleError::BadMemory(
                self.memory_initial_pages,
                self.memory_max_pages,
            ));
        }
        for segment in &self.data {
            let end = segment
                .offset
                .checked_add(segment.bytes.len() as u32)
                .ok_or(ModuleError::DataOutOfBounds)?;
            if end as u64 > self.memory_initial_pages as u64 * 4096 {
                return Err(ModuleError::DataOutOfBounds);
            }
        }

        for (index, function) in self.functions.iter().enumerate() {
            let code = raw_codes[index];
            let instructions =
                decode(code, function.registers as u8).map_err(ModuleError::Decode)?;
            for instr in &instructions {
                match instr.op {
                    crate::avm::isa::Op::Call | crate::avm::isa::Op::Spawn => {
                        if let crate::avm::isa::Imm::I32(function_index) = instr.imm
                            && (function_index < 0
                                || function_index as usize >= self.functions.len())
                        {
                            return Err(
                                ModuleError::BadFunctionIndex(function_index.max(0) as u32),
                            );
                        }
                    }
                    crate::avm::isa::Op::CallImport | crate::avm::isa::Op::CallImportAsync => {
                        if let crate::avm::isa::Imm::I32(import_index) = instr.imm
                            && (import_index < 0 || import_index as usize >= self.imports.len())
                        {
                            return Err(ModuleError::BadImportIndex(import_index.max(0) as u32));
                        }
                    }
                    _ => {}
                }
            }
            self.codes.push(instructions);
        }

        Ok(())
    }

    pub fn export(&self, name: &str) -> Option<&ExportDecl> {
        self.exports.iter().find(|export| export.name == name)
    }

    pub fn function_type(&self, function: u32) -> Option<&FuncType> {
        let decl = self.functions.get(function as usize)?;
        match self.types.get(decl.type_index as usize)? {
            TypeDef::Function(signature) => Some(signature),
            _ => None,
        }
    }

    pub fn import_type(&self, import: u32) -> Option<&FuncType> {
        let decl = self.imports.get(import as usize)?;
        match self.types.get(decl.type_index as usize)? {
            TypeDef::Function(signature) => Some(signature),
            _ => None,
        }
    }
}

fn parse_types(cursor: &mut Cursor<'_>) -> Result<Vec<TypeDef>, ModuleError> {
    let count = cursor.u32()? as usize;
    if count > MAX_TYPES {
        return Err(ModuleError::TooManyTypes);
    }
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let form = cursor.u8()?;
        match form {
            0x60 => {
                let param_count = cursor.u32()? as usize;
                if param_count > 63 {
                    return Err(ModuleError::BadSection);
                }
                let mut params = Vec::with_capacity(param_count);
                for _ in 0..param_count {
                    params.push(cursor.type_ref()?);
                }
                let result_count = cursor.u32()?;
                let result = if result_count == 0 {
                    None
                } else if result_count == 1 {
                    Some(cursor.type_ref()?)
                } else {
                    return Err(ModuleError::BadSection);
                };
                out.push(TypeDef::Function(FuncType { params, result }));
            }
            0x5F => {
                let field_count = cursor.u32()? as usize;
                if field_count > 63 {
                    return Err(ModuleError::BadSection);
                }
                let mut fields = Vec::with_capacity(field_count);
                for _ in 0..field_count {
                    fields.push(cursor.type_ref()?);
                }
                out.push(TypeDef::Struct(fields));
            }
            other => return Err(ModuleError::UnsupportedType(other)),
        }
    }
    Ok(out)
}

fn parse_imports(cursor: &mut Cursor<'_>) -> Result<Vec<ImportDecl>, ModuleError> {
    let count = cursor.u32()? as usize;
    if count > MAX_IMPORTS {
        return Err(ModuleError::TooManyImports);
    }
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let interface = cursor.string()?;
        let method = cursor.string()?;
        let type_index = cursor.u32()?;
        let kind = cursor.u8()?;
        let _ = cursor.take(3)?;
        out.push(ImportDecl {
            interface,
            method,
            type_index,
            kind,
        });
    }
    Ok(out)
}

fn parse_functions(cursor: &mut Cursor<'_>) -> Result<Vec<FuncDecl>, ModuleError> {
    let count = cursor.u32()? as usize;
    if count > MAX_FUNCTIONS {
        return Err(ModuleError::TooManyFunctions);
    }
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let type_index = cursor.u32()?;
        let registers = cursor.u16()?;
        let _ = cursor.u16()?;
        out.push(FuncDecl {
            type_index,
            registers,
        });
    }
    Ok(out)
}

fn parse_exports(cursor: &mut Cursor<'_>) -> Result<Vec<ExportDecl>, ModuleError> {
    let count = cursor.u32()? as usize;
    if count > MAX_EXPORTS {
        return Err(ModuleError::TooManyExports);
    }
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let name = cursor.string()?;
        let function = cursor.u32()?;
        out.push(ExportDecl { name, function });
    }
    Ok(out)
}

fn parse_codes<'a>(cursor: &mut Cursor<'a>) -> Result<Vec<&'a [u8]>, ModuleError> {
    let count = cursor.u32()? as usize;
    if count > MAX_FUNCTIONS {
        return Err(ModuleError::TooManyFunctions);
    }
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let len = cursor.u32()? as usize;
        out.push(cursor.take(len)?);
    }
    Ok(out)
}

fn parse_data(cursor: &mut Cursor<'_>) -> Result<Vec<DataSegment>, ModuleError> {
    let count = cursor.u32()? as usize;
    if count > 4096 {
        return Err(ModuleError::BadSection);
    }
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let offset = cursor.u32()?;
        let len = cursor.u32()? as usize;
        let bytes = cursor.take(len)?.to_vec();
        out.push(DataSegment { offset, bytes });
    }
    Ok(out)
}

fn parse_capabilities(cursor: &mut Cursor<'_>) -> Result<(), ModuleError> {
    let count = cursor.u32()? as usize;
    if count > MAX_IMPORTS {
        return Err(ModuleError::BadSection);
    }
    for _ in 0..count {
        let _import = cursor.u32()?;
        let _permission = cursor.u32()?;
    }
    Ok(())
}
