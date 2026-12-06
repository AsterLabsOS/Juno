//! AVM1 instruction set and decoding.

use alloc::vec::Vec;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Op {
    Nop = 0x00,
    Unreachable = 0x01,
    Trap = 0x02,
    Mov = 0x03,
    Select = 0x04,
    ConstI32 = 0x05,
    ConstI64 = 0x06,
    ConstF32 = 0x07,
    ConstF64 = 0x08,
    Jump = 0x09,
    BrIf = 0x0A,
    BrIfNot = 0x0B,
    Call = 0x0C,
    CallImport = 0x0D,
    CallImportAsync = 0x0E,
    CallIndirect = 0x0F,
    Ret = 0x10,
    Throw = 0x11,
    Spawn = 0x12,
    Await = 0x13,
    Yield = 0x14,

    I32Add = 0x20,
    I32Sub = 0x21,
    I32Mul = 0x22,
    I32DivS = 0x23,
    I32DivU = 0x24,
    I32RemS = 0x25,
    I32RemU = 0x26,
    I32And = 0x27,
    I32Or = 0x28,
    I32Xor = 0x29,
    I32Shl = 0x2A,
    I32ShrS = 0x2B,
    I32ShrU = 0x2C,
    I32Rotl = 0x2D,
    I32Rotr = 0x2E,
    I32Eq = 0x2F,

    I64Add = 0x30,
    I64Sub = 0x31,
    I64Mul = 0x32,
    I64DivS = 0x33,
    I64DivU = 0x34,
    I64RemS = 0x35,
    I64RemU = 0x36,
    I64And = 0x37,
    I64Or = 0x38,
    I64Xor = 0x39,
    I64Shl = 0x3A,
    I64ShrS = 0x3B,
    I64ShrU = 0x3C,
    I64Rotl = 0x3D,
    I64Rotr = 0x3E,
    I64Eq = 0x3F,

    I32Ne = 0x40,
    I32LtS = 0x41,
    I32LeS = 0x42,
    I32GtS = 0x43,
    I32GeS = 0x44,
    I32LtU = 0x45,
    I32LeU = 0x46,
    I32GtU = 0x47,
    I32GeU = 0x48,
    I32Eqz = 0x49,
    I32Clz = 0x4A,
    I32Ctz = 0x4B,
    I32Popcnt = 0x4C,
    I32WrapI64 = 0x4D,
    I32TruncF32S = 0x4E,
    I32TruncF32U = 0x4F,

    I64Ne = 0x50,
    I64LtS = 0x51,
    I64LeS = 0x52,
    I64GtS = 0x53,
    I64GeS = 0x54,
    I64LtU = 0x55,
    I64LeU = 0x56,
    I64GtU = 0x57,
    I64GeU = 0x58,
    I64Eqz = 0x59,
    I64Clz = 0x5A,
    I64Ctz = 0x5B,
    I64Popcnt = 0x5C,
    I64ExtendI32S = 0x5D,
    I64ExtendI32U = 0x5E,
    I64TruncF64S = 0x5F,

    MemSize = 0x60,
    MemGrow = 0x61,
    I32Load8U = 0x62,
    I32Load8S = 0x63,
    I32Load16U = 0x64,
    I32Load16S = 0x65,
    I32Load32 = 0x66,
    I64Load8U = 0x67,
    I64Load8S = 0x68,
    I64Load16U = 0x69,
    I64Load16S = 0x6A,
    I64Load32U = 0x6B,
    I64Load32S = 0x6C,
    I64Load64 = 0x6D,
    F32Load = 0x6E,
    F64Load = 0x6F,
    I32Store8 = 0x70,
    I32Store16 = 0x71,
    I32Store32 = 0x72,
    I64Store8 = 0x73,
    I64Store16 = 0x74,
    I64Store32 = 0x75,
    I64Store64 = 0x76,
    F32Store = 0x77,
    F64Store = 0x78,
    MemCopy = 0x79,
    MemFill = 0x7A,

    StructNew = 0x80,
    StructGet = 0x81,
    StructSet = 0x82,
    ArrayNew = 0x83,
    ArrayLen = 0x84,
    ArrayGet = 0x85,
    ArraySet = 0x86,
    StringNew = 0x87,
    StringLen = 0x88,
    StringConcat = 0x89,
    StringEq = 0x8A,
    StringByteAt = 0x8B,
    StringSlice = 0x8C,
    RefIsNull = 0x8D,
    RefEq = 0x8E,
    TypeOf = 0x8F,

    F32Add = 0x90,
    F32Sub = 0x91,
    F32Mul = 0x92,
    F32Div = 0x93,
    F32Abs = 0x94,
    F32Neg = 0x95,
    F32Ceil = 0x96,
    F32Floor = 0x97,
    F32Trunc = 0x98,
    F32Nearest = 0x99,
    F32Min = 0x9A,
    F32Max = 0x9B,
    F32Copysign = 0x9C,
    F32Eq = 0x9D,
    F32Ne = 0x9E,
    F32Lt = 0x9F,
    F32Le = 0xA0,
    F32Gt = 0xA1,
    F32Ge = 0xA2,

    F64Add = 0xA3,
    F64Sub = 0xA4,
    F64Mul = 0xA5,
    F64Div = 0xA6,
    F64Abs = 0xA7,
    F64Neg = 0xA8,
    F64Ceil = 0xA9,
    F64Floor = 0xAA,
    F64Trunc = 0xAB,
    F64Nearest = 0xAC,
    F64Min = 0xAD,
    F64Max = 0xAE,
    F64Copysign = 0xAF,
    F64Eq = 0xB0,
    F64Ne = 0xB1,
    F64Lt = 0xB2,
    F64Le = 0xB3,
    F64Gt = 0xB4,
    F64Ge = 0xB5,

    // Juno runtime extensions. These are part of the Aster target contract and
    // must be implemented by the VM.
    ConstNull = 0xB6,
    ConstUnit = 0xB7,
    IsNullish = 0xB8,
    ToString = 0xB9,
    MapNew = 0xBA,
    MapGet = 0xBB,
    MapSet = 0xBC,
    MapHas = 0xBD,
    MapDelete = 0xBE,
    MapLen = 0xBF,
    MapKeyAt = 0xC0,
    MapValueAt = 0xC1,
    ArgCount = 0xC2,
    RefFunc = 0xC3,
    ClosureNew = 0xC4,
    CallClosure = 0xC5,
    PushHandler = 0xC6,
    PopHandler = 0xC7,
    CatchValue = 0xC8,
    SpawnClosure = 0xC9,
    ArgAt = 0xCA,
    I32Pow = 0xCB,
    I64Pow = 0xCC,
    F64Pow = 0xCD,
    CancelTask = 0xCE,
    IsTaskCancelled = 0xCF,
    ArrayPush = 0xD0,
    ArrayPop = 0xD1,
    ArrayShift = 0xD2,
    ArrayUnshift = 0xD3,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImmKind {
    None,
    I32,
    I64,
    F32,
    F64,
    U32,
    U16,
}

impl Op {
    pub fn from_byte(byte: u8) -> Option<Self> {
        Some(match byte {
            0x00 => Self::Nop,
            0x01 => Self::Unreachable,
            0x02 => Self::Trap,
            0x03 => Self::Mov,
            0x04 => Self::Select,
            0x05 => Self::ConstI32,
            0x06 => Self::ConstI64,
            0x07 => Self::ConstF32,
            0x08 => Self::ConstF64,
            0x09 => Self::Jump,
            0x0A => Self::BrIf,
            0x0B => Self::BrIfNot,
            0x0C => Self::Call,
            0x0D => Self::CallImport,
            0x0E => Self::CallImportAsync,
            0x0F => Self::CallIndirect,
            0x10 => Self::Ret,
            0x11 => Self::Throw,
            0x12 => Self::Spawn,
            0x13 => Self::Await,
            0x14 => Self::Yield,

            0x20 => Self::I32Add,
            0x21 => Self::I32Sub,
            0x22 => Self::I32Mul,
            0x23 => Self::I32DivS,
            0x24 => Self::I32DivU,
            0x25 => Self::I32RemS,
            0x26 => Self::I32RemU,
            0x27 => Self::I32And,
            0x28 => Self::I32Or,
            0x29 => Self::I32Xor,
            0x2A => Self::I32Shl,
            0x2B => Self::I32ShrS,
            0x2C => Self::I32ShrU,
            0x2D => Self::I32Rotl,
            0x2E => Self::I32Rotr,
            0x2F => Self::I32Eq,

            0x30 => Self::I64Add,
            0x31 => Self::I64Sub,
            0x32 => Self::I64Mul,
            0x33 => Self::I64DivS,
            0x34 => Self::I64DivU,
            0x35 => Self::I64RemS,
            0x36 => Self::I64RemU,
            0x37 => Self::I64And,
            0x38 => Self::I64Or,
            0x39 => Self::I64Xor,
            0x3A => Self::I64Shl,
            0x3B => Self::I64ShrS,
            0x3C => Self::I64ShrU,
            0x3D => Self::I64Rotl,
            0x3E => Self::I64Rotr,
            0x3F => Self::I64Eq,

            0x40 => Self::I32Ne,
            0x41 => Self::I32LtS,
            0x42 => Self::I32LeS,
            0x43 => Self::I32GtS,
            0x44 => Self::I32GeS,
            0x45 => Self::I32LtU,
            0x46 => Self::I32LeU,
            0x47 => Self::I32GtU,
            0x48 => Self::I32GeU,
            0x49 => Self::I32Eqz,
            0x4A => Self::I32Clz,
            0x4B => Self::I32Ctz,
            0x4C => Self::I32Popcnt,
            0x4D => Self::I32WrapI64,
            0x4E => Self::I32TruncF32S,
            0x4F => Self::I32TruncF32U,

            0x50 => Self::I64Ne,
            0x51 => Self::I64LtS,
            0x52 => Self::I64LeS,
            0x53 => Self::I64GtS,
            0x54 => Self::I64GeS,
            0x55 => Self::I64LtU,
            0x56 => Self::I64LeU,
            0x57 => Self::I64GtU,
            0x58 => Self::I64GeU,
            0x59 => Self::I64Eqz,
            0x5A => Self::I64Clz,
            0x5B => Self::I64Ctz,
            0x5C => Self::I64Popcnt,
            0x5D => Self::I64ExtendI32S,
            0x5E => Self::I64ExtendI32U,
            0x5F => Self::I64TruncF64S,

            0x60 => Self::MemSize,
            0x61 => Self::MemGrow,
            0x62 => Self::I32Load8U,
            0x63 => Self::I32Load8S,
            0x64 => Self::I32Load16U,
            0x65 => Self::I32Load16S,
            0x66 => Self::I32Load32,
            0x67 => Self::I64Load8U,
            0x68 => Self::I64Load8S,
            0x69 => Self::I64Load16U,
            0x6A => Self::I64Load16S,
            0x6B => Self::I64Load32U,
            0x6C => Self::I64Load32S,
            0x6D => Self::I64Load64,
            0x6E => Self::F32Load,
            0x6F => Self::F64Load,
            0x70 => Self::I32Store8,
            0x71 => Self::I32Store16,
            0x72 => Self::I32Store32,
            0x73 => Self::I64Store8,
            0x74 => Self::I64Store16,
            0x75 => Self::I64Store32,
            0x76 => Self::I64Store64,
            0x77 => Self::F32Store,
            0x78 => Self::F64Store,
            0x79 => Self::MemCopy,
            0x7A => Self::MemFill,

            0x80 => Self::StructNew,
            0x81 => Self::StructGet,
            0x82 => Self::StructSet,
            0x83 => Self::ArrayNew,
            0x84 => Self::ArrayLen,
            0x85 => Self::ArrayGet,
            0x86 => Self::ArraySet,
            0x87 => Self::StringNew,
            0x88 => Self::StringLen,
            0x89 => Self::StringConcat,
            0x8A => Self::StringEq,
            0x8B => Self::StringByteAt,
            0x8C => Self::StringSlice,
            0x8D => Self::RefIsNull,
            0x8E => Self::RefEq,
            0x8F => Self::TypeOf,

            0x90 => Self::F32Add,
            0x91 => Self::F32Sub,
            0x92 => Self::F32Mul,
            0x93 => Self::F32Div,
            0x94 => Self::F32Abs,
            0x95 => Self::F32Neg,
            0x96 => Self::F32Ceil,
            0x97 => Self::F32Floor,
            0x98 => Self::F32Trunc,
            0x99 => Self::F32Nearest,
            0x9A => Self::F32Min,
            0x9B => Self::F32Max,
            0x9C => Self::F32Copysign,
            0x9D => Self::F32Eq,
            0x9E => Self::F32Ne,
            0x9F => Self::F32Lt,
            0xA0 => Self::F32Le,
            0xA1 => Self::F32Gt,
            0xA2 => Self::F32Ge,

            0xA3 => Self::F64Add,
            0xA4 => Self::F64Sub,
            0xA5 => Self::F64Mul,
            0xA6 => Self::F64Div,
            0xA7 => Self::F64Abs,
            0xA8 => Self::F64Neg,
            0xA9 => Self::F64Ceil,
            0xAA => Self::F64Floor,
            0xAB => Self::F64Trunc,
            0xAC => Self::F64Nearest,
            0xAD => Self::F64Min,
            0xAE => Self::F64Max,
            0xAF => Self::F64Copysign,
            0xB0 => Self::F64Eq,
            0xB1 => Self::F64Ne,
            0xB2 => Self::F64Lt,
            0xB3 => Self::F64Le,
            0xB4 => Self::F64Gt,
            0xB5 => Self::F64Ge,
            0xB6 => Self::ConstNull,
            0xB7 => Self::ConstUnit,
            0xB8 => Self::IsNullish,
            0xB9 => Self::ToString,
            0xBA => Self::MapNew,
            0xBB => Self::MapGet,
            0xBC => Self::MapSet,
            0xBD => Self::MapHas,
            0xBE => Self::MapDelete,
            0xBF => Self::MapLen,
            0xC0 => Self::MapKeyAt,
            0xC1 => Self::MapValueAt,
            0xC2 => Self::ArgCount,
            0xC3 => Self::RefFunc,
            0xC4 => Self::ClosureNew,
            0xC5 => Self::CallClosure,
            0xC6 => Self::PushHandler,
            0xC7 => Self::PopHandler,
            0xC8 => Self::CatchValue,
            0xC9 => Self::SpawnClosure,
            0xCA => Self::ArgAt,
            0xCB => Self::I32Pow,
            0xCC => Self::I64Pow,
            0xCD => Self::F64Pow,
            0xCE => Self::CancelTask,
            0xCF => Self::IsTaskCancelled,
            0xD0 => Self::ArrayPush,
            0xD1 => Self::ArrayPop,
            0xD2 => Self::ArrayShift,
            0xD3 => Self::ArrayUnshift,
            _ => return None,
        })
    }

    pub fn immediate(self) -> ImmKind {
        use Op::*;
        match self {
            Trap | StructGet | StructSet => ImmKind::U16,
            ConstI32 | ConstF32 | Jump | BrIf | BrIfNot | Call | CallImport | CallImportAsync
            | CallIndirect | Spawn | StructNew | ArrayNew | I32Load8U | I32Load8S | I32Load16U
            | I32Load16S | I32Load32 | I64Load8U | I64Load8S | I64Load16U | I64Load16S
            | I64Load32U | I64Load32S | I64Load64 | F32Load | F64Load | I32Store8 | I32Store16
            | I32Store32 | I64Store8 | I64Store16 | I64Store32 | I64Store64 | F32Store
            | F64Store | RefFunc | ClosureNew | PushHandler => ImmKind::I32,
            ConstI64 | ConstF64 => ImmKind::I64,
            _ => ImmKind::None,
        }
    }

    pub fn is_branch(self) -> bool {
        matches!(self, Op::Jump | Op::BrIf | Op::BrIfNot | Op::PushHandler)
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Imm {
    None,
    I32(i32),
    I64(i64),
    F32(f32),
    F64(f64),
    U16(u16),
    U32(u32),
}

#[derive(Clone, Debug)]
pub struct Instr {
    pub op: Op,
    pub rd: u8,
    pub ra: u8,
    pub rb: u8,
    pub rc: u8,
    pub imm: Imm,
    pub offset: u32,
    pub next: u32,
    /// Instruction index for branches.
    pub target: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DecodeError {
    Truncated,
    UnknownOpcode(u8),
    BadImmediate,
    BadBranchTarget,
    RegisterOutOfRange(u8),
}

fn read_u32(code: &[u8], at: usize) -> Option<u32> {
    let bytes = code.get(at..at + 4)?;
    Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn read_u64(code: &[u8], at: usize) -> Option<u64> {
    let bytes = code.get(at..at + 8)?;
    Some(u64::from_le_bytes([
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
    ]))
}

/// Decode and structurally verify one function body.
pub fn decode(code: &[u8], register_count: u8) -> Result<Vec<Instr>, DecodeError> {
    if register_count == 0 {
        return Err(DecodeError::RegisterOutOfRange(0));
    }

    let mut out: Vec<Instr> = Vec::new();
    let mut pc = 0usize;
    while pc < code.len() {
        let word = read_u32(code, pc).ok_or(DecodeError::Truncated)?;
        let opcode = (word >> 24) as u8;
        let op = Op::from_byte(opcode).ok_or(DecodeError::UnknownOpcode(opcode))?;
        let rd = ((word >> 18) & 0x3F) as u8;
        let ra = ((word >> 12) & 0x3F) as u8;
        let rb = ((word >> 6) & 0x3F) as u8;
        let rc = (word & 0x3F) as u8;
        // Some instruction fields carry counts or type indices, not registers.
        let check = match op {
            Op::Call
            | Op::CallImport
            | Op::CallImportAsync
            | Op::Jump
            | Op::Trap
            | Op::PushHandler
            | Op::PopHandler => [false, false, false, false],
            Op::Throw => [false, true, false, false],
            Op::Spawn => [true, false, false, false],
            Op::CallIndirect => [true, true, false, false],
            Op::CallClosure => [true, true, false, false],
            Op::SpawnClosure => [true, true, false, false],
            Op::ClosureNew => [true, true, false, false],
            _ => [true, true, true, true],
        };
        for (index, register) in [rd, ra, rb, rc].into_iter().enumerate() {
            if check[index] && register >= register_count {
                return Err(DecodeError::RegisterOutOfRange(register));
            }
        }

        let imm_size = match op.immediate() {
            ImmKind::None => 0,
            ImmKind::I32 | ImmKind::F32 | ImmKind::U32 => 4,
            ImmKind::I64 | ImmKind::F64 => 8,
            ImmKind::U16 => 2,
        };
        let imm_at = pc + 4;
        if imm_at + imm_size > code.len() {
            return Err(DecodeError::Truncated);
        }

        let imm = match op.immediate() {
            ImmKind::None => Imm::None,
            ImmKind::I32 => Imm::I32(read_u32(code, imm_at).unwrap() as i32),
            ImmKind::F32 => Imm::F32(f32::from_bits(read_u32(code, imm_at).unwrap())),
            ImmKind::I64 => Imm::I64(read_u64(code, imm_at).unwrap() as i64),
            ImmKind::F64 => Imm::F64(f64::from_bits(read_u64(code, imm_at).unwrap())),
            ImmKind::U16 => {
                let low = code[imm_at] as u16 | ((code[imm_at + 1] as u16) << 8);
                Imm::U16(low)
            }
            ImmKind::U32 => Imm::U32(read_u32(code, imm_at).unwrap()),
        };

        let next = (imm_at + imm_size) as u32;
        out.push(Instr {
            op,
            rd,
            ra,
            rb,
            rc,
            imm,
            offset: pc as u32,
            next,
            target: 0,
        });
        pc = next as usize;
    }

    // Resolve branch targets to instruction indices.
    for index in 0..out.len() {
        if !out[index].op.is_branch() {
            continue;
        }
        let offset = match out[index].imm {
            Imm::I32(value) => value,
            _ => return Err(DecodeError::BadImmediate),
        };
        let target = out[index].next as i64 + offset as i64;
        if target < 0 || target > u32::MAX as i64 {
            return Err(DecodeError::BadBranchTarget);
        }
        let target = target as u32;
        let mut found = None;
        for (candidate, instr) in out.iter().enumerate() {
            if instr.offset == target {
                found = Some(candidate as u32);
                break;
            }
        }
        // A branch to the end of the function is not a valid instruction start.
        out[index].target = found.ok_or(DecodeError::BadBranchTarget)?;
    }

    Ok(out)
}
