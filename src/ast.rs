//! Juno abstract syntax tree.
//!
//! The surface syntax is JavaScript-like while the type system is structural:
//! an object type is a set of fields, and `&` intersects those sets.

/// A one-based source position.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Span {
    pub line: usize,
    pub column: usize,
}

impl Span {
    pub const fn new(line: usize, column: usize) -> Self {
        Self { line, column }
    }
}

/// A field in a structural object type.
///
/// Source spans are deliberately excluded from equality: two declarations of
/// the same structural type are the same type even when they appear on
/// different lines.
#[derive(Clone, Debug)]
pub struct Field {
    pub name: String,
    pub ty: Ty,
    pub optional: bool,
    pub readonly: bool,
    pub span: Span,
}

impl PartialEq for Field {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.ty == other.ty && self.optional == other.optional
    }
}

/// A part of a template-literal type.
#[derive(Clone, Debug, PartialEq)]
pub enum TemplateTypePart {
    Text(String),
    Type(Box<Ty>),
}

/// A Juno type expression.
#[derive(Clone, Debug, PartialEq)]
pub enum Ty {
    Int,
    Long,
    Float,
    Bool,
    String,
    Unit,
    Any,
    Null,
    Undefined,
    Named(String),
    Class(String),
    Enum(String),
    Generic(String),
    StringLiteral(String),
    Template(Vec<TemplateTypePart>),
    KeyOf(Box<Ty>),
    Applied {
        name: String,
        args: Vec<Ty>,
    },
    Object(Vec<Field>),
    Array(Box<Ty>),
    Tuple(Vec<Ty>),
    Intersection(Vec<Ty>),
    Union(Vec<Ty>),
    Function {
        params: Vec<Ty>,
        ret: Box<Ty>,
        dynamic_this: bool,
    },
    Conditional {
        check: Box<Ty>,
        extends: Box<Ty>,
        then_ty: Box<Ty>,
        else_ty: Box<Ty>,
    },
    Mapped {
        param: String,
        keys: Box<Ty>,
        value: Box<Ty>,
    },
}

impl Ty {
    /// Map a primitive or primitive alias to a type.
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "number" => Self::Int,
            "long" => Self::Long,
            "float" => Self::Float,
            "boolean" => Self::Bool,
            "string" => Self::String,
            "void" => Self::Unit,
            "any" => Self::Any,
            "null" => Self::Null,
            "undefined" => Self::Undefined,
            _ => return None,
        })
    }

    pub fn name(&self) -> String {
        match self {
            Self::Int => "number".to_string(),
            Self::Long => "long".to_string(),
            Self::Float => "float".to_string(),
            Self::Bool => "boolean".to_string(),
            Self::String => "string".to_string(),
            Self::Unit => "void".to_string(),
            Self::Any => "any".to_string(),
            Self::Null => "null".to_string(),
            Self::Undefined => "undefined".to_string(),
            Self::Named(name) => name.clone(),
            Self::Class(name) => name.clone(),
            Self::Enum(name) => name.clone(),
            Self::Generic(name) => name.clone(),
            Self::StringLiteral(value) => format!("\"{value}\""),
            Self::Template(parts) => {
                let mut out = String::from("`");
                for part in parts {
                    match part {
                        TemplateTypePart::Text(text) => out.push_str(text),
                        TemplateTypePart::Type(ty) => {
                            out.push_str("${");
                            out.push_str(&ty.name());
                            out.push('}');
                        }
                    }
                }
                out.push('`');
                out
            }
            Self::KeyOf(inner) => format!("keyof {}", inner.name()),
            Self::Applied { name, args } => {
                let inner = args.iter().map(Ty::name).collect::<Vec<_>>().join(", ");
                format!("{name}<{inner}>")
            }
            Self::Tuple(elements) => {
                let inner = elements.iter().map(Ty::name).collect::<Vec<_>>().join(", ");
                format!("[{inner}]")
            }
            Self::Object(fields) => {
                let inner = fields
                    .iter()
                    .map(|field| {
                        format!(
                            "{}{}: {}",
                            field.name,
                            if field.optional { "?" } else { "" },
                            field.ty.name()
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("{{ {inner} }}")
            }
            Self::Array(element) => format!("{}[]", element.name()),
            Self::Intersection(parts) => parts.iter().map(Ty::name).collect::<Vec<_>>().join(" & "),
            Self::Union(parts) => parts.iter().map(Ty::name).collect::<Vec<_>>().join(" | "),
            Self::Function { params, ret, .. } => {
                let params = params.iter().map(Ty::name).collect::<Vec<_>>().join(", ");
                format!("({params}) => {}", ret.name())
            }
            Self::Conditional {
                check,
                extends,
                then_ty,
                else_ty,
            } => format!(
                "{} extends {} ? {} : {}",
                check.name(),
                extends.name(),
                then_ty.name(),
                else_ty.name()
            ),
            Self::Mapped { param, keys, value } => {
                format!("{{ [{} in {}]: {} }}", param, keys.name(), value.name())
            }
        }
    }

    pub fn is_unit(&self) -> bool {
        matches!(self, Self::Unit)
    }

    pub fn is_nullish(&self) -> bool {
        matches!(self, Self::Null | Self::Undefined)
    }
}

/// A binding pattern, used by `let`/`const`, parameters, and `for...of`.
#[derive(Clone, Debug)]
pub enum Pattern {
    Name(String, Span),
    Default {
        pattern: Box<Pattern>,
        value: Expr,
        span: Span,
    },
    Object {
        fields: Vec<(String, Pattern, Span)>,
        rest: Option<Box<Pattern>>,
        span: Span,
    },
    Array {
        elements: Vec<Pattern>,
        rest: Option<Box<Pattern>>,
        span: Span,
    },
}

impl Pattern {
    pub fn span(&self) -> Span {
        match self {
            Self::Name(_, span) => *span,
            Self::Default { span, .. } | Self::Object { span, .. } | Self::Array { span, .. } => {
                *span
            }
        }
    }

    pub fn name(&self) -> Option<&str> {
        match self {
            Self::Name(name, _) => Some(name),
            Self::Default { pattern, .. } => pattern.name(),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Program {
    pub imports: Vec<Import>,
    pub types: Vec<TypeAlias>,
    pub functions: Vec<Function>,
    pub classes: Vec<ClassDecl>,
    pub enums: Vec<EnumDecl>,
    pub namespaces: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Import {
    pub module: String,
    /// Named imports (`import { read_text as read } from "os:fs"`).
    pub names: Vec<ImportName>,
    /// Namespace import (`import * as fs from "os:fs"`).
    pub namespace: Option<String>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct ImportName {
    pub imported: String,
    pub local: String,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct TypeAlias {
    pub name: String,
    pub params: Vec<String>,
    pub ty: Ty,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Decorator {
    pub path: Vec<String>,
    pub args: Vec<CallArg>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Function {
    pub name: String,
    pub type_params: Vec<String>,
    pub params: Vec<Param>,
    pub ret: Ty,
    pub body: Option<Block>,
    pub exported: bool,
    pub external: bool,
    pub is_async: bool,
    pub decorators: Vec<Decorator>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Param {
    pub pattern: Pattern,
    pub ty: Ty,
    pub default: Option<Expr>,
    pub rest: bool,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Block {
    pub statements: Vec<Stmt>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct SwitchCase {
    pub value: Expr,
    pub body: Block,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct CatchClause {
    pub pattern: Pattern,
    pub body: Block,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct ClassField {
    pub name: String,
    pub ty: Ty,
    pub mutable: bool,
    pub readonly: bool,
    pub default: Option<Expr>,
    pub decorators: Vec<Decorator>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct ClassDecl {
    pub name: String,
    pub type_params: Vec<String>,
    pub base: Option<String>,
    pub base_args: Vec<Ty>,
    pub implements: Vec<Ty>,
    pub fields: Vec<ClassField>,
    pub constructor: Option<Function>,
    pub methods: Vec<Function>,
    pub decorators: Vec<Decorator>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct EnumDecl {
    pub name: String,
    pub variants: Vec<EnumVariant>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct EnumVariant {
    pub name: String,
    pub payload: Vec<Ty>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum Stmt {
    Let {
        pattern: Pattern,
        mutable: bool,
        ty: Option<Ty>,
        value: Expr,
        span: Span,
    },
    Assign {
        target: Expr,
        value: Expr,
        span: Span,
    },
    CompoundAssign {
        target: Expr,
        op: BinaryOp,
        value: Expr,
        span: Span,
    },
    Expr(Expr),
    If {
        condition: Expr,
        then_block: Block,
        else_block: Option<Block>,
        span: Span,
    },
    While {
        condition: Expr,
        body: Block,
        span: Span,
    },
    DoWhile {
        body: Block,
        condition: Expr,
        span: Span,
    },
    For {
        init: Option<Box<Stmt>>,
        condition: Option<Expr>,
        update: Option<Box<Stmt>>,
        body: Block,
        span: Span,
    },
    ForOf {
        pattern: Pattern,
        mutable: bool,
        ty: Option<Ty>,
        iterable: Expr,
        body: Block,
        span: Span,
    },
    ForIn {
        pattern: Pattern,
        mutable: bool,
        ty: Option<Ty>,
        object: Expr,
        body: Block,
        span: Span,
    },
    Labeled {
        label: String,
        statement: Box<Stmt>,
        span: Span,
    },
    Switch {
        value: Expr,
        cases: Vec<SwitchCase>,
        default: Option<Block>,
        fallthrough: bool,
        span: Span,
    },
    Return {
        value: Option<Expr>,
        span: Span,
    },
    Break {
        label: Option<String>,
        span: Span,
    },
    Continue {
        label: Option<String>,
        span: Span,
    },
    Throw {
        value: Expr,
        span: Span,
    },
    Try {
        body: Block,
        catch: Option<CatchClause>,
        finally: Option<Block>,
        span: Span,
    },
    With {
        object: Expr,
        body: Block,
        span: Span,
    },
}

#[derive(Clone, Debug)]
pub enum ArrayEntry {
    Value(Expr),
    Spread(Expr, Span),
}

#[derive(Clone, Debug)]
pub enum CallArg {
    Value(Expr),
    Spread(Expr, Span),
}

#[derive(Clone, Debug)]
pub enum TemplatePart {
    Text(String),
    Expr(Expr),
}

#[derive(Clone, Debug)]
pub enum Expr {
    Int(i64, Span),
    Long(i64, Span),
    Float(f64, Span),
    Bool(bool, Span),
    Str(String, Span),
    Null(Span),
    Undefined(Span),
    Var(String, Span),
    Template(Vec<TemplatePart>, Span),
    Array(Vec<ArrayEntry>, Span),
    Object(Vec<ObjectEntry>, Span),
    Member {
        object: Box<Expr>,
        name: String,
        span: Span,
    },
    OptionalMember {
        object: Box<Expr>,
        name: String,
        span: Span,
    },
    Index {
        object: Box<Expr>,
        index: Box<Expr>,
        span: Span,
    },
    OptionalIndex {
        object: Box<Expr>,
        index: Box<Expr>,
        span: Span,
    },
    Call {
        callee: Box<Expr>,
        args: Vec<CallArg>,
        type_args: Vec<Ty>,
        optional: bool,
        span: Span,
    },
    New {
        callee: Box<Expr>,
        args: Vec<CallArg>,
        type_args: Vec<Ty>,
        span: Span,
    },
    JsxTag {
        name: String,
        span: Span,
    },
    Ternary {
        condition: Box<Expr>,
        then_value: Box<Expr>,
        else_value: Box<Expr>,
        span: Span,
    },
    Closure {
        id: usize,
        params: Vec<Param>,
        ret: Ty,
        body: Block,
        is_async: bool,
        dynamic_this: bool,
        this_ty: Option<Ty>,
        span: Span,
    },
    Await {
        value: Box<Expr>,
        span: Span,
    },
    NonNull {
        value: Box<Expr>,
        span: Span,
    },
    Delete {
        target: Box<Expr>,
        span: Span,
    },
    Unary {
        op: UnaryOp,
        value: Box<Expr>,
        span: Span,
    },
    Update {
        target: Box<Expr>,
        op: UpdateOp,
        prefix: bool,
        span: Span,
    },
    Binary {
        op: BinaryOp,
        left: Box<Expr>,
        right: Box<Expr>,
        span: Span,
    },
}

#[derive(Clone, Debug)]
pub enum ObjectEntry {
    Field {
        name: String,
        value: Expr,
        span: Span,
    },
    /// `{ ...other }` inside an object literal.
    Spread { value: Expr, span: Span },
}

impl Expr {
    pub fn span(&self) -> Span {
        match self {
            Self::Int(_, span)
            | Self::Long(_, span)
            | Self::Float(_, span)
            | Self::Bool(_, span)
            | Self::Str(_, span)
            | Self::Null(span)
            | Self::Undefined(span)
            | Self::Var(_, span)
            | Self::Template(_, span)
            | Self::Array(_, span)
            | Self::Object(_, span)
            | Self::Member { span, .. }
            | Self::OptionalMember { span, .. }
            | Self::Index { span, .. }
            | Self::OptionalIndex { span, .. }
            | Self::Call { span, .. }
            | Self::New { span, .. }
            | Self::JsxTag { span, .. }
            | Self::Ternary { span, .. }
            | Self::Closure { span, .. }
            | Self::Await { span, .. }
            | Self::NonNull { span, .. }
            | Self::Delete { span, .. }
            | Self::Unary { span, .. }
            | Self::Update { span, .. }
            | Self::Binary { span, .. } => *span,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UnaryOp {
    Neg,
    Not,
    BitNot,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UpdateOp {
    Increment,
    Decrement,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Pow,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
    Nullish,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    ShrU,
}
