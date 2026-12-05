//! Recursive-descent parser for Juno.
//!
//! The syntax is JavaScript-like. `function` declares functions, `let`/`const`
//! declare bindings, primitive type names are lowercase, and JSX elements lower
//! to the project's configured UI factory during parsing.

use crate::ast::{
    ArrayEntry, BinaryOp, Block, CallArg, CatchClause, ClassDecl, ClassField, Decorator, EnumDecl,
    EnumVariant, Expr, Field, Function, Import, ImportName, ObjectEntry, Param, Pattern, Program,
    Span, Stmt, SwitchCase, TemplatePart, TemplateTypePart, Ty, TypeAlias, UnaryOp, UpdateOp,
};
use crate::error::Error;
use crate::lexer::{LexTemplatePart, Token, TokenKind, lex};

/// The UI factory paths used to lower JSX.
#[derive(Clone, Debug)]
pub struct JsxConfig {
    pub factory: Vec<String>,
    pub fragment: Vec<String>,
}

impl Default for JsxConfig {
    fn default() -> Self {
        Self {
            factory: vec!["AsterUI".to_string(), "createElement".to_string()],
            fragment: vec!["AsterUI".to_string(), "createFragment".to_string()],
        }
    }
}

pub fn parse(source: &str) -> Result<Program, Error> {
    parse_with_jsx(source, &JsxConfig::default())
}

pub fn parse_with_jsx(source: &str, jsx: &JsxConfig) -> Result<Program, Error> {
    Parser::new(source, lex(source)?, jsx).program()
}

/// Parse one expression from source. Used by template literals and tests.
pub fn parse_expression_source(source: &str, jsx: &JsxConfig) -> Result<Expr, Error> {
    let mut parser = Parser::new(source, lex(source)?, jsx);
    let expression = parser.expression()?;
    if !matches!(parser.peek(), TokenKind::Eof) {
        return Err(Error::new(parser.span(), "unexpected trailing input"));
    }
    Ok(expression)
}

/// Parse one type from source. Used by template-literal types.
pub fn parse_type_source(source: &str) -> Result<Ty, Error> {
    let jsx = JsxConfig::default();
    let mut parser = Parser::new(source, lex(source)?, &jsx);
    let ty = parser.type_expr()?;
    if !matches!(parser.peek(), TokenKind::Eof) {
        return Err(Error::new(
            parser.span(),
            "unexpected trailing input in type",
        ));
    }
    Ok(ty)
}

pub fn parse_externs(source: &str) -> Result<Vec<Function>, Error> {
    let program = parse(source)?;
    if !program.imports.is_empty() {
        return Err(Error::plain("SDK files may not import other modules"));
    }
    if !program.classes.is_empty() || !program.enums.is_empty() {
        return Err(Error::plain(
            "SDK files may only contain extern function declarations",
        ));
    }
    for function in &program.functions {
        if !function.external {
            return Err(Error::new(
                function.span,
                "SDK files may only contain extern function declarations",
            ));
        }
        if function.exported {
            return Err(Error::new(
                function.span,
                "SDK functions are implicit exports",
            ));
        }
    }
    Ok(program.functions)
}

#[derive(Clone, Debug)]
enum JsxProp {
    Field(String, Expr),
    Spread(Expr),
}

struct Parser<'a> {
    source: &'a str,
    tokens: Vec<Token>,
    index: usize,
    jsx: &'a JsxConfig,
}

impl<'a> Parser<'a> {
    fn new(source: &'a str, tokens: Vec<Token>, jsx: &'a JsxConfig) -> Self {
        Self {
            source,
            tokens,
            index: 0,
            jsx,
        }
    }

    fn program(mut self) -> Result<Program, Error> {
        let mut program = Program {
            imports: Vec::new(),
            types: Vec::new(),
            functions: Vec::new(),
            classes: Vec::new(),
            enums: Vec::new(),
            namespaces: Vec::new(),
        };
        self.declarations(&mut program, false)?;
        Ok(program)
    }

    fn declarations(&mut self, program: &mut Program, nested: bool) -> Result<(), Error> {
        while !matches!(self.peek(), TokenKind::Eof)
            && !(nested && matches!(self.peek(), TokenKind::RBrace))
        {
            if self.eat(&TokenKind::Import) {
                self.index -= 1;
                program.imports.push(self.import()?);
            } else if self.eat(&TokenKind::At) {
                self.index -= 1;
                let decorators = self.decorators()?;
                if matches!(self.peek(), TokenKind::Class) {
                    self.eat(&TokenKind::Export);
                    let mut class = self.class_decl()?;
                    class.decorators = decorators;
                    program.classes.push(class);
                } else if matches!(
                    self.peek(),
                    TokenKind::Export | TokenKind::Extern | TokenKind::Async | TokenKind::Function
                ) {
                    let mut function = self.function()?;
                    function.decorators = decorators;
                    program.functions.push(function);
                } else {
                    return Err(Error::new(
                        self.span(),
                        "decorators only apply to functions and classes",
                    ));
                }
            } else if self.eat(&TokenKind::Type) {
                self.index -= 1;
                program.types.push(self.type_alias()?);
            } else if self.eat(&TokenKind::Interface) {
                self.index -= 1;
                program.types.push(self.interface_decl()?);
            } else if self.eat(&TokenKind::Enum) {
                self.index -= 1;
                program.enums.push(self.enum_decl()?);
            } else if self.eat(&TokenKind::Class) {
                self.index -= 1;
                program.classes.push(self.class_decl()?);
            } else if self.eat(&TokenKind::Namespace) {
                self.index -= 1;
                let span = self.expect(&TokenKind::Namespace, "`namespace`")?;
                let (name, _) = self.expect_ident("a namespace name")?;
                self.expect(&TokenKind::LBrace, "`{` after a namespace name")?;
                program.namespaces.push(name);
                self.declarations(program, true)?;
                self.expect(&TokenKind::RBrace, "`}` after a namespace")?;
                let _ = span;
            } else if self.eat(&TokenKind::Export) {
                self.index -= 1;
                if matches!(self.peek_at(1), TokenKind::At) {
                    self.advance();
                    let decorators = self.decorators()?;
                    if matches!(self.peek(), TokenKind::Class) {
                        let mut class = self.class_decl()?;
                        class.decorators = decorators;
                        program.classes.push(class);
                    } else {
                        let mut function = self.function()?;
                        function.decorators = decorators;
                        program.functions.push(function);
                    }
                } else if matches!(self.peek_at(1), TokenKind::Class) {
                    self.advance();
                    program.classes.push(self.class_decl()?);
                } else if matches!(self.peek_at(1), TokenKind::Enum) {
                    self.advance();
                    program.enums.push(self.enum_decl()?);
                } else if matches!(self.peek_at(1), TokenKind::Type) {
                    self.advance();
                    program.types.push(self.type_alias()?);
                } else if matches!(self.peek_at(1), TokenKind::Interface) {
                    self.advance();
                    program.types.push(self.interface_decl()?);
                } else if matches!(self.peek_at(1), TokenKind::Namespace) {
                    self.advance();
                    let span = self.expect(&TokenKind::Namespace, "`namespace`")?;
                    let (name, _) = self.expect_ident("a namespace name")?;
                    self.expect(&TokenKind::LBrace, "`{` after a namespace name")?;
                    program.namespaces.push(name);
                    self.declarations(program, true)?;
                    self.expect(&TokenKind::RBrace, "`}` after a namespace")?;
                    let _ = span;
                } else {
                    program.functions.push(self.function()?);
                }
            } else if matches!(
                self.peek(),
                TokenKind::Extern | TokenKind::Async | TokenKind::Function
            ) {
                program.functions.push(self.function()?);
            } else {
                return Err(Error::new(
                    self.span(),
                    "expected `import`, `type`, `enum`, `class`, `namespace`, or `function`",
                ));
            }
        }
        Ok(())
    }

    fn peek(&self) -> &TokenKind {
        &self.tokens[self.index].kind
    }

    fn peek_at(&self, offset: usize) -> &TokenKind {
        self.tokens
            .get(self.index + offset)
            .map(|token| &token.kind)
            .unwrap_or(&TokenKind::Eof)
    }

    fn span(&self) -> Span {
        self.tokens[self.index].span
    }

    fn offset(&self) -> usize {
        self.tokens[self.index].offset
    }

    fn advance(&mut self) -> Token {
        let token = self.tokens[self.index].clone();
        if !matches!(token.kind, TokenKind::Eof) {
            self.index += 1;
        }
        token
    }

    fn eat(&mut self, kind: &TokenKind) -> bool {
        if self.peek() == kind {
            self.index += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, kind: &TokenKind, what: &str) -> Result<Span, Error> {
        if self.peek() == kind {
            let span = self.span();
            self.index += 1;
            Ok(span)
        } else {
            Err(Error::new(self.span(), format!("expected {what}")))
        }
    }

    fn expect_ident(&mut self, what: &str) -> Result<(String, Span), Error> {
        match self.peek().clone() {
            TokenKind::Ident(name) => {
                let span = self.span();
                self.advance();
                Ok((name, span))
            }
            // A small number of Node-compatible SDK names are language
            // keywords (`os.type`). Accept them where a name is expected.
            TokenKind::Type => {
                let span = self.span();
                self.advance();
                Ok(("type".to_string(), span))
            }
            _ => Err(Error::new(self.span(), format!("expected {what}"))),
        }
    }

    fn expect_string(&mut self, what: &str) -> Result<(String, Span), Error> {
        match self.peek().clone() {
            TokenKind::Str(value) => {
                let span = self.span();
                self.advance();
                Ok((value, span))
            }
            _ => Err(Error::new(self.span(), format!("expected {what}"))),
        }
    }

    /// Accept a semicolon, or JavaScript-style automatic insertion before `}`,
    /// end of file, or the next declaration/statement keyword.
    fn end_statement(&mut self) -> Result<(), Error> {
        if self.eat(&TokenKind::Semi) {
            return Ok(());
        }
        if matches!(
            self.peek(),
            TokenKind::RBrace
                | TokenKind::Eof
                | TokenKind::Let
                | TokenKind::Const
                | TokenKind::If
                | TokenKind::While
                | TokenKind::For
                | TokenKind::Do
                | TokenKind::Switch
                | TokenKind::Match
                | TokenKind::Try
                | TokenKind::With
                | TokenKind::Throw
                | TokenKind::Return
                | TokenKind::Break
                | TokenKind::Continue
                | TokenKind::Export
                | TokenKind::Extern
                | TokenKind::Function
                | TokenKind::Async
                | TokenKind::Class
                | TokenKind::Enum
                | TokenKind::Type
                | TokenKind::Import
        ) {
            return Ok(());
        }
        Err(Error::new(self.span(), "expected `;`"))
    }

    // ---- declarations ----------------------------------------------------

    fn import(&mut self) -> Result<Import, Error> {
        let span = self.expect(&TokenKind::Import, "`import`")?;
        let mut names = Vec::new();
        let mut namespace = None;

        if self.eat(&TokenKind::Star) {
            self.expect(&TokenKind::As, "`as` after `*`")?;
            let (alias, _) = self.expect_ident("a namespace name")?;
            namespace = Some(alias);
        } else if self.eat(&TokenKind::LBrace) {
            loop {
                let (imported, name_span) = self.expect_ident("an imported name")?;
                let local = if self.eat(&TokenKind::As) {
                    self.expect_ident("a local name")?.0
                } else {
                    imported.clone()
                };
                names.push(ImportName {
                    imported,
                    local,
                    span: name_span,
                });
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
                if matches!(self.peek(), TokenKind::RBrace) {
                    break;
                }
            }
            self.expect(&TokenKind::RBrace, "`}` after imports")?;
        } else {
            let (alias, _) = self.expect_ident("an import name")?;
            namespace = Some(alias);
        }

        self.expect(&TokenKind::From, "`from`")?;
        let (module, _) = self.expect_string("a module name")?;
        self.end_statement()?;
        Ok(Import {
            module,
            names,
            namespace,
            span,
        })
    }

    fn type_alias(&mut self) -> Result<TypeAlias, Error> {
        let span = self.expect(&TokenKind::Type, "`type`")?;
        let (name, _) = self.expect_ident("a type name")?;
        let params = self.type_params()?;
        self.expect(&TokenKind::Assign, "`=` in a type alias")?;
        let ty = self.type_expr()?;
        self.end_statement()?;
        Ok(TypeAlias {
            name,
            params,
            ty,
            span,
        })
    }

    fn interface_decl(&mut self) -> Result<TypeAlias, Error> {
        let span = self.expect(&TokenKind::Interface, "`interface`")?;
        let (name, _) = self.expect_ident("an interface name")?;
        let params = self.type_params()?;
        self.expect(&TokenKind::LBrace, "`{` after an interface name")?;
        let fields = self.object_fields()?;
        Ok(TypeAlias {
            name,
            params,
            ty: Ty::Object(fields),
            span,
        })
    }

    fn enum_decl(&mut self) -> Result<EnumDecl, Error> {
        let span = self.expect(&TokenKind::Enum, "`enum`")?;
        let (name, _) = self.expect_ident("an enum name")?;
        self.expect(&TokenKind::LBrace, "`{` after an enum name")?;
        let mut variants = Vec::new();
        while !matches!(self.peek(), TokenKind::RBrace | TokenKind::Eof) {
            let (variant, variant_span) = self.expect_ident("an enum variant")?;
            let mut payload = Vec::new();
            if self.eat(&TokenKind::LParen) {
                if !matches!(self.peek(), TokenKind::RParen) {
                    loop {
                        payload.push(self.type_expr()?);
                        if !self.eat(&TokenKind::Comma) {
                            break;
                        }
                        if matches!(self.peek(), TokenKind::RParen) {
                            break;
                        }
                    }
                }
                self.expect(&TokenKind::RParen, "`)` after enum payload types")?;
            }
            variants.push(EnumVariant {
                name: variant,
                payload,
                span: variant_span,
            });
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        self.expect(&TokenKind::RBrace, "`}` after enum variants")?;
        Ok(EnumDecl {
            name,
            variants,
            span,
        })
    }

    fn decorators(&mut self) -> Result<Vec<Decorator>, Error> {
        let mut decorators = Vec::new();
        while self.eat(&TokenKind::At) {
            let span = self.tokens[self.index - 1].span;
            let (first, _) = self.expect_ident("a decorator name")?;
            let mut path = vec![first];
            while self.eat(&TokenKind::Dot) {
                let (name, _) = self.expect_ident("a decorator member name")?;
                path.push(name);
            }
            let args = if self.eat(&TokenKind::LParen) {
                let args = self.call_args()?;
                self.expect(&TokenKind::RParen, "`)` after decorator arguments")?;
                args
            } else {
                Vec::new()
            };
            decorators.push(Decorator { path, args, span });
        }
        Ok(decorators)
    }

    fn class_decl(&mut self) -> Result<ClassDecl, Error> {
        let span = self.expect(&TokenKind::Class, "`class`")?;
        let (name, _) = self.expect_ident("a class name")?;
        let type_params = self.type_params()?;
        let base = if self.eat(&TokenKind::Extends) {
            Some(self.expect_ident("a base class name")?.0)
        } else {
            None
        };
        let mut base_args = Vec::new();
        if base.is_some() && self.eat(&TokenKind::Lt) {
            if !matches!(self.peek(), TokenKind::Gt) {
                loop {
                    base_args.push(self.type_expr()?);
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                    if matches!(self.peek(), TokenKind::Gt) {
                        break;
                    }
                }
            }
            self.expect_type_gt("`>` after base class type arguments")?;
        }
        let mut implements = Vec::new();
        if self.eat(&TokenKind::Implements) {
            loop {
                implements.push(self.type_expr()?);
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
        }
        self.expect(&TokenKind::LBrace, "`{` after a class header")?;
        let mut fields = Vec::new();
        let mut constructor = None;
        let mut methods = Vec::new();
        while !matches!(self.peek(), TokenKind::RBrace | TokenKind::Eof) {
            let member_span = self.span();
            let decorators = self.decorators()?;
            if matches!(self.peek(), TokenKind::Ident(name) if name == "operator") {
                self.advance();
                let operator = self.operator_symbol()?;
                let function = self.function_tail(
                    format!("__operator_{operator}"),
                    Vec::new(),
                    false,
                    false,
                    false,
                    member_span,
                )?;
                let mut function = function;
                if function.params.is_empty() {
                    function.name = match operator.as_str() {
                        "sub" => "__operator_neg".to_string(),
                        "add" => "__operator_pos".to_string(),
                        _ => function.name,
                    };
                }
                function.decorators = decorators;
                methods.push(function);
                continue;
            }
            let readonly = matches!(self.peek(), TokenKind::Ident(name) if name == "readonly")
                && matches!(self.peek_at(1), TokenKind::Ident(_));
            if readonly {
                self.advance();
            }
            let is_async = self.eat(&TokenKind::Async);
            let has_function_keyword = self.eat(&TokenKind::Function);
            let (member_name, _) = self.expect_ident("a class member name")?;
            if matches!(self.peek(), TokenKind::LParen) || has_function_keyword {
                let function = self.function_tail(
                    member_name.clone(),
                    Vec::new(),
                    false,
                    false,
                    is_async,
                    member_span,
                )?;
                let mut function = function;
                function.decorators = decorators;
                if member_name == "constructor" {
                    constructor = Some(function);
                } else {
                    methods.push(function);
                }
            } else {
                let ty = if self.eat(&TokenKind::Colon) {
                    self.type_expr()?
                } else {
                    Ty::Any
                };
                let default = if self.eat(&TokenKind::Assign) {
                    Some(self.expression()?)
                } else {
                    None
                };
                self.end_statement()?;
                fields.push(ClassField {
                    name: member_name,
                    ty,
                    mutable: true,
                    readonly,
                    default,
                    decorators,
                    span: member_span,
                });
            }
        }
        self.expect(&TokenKind::RBrace, "`}` after class members")?;
        Ok(ClassDecl {
            name,
            type_params,
            base,
            base_args,
            implements,
            fields,
            constructor,
            methods,
            decorators: Vec::new(),
            span,
        })
    }

    fn operator_symbol(&mut self) -> Result<String, Error> {
        if self.eat(&TokenKind::LBracket) {
            self.expect(&TokenKind::RBracket, "`]` after `[`")?;
            if self.eat(&TokenKind::Assign) {
                return Ok("index_set".to_string());
            }
            return Ok("index".to_string());
        }
        let (symbol, token) = match self.peek().clone() {
            TokenKind::Plus => ("add", TokenKind::Plus),
            TokenKind::Minus => ("sub", TokenKind::Minus),
            TokenKind::Star => ("mul", TokenKind::Star),
            TokenKind::Slash => ("div", TokenKind::Slash),
            TokenKind::Percent => ("rem", TokenKind::Percent),
            TokenKind::StarStar => ("pow", TokenKind::StarStar),
            TokenKind::EqEq => ("eq", TokenKind::EqEq),
            TokenKind::Ne => ("ne", TokenKind::Ne),
            TokenKind::Lt => ("lt", TokenKind::Lt),
            TokenKind::Le => ("le", TokenKind::Le),
            TokenKind::Gt => ("gt", TokenKind::Gt),
            TokenKind::Ge => ("ge", TokenKind::Ge),
            TokenKind::Amp => ("and", TokenKind::Amp),
            TokenKind::Pipe => ("or", TokenKind::Pipe),
            TokenKind::Caret => ("xor", TokenKind::Caret),
            TokenKind::Shl => ("shl", TokenKind::Shl),
            TokenKind::Shr => ("shr", TokenKind::Shr),
            TokenKind::ShrU => ("shru", TokenKind::ShrU),
            TokenKind::Bang => ("not", TokenKind::Bang),
            TokenKind::Tilde => ("bitnot", TokenKind::Tilde),
            _ => {
                return Err(Error::new(
                    self.span(),
                    "expected an overloadable operator symbol",
                ));
            }
        };
        self.expect(&token, "an operator symbol")?;
        Ok(symbol.to_string())
    }

    fn function(&mut self) -> Result<Function, Error> {
        let exported = self.eat(&TokenKind::Export);
        let external = self.eat(&TokenKind::Extern);
        let is_async = self.eat(&TokenKind::Async);
        let span = if self.eat(&TokenKind::Function) {
            self.tokens[self.index - 1].span
        } else {
            return Err(Error::new(
                self.span(),
                "expected `function` after `export`/`extern`/`async`",
            ));
        };
        let (name, _) = self.expect_ident("a function name")?;
        let type_params = self.type_params()?;
        self.function_tail(name, type_params, exported, external, is_async, span)
    }

    fn function_tail(
        &mut self,
        name: String,
        type_params: Vec<String>,
        exported: bool,
        external: bool,
        is_async: bool,
        span: Span,
    ) -> Result<Function, Error> {
        self.expect(&TokenKind::LParen, "`(` after a function name")?;
        let params = self.params()?;
        self.expect(&TokenKind::RParen, "`)` after parameters")?;
        let ret = if self.eat(&TokenKind::Colon) {
            self.type_expr()?
        } else if name == "main" {
            Ty::Int
        } else {
            Ty::Unit
        };
        let body = if external {
            self.end_statement()?;
            None
        } else {
            Some(self.block()?)
        };
        Ok(Function {
            name,
            type_params,
            params,
            ret,
            body,
            exported,
            external,
            is_async,
            decorators: Vec::new(),
            span,
        })
    }

    fn type_params(&mut self) -> Result<Vec<String>, Error> {
        if !self.eat(&TokenKind::Lt) {
            return Ok(Vec::new());
        }
        let mut params = Vec::new();
        loop {
            let (name, _) = self.expect_ident("a type parameter")?;
            params.push(name);
            if !self.eat(&TokenKind::Comma) {
                break;
            }
            if matches!(self.peek(), TokenKind::Gt) {
                break;
            }
        }
        self.expect_type_gt("`>` after type parameters")?;
        Ok(params)
    }

    fn params(&mut self) -> Result<Vec<Param>, Error> {
        let mut params = Vec::new();
        if matches!(self.peek(), TokenKind::RParen) {
            return Ok(params);
        }
        loop {
            let span = self.span();
            let rest = self.eat(&TokenKind::Ellipsis);
            let pattern = self.pattern()?;
            let ty = if self.eat(&TokenKind::Colon) {
                self.type_expr()?
            } else {
                Ty::Any
            };
            let default = if self.eat(&TokenKind::Assign) {
                Some(self.expression()?)
            } else {
                None
            };
            params.push(Param {
                pattern,
                ty,
                default,
                rest,
                span,
            });
            if !self.eat(&TokenKind::Comma) {
                break;
            }
            if matches!(self.peek(), TokenKind::RParen) {
                break;
            }
        }
        Ok(params)
    }

    fn pattern(&mut self) -> Result<Pattern, Error> {
        let span = self.span();
        if self.eat(&TokenKind::LBrace) {
            let mut fields = Vec::new();
            let mut rest = None;
            while !matches!(self.peek(), TokenKind::RBrace | TokenKind::Eof) {
                if self.eat(&TokenKind::Ellipsis) {
                    rest = Some(Box::new(self.pattern()?));
                    break;
                }
                let (name, name_span) = self.expect_ident("a destructured field name")?;
                let sub = if self.eat(&TokenKind::Colon) {
                    self.pattern_with_default()?
                } else if self.eat(&TokenKind::Assign) {
                    Pattern::Default {
                        pattern: Box::new(Pattern::Name(name.clone(), name_span)),
                        value: self.expression()?,
                        span: name_span,
                    }
                } else {
                    Pattern::Name(name.clone(), name_span)
                };
                fields.push((name, sub, name_span));
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
            self.expect(&TokenKind::RBrace, "`}` after an object pattern")?;
            return Ok(Pattern::Object { fields, rest, span });
        }
        if self.eat(&TokenKind::LBracket) {
            let mut elements = Vec::new();
            let mut rest = None;
            while !matches!(self.peek(), TokenKind::RBracket | TokenKind::Eof) {
                if self.eat(&TokenKind::Ellipsis) {
                    rest = Some(Box::new(self.pattern()?));
                    break;
                }
                elements.push(self.pattern_with_default()?);
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
            self.expect(&TokenKind::RBracket, "`]` after an array pattern")?;
            return Ok(Pattern::Array {
                elements,
                rest,
                span,
            });
        }
        let (name, name_span) = self.expect_ident("a binding name")?;
        Ok(Pattern::Name(name, name_span))
    }

    fn pattern_with_default(&mut self) -> Result<Pattern, Error> {
        let pattern = self.pattern()?;
        if self.eat(&TokenKind::Assign) {
            let span = pattern.span();
            let value = self.expression()?;
            Ok(Pattern::Default {
                pattern: Box::new(pattern),
                value,
                span,
            })
        } else {
            Ok(pattern)
        }
    }

    // ---- types -----------------------------------------------------------

    fn type_expr(&mut self) -> Result<Ty, Error> {
        let check = self.type_union()?;
        if self.eat(&TokenKind::Extends) {
            let extends = self.type_union()?;
            self.expect(&TokenKind::Question, "`?` in a conditional type")?;
            let then_ty = self.type_expr()?;
            self.expect(&TokenKind::Colon, "`:` in a conditional type")?;
            let else_ty = self.type_expr()?;
            return Ok(Ty::Conditional {
                check: Box::new(check),
                extends: Box::new(extends),
                then_ty: Box::new(then_ty),
                else_ty: Box::new(else_ty),
            });
        }
        Ok(check)
    }

    fn type_union(&mut self) -> Result<Ty, Error> {
        let mut parts = vec![self.type_intersection()?];
        while self.eat(&TokenKind::Pipe) {
            parts.push(self.type_intersection()?);
        }
        if parts.len() == 1 {
            Ok(parts.pop().expect("one part"))
        } else {
            Ok(Ty::Union(parts))
        }
    }

    fn type_intersection(&mut self) -> Result<Ty, Error> {
        let mut parts = vec![self.type_primary()?];
        while self.eat(&TokenKind::Amp) {
            parts.push(self.type_primary()?);
        }
        if parts.len() == 1 {
            Ok(parts.pop().expect("one part"))
        } else {
            Ok(Ty::Intersection(parts))
        }
    }

    fn type_primary(&mut self) -> Result<Ty, Error> {
        let mut ty = if let TokenKind::Template(parts) = self.peek().clone() {
            self.advance();
            let mut lowered = Vec::new();
            let mut simple = true;
            for part in parts {
                match part {
                    LexTemplatePart::Text(value) => lowered.push(TemplateTypePart::Text(value)),
                    LexTemplatePart::Expr(source) => {
                        simple = false;
                        lowered.push(TemplateTypePart::Type(Box::new(parse_type_source(
                            &source,
                        )?)));
                    }
                }
            }
            if simple {
                let mut text = String::new();
                for part in lowered {
                    if let TemplateTypePart::Text(value) = part {
                        text.push_str(&value);
                    }
                }
                Ty::StringLiteral(text)
            } else {
                Ty::Template(lowered)
            }
        } else if self.eat(&TokenKind::Keyof) {
            Ty::KeyOf(Box::new(self.type_primary()?))
        } else if self.eat(&TokenKind::LBrace) {
            if self.eat(&TokenKind::LBracket) {
                let (param, _) = self.expect_ident("a mapped type parameter")?;
                self.expect(&TokenKind::In, "`in` in a mapped type")?;
                let keys = self.type_expr()?;
                self.expect(&TokenKind::RBracket, "`]` after mapped type keys")?;
                self.expect(&TokenKind::Colon, "`:` in a mapped type")?;
                let value = self.type_expr()?;
                self.expect(&TokenKind::RBrace, "`}` after a mapped type")?;
                Ty::Mapped {
                    param,
                    keys: Box::new(keys),
                    value: Box::new(value),
                }
            } else {
                Ty::Object(self.object_fields()?)
            }
        } else if self.eat(&TokenKind::Null) {
            Ty::Null
        } else if self.eat(&TokenKind::Undefined) {
            Ty::Undefined
        } else if self.eat(&TokenKind::LBracket) {
            let first = self.type_expr()?;
            if self.eat(&TokenKind::Comma) {
                let mut elements = vec![first];
                if !matches!(self.peek(), TokenKind::RBracket) {
                    loop {
                        elements.push(self.type_expr()?);
                        if !self.eat(&TokenKind::Comma) {
                            break;
                        }
                        if matches!(self.peek(), TokenKind::RBracket) {
                            break;
                        }
                    }
                }
                self.expect(&TokenKind::RBracket, "`]` after a tuple type")?;
                Ty::Tuple(elements)
            } else {
                self.expect(&TokenKind::RBracket, "`]` after an array element type")?;
                Ty::Array(Box::new(first))
            }
        } else if self.eat(&TokenKind::LParen) {
            let mut inner = Vec::new();
            let mut dynamic_this = false;
            if !matches!(self.peek(), TokenKind::RParen) {
                if matches!(self.peek(), TokenKind::This)
                    && matches!(self.peek_at(1), TokenKind::Colon)
                {
                    self.advance();
                    self.advance();
                    let _this_ty = self.type_expr()?;
                    dynamic_this = true;
                    self.eat(&TokenKind::Comma);
                }
                if !matches!(self.peek(), TokenKind::RParen) {
                    loop {
                        inner.push(self.type_expr()?);
                        if !self.eat(&TokenKind::Comma) {
                            break;
                        }
                        if matches!(self.peek(), TokenKind::RParen) {
                            break;
                        }
                    }
                }
            }
            self.expect(&TokenKind::RParen, "`)` after a type")?;
            if self.eat(&TokenKind::Arrow) {
                let ret = self.type_expr()?;
                Ty::Function {
                    params: inner,
                    ret: Box::new(ret),
                    dynamic_this,
                }
            } else if inner.len() == 1 {
                inner.pop().expect("one type")
            } else {
                return Err(Error::new(
                    self.span(),
                    "expected `=>` after a function type parameter list",
                ));
            }
        } else {
            let (name, _span) = self.expect_ident("a type name")?;
            if self.eat(&TokenKind::Lt) {
                let mut args = Vec::new();
                loop {
                    args.push(self.type_expr()?);
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                    if matches!(self.peek(), TokenKind::Gt) {
                        break;
                    }
                }
                self.expect_type_gt("`>` after type arguments")?;
                Ty::Applied { name, args }
            } else {
                Ty::from_name(&name).unwrap_or(Ty::Named(name))
            }
        };

        while self.eat(&TokenKind::LBracket) {
            self.expect(&TokenKind::RBracket, "`]` in an array type")?;
            ty = Ty::Array(Box::new(ty));
        }
        Ok(ty)
    }

    fn object_fields(&mut self) -> Result<Vec<Field>, Error> {
        let mut fields = Vec::new();
        loop {
            if matches!(self.peek(), TokenKind::RBrace) {
                break;
            }
            let readonly = matches!(self.peek(), TokenKind::Ident(name) if name == "readonly")
                && matches!(self.peek_at(1), TokenKind::Ident(_));
            if readonly {
                self.advance();
            }
            let (name, span) = self.expect_ident("a field name")?;
            let optional = self.eat(&TokenKind::Question);
            self.expect(&TokenKind::Colon, "`:` after a field name")?;
            let ty = self.type_expr()?;
            fields.push(Field {
                name,
                ty,
                optional,
                readonly,
                span,
            });
            if !self.eat(&TokenKind::Comma) && !self.eat(&TokenKind::Semi) {
                break;
            }
        }
        self.expect(&TokenKind::RBrace, "`}` after object fields")?;
        Ok(fields)
    }

    /// Consume `>` in a type argument list, splitting the lexer's `>>` and
    /// `>>>` tokens so nested generics such as `Map<string, Array<number>>`
    /// parse correctly.
    fn expect_type_gt(&mut self, what: &str) -> Result<(), Error> {
        let span = self.span();
        match self.peek().clone() {
            TokenKind::Gt => {
                self.advance();
                Ok(())
            }
            TokenKind::Shr => {
                self.tokens[self.index].kind = TokenKind::Gt;
                self.tokens.insert(
                    self.index + 1,
                    Token {
                        kind: TokenKind::Gt,
                        span,
                        offset: self.offset(),
                    },
                );
                self.advance();
                Ok(())
            }
            TokenKind::ShrU => {
                self.tokens[self.index].kind = TokenKind::Gt;
                let offset = self.offset();
                self.tokens.insert(
                    self.index + 1,
                    Token {
                        kind: TokenKind::Gt,
                        span,
                        offset,
                    },
                );
                self.tokens.insert(
                    self.index + 2,
                    Token {
                        kind: TokenKind::Gt,
                        span,
                        offset,
                    },
                );
                self.advance();
                Ok(())
            }
            _ => Err(Error::new(self.span(), format!("expected {what}"))),
        }
    }

    // ---- statements ------------------------------------------------------

    fn block(&mut self) -> Result<Block, Error> {
        let span = self.expect(&TokenKind::LBrace, "`{`")?;
        let mut statements = Vec::new();
        while !matches!(self.peek(), TokenKind::RBrace | TokenKind::Eof) {
            statements.push(self.statement()?);
        }
        self.expect(&TokenKind::RBrace, "`}`")?;
        Ok(Block { statements, span })
    }

    fn statement(&mut self) -> Result<Stmt, Error> {
        if let TokenKind::Ident(_) = self.peek()
            && matches!(self.peek_at(1), TokenKind::Colon)
        {
            let (label, span) = self.expect_ident("a label")?;
            self.expect(&TokenKind::Colon, "`:` after a label")?;
            let statement = self.statement()?;
            return Ok(Stmt::Labeled {
                label,
                statement: Box::new(statement),
                span,
            });
        }
        if self.eat(&TokenKind::Let) {
            return self.let_statement(true);
        }
        if self.eat(&TokenKind::Const) {
            return self.let_statement(false);
        }
        if self.eat(&TokenKind::If) {
            return self.if_statement();
        }
        if self.eat(&TokenKind::While) {
            return self.while_statement();
        }
        if self.eat(&TokenKind::Do) {
            return self.do_while_statement();
        }
        if self.eat(&TokenKind::For) {
            return self.for_statement();
        }
        if self.eat(&TokenKind::Switch) {
            return self.switch_statement(true);
        }
        if self.eat(&TokenKind::Match) {
            return self.switch_statement(false);
        }
        if self.eat(&TokenKind::Try) {
            return self.try_statement();
        }
        if self.eat(&TokenKind::With) {
            let span = self.tokens[self.index - 1].span;
            let parenthesized = self.eat(&TokenKind::LParen);
            let object = self.expression()?;
            if parenthesized {
                self.expect(&TokenKind::RParen, "`)` after a `with` object")?;
            }
            let body = self.block()?;
            return Ok(Stmt::With { object, body, span });
        }
        if self.eat(&TokenKind::Throw) {
            let span = self.tokens[self.index - 1].span;
            let value = self.expression()?;
            self.end_statement()?;
            return Ok(Stmt::Throw { value, span });
        }
        if matches!(self.peek(), TokenKind::Return) {
            let span = self.span();
            self.advance();
            let value = if matches!(self.peek(), TokenKind::Semi | TokenKind::RBrace)
                || matches!(self.peek(), TokenKind::Eof)
            {
                None
            } else {
                Some(self.expression()?)
            };
            self.end_statement()?;
            return Ok(Stmt::Return { value, span });
        }
        if matches!(self.peek(), TokenKind::Break) {
            let span = self.span();
            self.advance();
            let label = if let TokenKind::Ident(_) = self.peek() {
                Some(self.expect_ident("a label")?.0)
            } else {
                None
            };
            self.end_statement()?;
            return Ok(Stmt::Break { label, span });
        }
        if matches!(self.peek(), TokenKind::Continue) {
            let span = self.span();
            self.advance();
            let label = if let TokenKind::Ident(_) = self.peek() {
                Some(self.expect_ident("a label")?.0)
            } else {
                None
            };
            self.end_statement()?;
            return Ok(Stmt::Continue { label, span });
        }

        self.simple_statement()
    }

    fn simple_statement(&mut self) -> Result<Stmt, Error> {
        let expression = self.expression()?;
        let span = expression.span();
        if self.eat(&TokenKind::Assign) {
            if !is_assignable(&expression) {
                return Err(Error::new(span, "invalid assignment target"));
            }
            let value = self.expression()?;
            self.end_statement()?;
            return Ok(Stmt::Assign {
                target: expression,
                value,
                span,
            });
        }
        if let Some(op) = self.eat_compound_assign() {
            if !is_assignable(&expression) {
                return Err(Error::new(span, "invalid assignment target"));
            }
            let value = self.expression()?;
            self.end_statement()?;
            return Ok(Stmt::CompoundAssign {
                target: expression,
                op,
                value,
                span,
            });
        }
        self.end_statement()?;
        Ok(Stmt::Expr(expression))
    }

    fn eat_compound_assign(&mut self) -> Option<BinaryOp> {
        let op = match self.peek() {
            TokenKind::PlusAssign => BinaryOp::Add,
            TokenKind::MinusAssign => BinaryOp::Sub,
            TokenKind::StarAssign => BinaryOp::Mul,
            TokenKind::StarStarAssign => BinaryOp::Pow,
            TokenKind::SlashAssign => BinaryOp::Div,
            TokenKind::PercentAssign => BinaryOp::Rem,
            TokenKind::AmpAssign => BinaryOp::BitAnd,
            TokenKind::PipeAssign => BinaryOp::BitOr,
            TokenKind::CaretAssign => BinaryOp::BitXor,
            TokenKind::AndAndAssign => BinaryOp::And,
            TokenKind::OrOrAssign => BinaryOp::Or,
            TokenKind::QuestionQuestionAssign => BinaryOp::Nullish,
            TokenKind::ShlAssign => BinaryOp::Shl,
            TokenKind::ShrAssign => BinaryOp::Shr,
            TokenKind::ShrUAssign => BinaryOp::ShrU,
            _ => return None,
        };
        self.advance();
        Some(op)
    }

    fn let_statement(&mut self, mutable: bool) -> Result<Stmt, Error> {
        let span = self.tokens[self.index - 1].span;
        let pattern = self.pattern()?;
        let ty = if self.eat(&TokenKind::Colon) {
            Some(self.type_expr()?)
        } else {
            None
        };
        self.expect(&TokenKind::Assign, "`=` after a binding")?;
        let value = self.expression()?;
        self.end_statement()?;
        Ok(Stmt::Let {
            pattern,
            mutable,
            ty,
            value,
            span,
        })
    }

    fn if_statement(&mut self) -> Result<Stmt, Error> {
        let span = self.tokens[self.index - 1].span;
        let parenthesized = self.eat(&TokenKind::LParen);
        let condition = self.expression()?;
        if parenthesized {
            self.expect(&TokenKind::RParen, "`)` after an `if` condition")?;
        }
        let then_block = self.block()?;
        let else_block = if self.eat(&TokenKind::Else) {
            if matches!(self.peek(), TokenKind::If) {
                let span = self.span();
                self.advance();
                let nested = self.if_statement()?;
                Some(Block {
                    statements: vec![nested],
                    span,
                })
            } else {
                Some(self.block()?)
            }
        } else {
            None
        };
        Ok(Stmt::If {
            condition,
            then_block,
            else_block,
            span,
        })
    }

    fn while_statement(&mut self) -> Result<Stmt, Error> {
        let span = self.tokens[self.index - 1].span;
        let parenthesized = self.eat(&TokenKind::LParen);
        let condition = self.expression()?;
        if parenthesized {
            self.expect(&TokenKind::RParen, "`)` after a `while` condition")?;
        }
        let body = self.block()?;
        Ok(Stmt::While {
            condition,
            body,
            span,
        })
    }

    fn do_while_statement(&mut self) -> Result<Stmt, Error> {
        let span = self.tokens[self.index - 1].span;
        let body = self.block()?;
        self.expect(&TokenKind::While, "`while` after a `do` block")?;
        let parenthesized = self.eat(&TokenKind::LParen);
        let condition = self.expression()?;
        if parenthesized {
            self.expect(&TokenKind::RParen, "`)` after a `do...while` condition")?;
        }
        self.end_statement()?;
        Ok(Stmt::DoWhile {
            body,
            condition,
            span,
        })
    }

    fn for_statement(&mut self) -> Result<Stmt, Error> {
        let span = self.tokens[self.index - 1].span;
        self.expect(&TokenKind::LParen, "`(` after `for`")?;

        // Try `for (pattern of expr)`.
        let save = self.index;
        let (mutable, ty) = if self.eat(&TokenKind::Let) {
            (true, None)
        } else if self.eat(&TokenKind::Const) {
            (false, None)
        } else {
            (true, None)
        };
        if let Ok(pattern) = self.pattern() {
            let ty = if self.eat(&TokenKind::Colon) {
                Some(self.type_expr()?)
            } else {
                ty
            };
            if self.eat(&TokenKind::Of) {
                let iterable = self.expression()?;
                self.expect(&TokenKind::RParen, "`)` after `for...of`")?;
                let body = self.block()?;
                return Ok(Stmt::ForOf {
                    pattern,
                    mutable,
                    ty,
                    iterable,
                    body,
                    span,
                });
            }
            if self.eat(&TokenKind::In) {
                let object = self.expression()?;
                self.expect(&TokenKind::RParen, "`)` after `for...in`")?;
                let body = self.block()?;
                return Ok(Stmt::ForIn {
                    pattern,
                    mutable,
                    ty,
                    object,
                    body,
                    span,
                });
            }
        }
        self.index = save;

        let init = if matches!(self.peek(), TokenKind::Semi) {
            None
        } else if self.eat(&TokenKind::Let) {
            Some(Box::new(self.let_statement(true)?))
        } else if self.eat(&TokenKind::Const) {
            Some(Box::new(self.let_statement(false)?))
        } else {
            Some(Box::new(self.simple_statement()?))
        };
        let condition = if matches!(self.peek(), TokenKind::Semi) {
            None
        } else {
            Some(self.expression()?)
        };
        self.expect(&TokenKind::Semi, "`;` after a `for` condition")?;
        let update = if matches!(self.peek(), TokenKind::RParen) {
            None
        } else {
            Some(Box::new(self.simple_statement_no_semi()?))
        };
        self.expect(&TokenKind::RParen, "`)` after a `for` header")?;
        let body = self.block()?;
        Ok(Stmt::For {
            init,
            condition,
            update,
            body,
            span,
        })
    }

    fn simple_statement_no_semi(&mut self) -> Result<Stmt, Error> {
        let expression = self.expression()?;
        let span = expression.span();
        if self.eat(&TokenKind::Assign) {
            if !is_assignable(&expression) {
                return Err(Error::new(span, "invalid assignment target"));
            }
            let value = self.expression()?;
            return Ok(Stmt::Assign {
                target: expression,
                value,
                span,
            });
        }
        if let Some(op) = self.eat_compound_assign() {
            if !is_assignable(&expression) {
                return Err(Error::new(span, "invalid assignment target"));
            }
            let value = self.expression()?;
            return Ok(Stmt::CompoundAssign {
                target: expression,
                op,
                value,
                span,
            });
        }
        Ok(Stmt::Expr(expression))
    }

    fn switch_statement(&mut self, fallthrough: bool) -> Result<Stmt, Error> {
        let span = self.tokens[self.index - 1].span;
        let parenthesized = self.eat(&TokenKind::LParen);
        let value = self.expression()?;
        if parenthesized {
            self.expect(&TokenKind::RParen, "`)` after a switch value")?;
        }
        self.expect(&TokenKind::LBrace, "`{` after a switch value")?;
        let mut cases = Vec::new();
        let mut default = None;
        while !matches!(self.peek(), TokenKind::RBrace | TokenKind::Eof) {
            if self.eat(&TokenKind::Case) {
                let case_span = self.tokens[self.index - 1].span;
                let case_value = self.expression()?;
                let arrow = self.eat(&TokenKind::Arrow);
                if !arrow && !self.eat(&TokenKind::Colon) {
                    return Err(Error::new(self.span(), "expected `:` or `=>` after `case`"));
                }
                let body = if arrow && matches!(self.peek(), TokenKind::LBrace) {
                    self.block()?
                } else {
                    self.case_block()?
                };
                cases.push(SwitchCase {
                    value: case_value,
                    body,
                    span: case_span,
                });
            } else if self.eat(&TokenKind::Default) {
                let arrow = self.eat(&TokenKind::Arrow);
                if !arrow && !self.eat(&TokenKind::Colon) {
                    return Err(Error::new(
                        self.span(),
                        "expected `:` or `=>` after `default`",
                    ));
                }
                default = Some(
                    if arrow && matches!(self.peek(), TokenKind::LBrace) {
                        Some(self.block()?)
                    } else {
                        Some(self.case_block()?)
                    }
                    .expect("default block"),
                );
            } else {
                return Err(Error::new(
                    self.span(),
                    "expected `case`, `default`, or `}`",
                ));
            }
        }
        self.expect(&TokenKind::RBrace, "`}` after switch cases")?;
        Ok(Stmt::Switch {
            value,
            cases,
            default,
            fallthrough,
            span,
        })
    }

    fn case_block(&mut self) -> Result<Block, Error> {
        let span = self.span();
        let mut statements = Vec::new();
        while !matches!(
            self.peek(),
            TokenKind::Case | TokenKind::Default | TokenKind::RBrace | TokenKind::Eof
        ) {
            if matches!(self.peek(), TokenKind::LBrace) {
                let block = self.block()?;
                statements.extend(block.statements);
            } else {
                statements.push(self.statement()?);
            }
        }
        Ok(Block { statements, span })
    }

    fn try_statement(&mut self) -> Result<Stmt, Error> {
        let span = self.tokens[self.index - 1].span;
        let body = self.block()?;
        let mut catch = None;
        let mut finally = None;
        if self.eat(&TokenKind::Catch) {
            let catch_span = self.tokens[self.index - 1].span;
            let parenthesized = self.eat(&TokenKind::LParen);
            let pattern = self.pattern()?;
            if parenthesized {
                self.expect(&TokenKind::RParen, "`)` after a catch binding")?;
            }
            let body = self.block()?;
            catch = Some(CatchClause {
                pattern,
                body,
                span: catch_span,
            });
        }
        if self.eat(&TokenKind::Finally) {
            finally = Some(self.block()?);
        }
        if catch.is_none() && finally.is_none() {
            return Err(Error::new(
                span,
                "a `try` needs a `catch` or a `finally` block",
            ));
        }
        Ok(Stmt::Try {
            body,
            catch,
            finally,
            span,
        })
    }

    // ---- expressions -----------------------------------------------------

    fn expression(&mut self) -> Result<Expr, Error> {
        self.ternary()
    }

    fn ternary(&mut self) -> Result<Expr, Error> {
        let condition = self.nullish()?;
        if self.eat(&TokenKind::Question) {
            let span = condition.span();
            let then_value = self.expression()?;
            self.expect(&TokenKind::Colon, "`:` in a ternary expression")?;
            let else_value = self.ternary()?;
            return Ok(Expr::Ternary {
                condition: Box::new(condition),
                then_value: Box::new(then_value),
                else_value: Box::new(else_value),
                span,
            });
        }
        Ok(condition)
    }

    fn nullish(&mut self) -> Result<Expr, Error> {
        let mut left = self.or()?;
        while self.eat(&TokenKind::QuestionQuestion) {
            let right = self.or()?;
            let span = left.span();
            left = Expr::Binary {
                op: BinaryOp::Nullish,
                left: Box::new(left),
                right: Box::new(right),
                span,
            };
        }
        Ok(left)
    }

    fn or(&mut self) -> Result<Expr, Error> {
        let mut left = self.and()?;
        while self.eat(&TokenKind::OrOr) {
            let right = self.and()?;
            let span = left.span();
            left = binary(BinaryOp::Or, left, right, span);
        }
        Ok(left)
    }

    fn and(&mut self) -> Result<Expr, Error> {
        let mut left = self.bit_or()?;
        while self.eat(&TokenKind::AndAnd) {
            let right = self.bit_or()?;
            let span = left.span();
            left = binary(BinaryOp::And, left, right, span);
        }
        Ok(left)
    }

    fn bit_or(&mut self) -> Result<Expr, Error> {
        let mut left = self.bit_xor()?;
        while self.eat(&TokenKind::Pipe) {
            let right = self.bit_xor()?;
            let span = left.span();
            left = binary(BinaryOp::BitOr, left, right, span);
        }
        Ok(left)
    }

    fn bit_xor(&mut self) -> Result<Expr, Error> {
        let mut left = self.bit_and()?;
        while self.eat(&TokenKind::Caret) {
            let right = self.bit_and()?;
            let span = left.span();
            left = binary(BinaryOp::BitXor, left, right, span);
        }
        Ok(left)
    }

    fn bit_and(&mut self) -> Result<Expr, Error> {
        let mut left = self.equality()?;
        while self.eat(&TokenKind::Amp) {
            let right = self.equality()?;
            let span = left.span();
            left = binary(BinaryOp::BitAnd, left, right, span);
        }
        Ok(left)
    }

    fn equality(&mut self) -> Result<Expr, Error> {
        let mut left = self.comparison()?;
        loop {
            let op = if self.eat(&TokenKind::EqEq) {
                BinaryOp::Eq
            } else if self.eat(&TokenKind::Ne) {
                BinaryOp::Ne
            } else {
                break;
            };
            let right = self.comparison()?;
            let span = left.span();
            left = binary(op, left, right, span);
        }
        Ok(left)
    }

    fn comparison(&mut self) -> Result<Expr, Error> {
        let mut left = self.shift()?;
        loop {
            let op = if self.eat(&TokenKind::Lt) {
                BinaryOp::Lt
            } else if self.eat(&TokenKind::Le) {
                BinaryOp::Le
            } else if self.eat(&TokenKind::Gt) {
                BinaryOp::Gt
            } else if self.eat(&TokenKind::Ge) {
                BinaryOp::Ge
            } else {
                break;
            };
            let right = self.shift()?;
            let span = left.span();
            left = binary(op, left, right, span);
        }
        Ok(left)
    }

    fn shift(&mut self) -> Result<Expr, Error> {
        let mut left = self.term()?;
        loop {
            let op = if self.eat(&TokenKind::Shl) {
                BinaryOp::Shl
            } else if self.eat(&TokenKind::Shr) {
                BinaryOp::Shr
            } else if self.eat(&TokenKind::ShrU) {
                BinaryOp::ShrU
            } else {
                break;
            };
            let right = self.term()?;
            let span = left.span();
            left = binary(op, left, right, span);
        }
        Ok(left)
    }

    fn term(&mut self) -> Result<Expr, Error> {
        let mut left = self.factor()?;
        loop {
            let op = if self.eat(&TokenKind::Plus) {
                BinaryOp::Add
            } else if self.eat(&TokenKind::Minus) {
                BinaryOp::Sub
            } else {
                break;
            };
            let right = self.factor()?;
            let span = left.span();
            left = binary(op, left, right, span);
        }
        Ok(left)
    }

    fn factor(&mut self) -> Result<Expr, Error> {
        let mut left = self.power()?;
        loop {
            let op = if self.eat(&TokenKind::Star) {
                BinaryOp::Mul
            } else if self.eat(&TokenKind::Slash) {
                BinaryOp::Div
            } else if self.eat(&TokenKind::Percent) {
                BinaryOp::Rem
            } else {
                break;
            };
            let right = self.power()?;
            let span = left.span();
            left = binary(op, left, right, span);
        }
        Ok(left)
    }

    fn power(&mut self) -> Result<Expr, Error> {
        let left = self.unary()?;
        if self.eat(&TokenKind::StarStar) {
            let right = self.power()?;
            let span = left.span();
            return Ok(binary(BinaryOp::Pow, left, right, span));
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Expr, Error> {
        if self.eat(&TokenKind::Minus) {
            let span = self.tokens[self.index - 1].span;
            let value = self.unary()?;
            return Ok(Expr::Unary {
                op: UnaryOp::Neg,
                value: Box::new(value),
                span,
            });
        }
        if self.eat(&TokenKind::Bang) {
            let span = self.tokens[self.index - 1].span;
            let value = self.unary()?;
            return Ok(Expr::Unary {
                op: UnaryOp::Not,
                value: Box::new(value),
                span,
            });
        }
        if self.eat(&TokenKind::Tilde) {
            let span = self.tokens[self.index - 1].span;
            let value = self.unary()?;
            return Ok(Expr::Unary {
                op: UnaryOp::BitNot,
                value: Box::new(value),
                span,
            });
        }
        if self.eat(&TokenKind::PlusPlus) {
            let span = self.tokens[self.index - 1].span;
            let target = self.unary()?;
            return Ok(Expr::Update {
                target: Box::new(target),
                op: UpdateOp::Increment,
                prefix: true,
                span,
            });
        }
        if self.eat(&TokenKind::MinusMinus) {
            let span = self.tokens[self.index - 1].span;
            let target = self.unary()?;
            return Ok(Expr::Update {
                target: Box::new(target),
                op: UpdateOp::Decrement,
                prefix: true,
                span,
            });
        }
        if self.eat(&TokenKind::Delete) {
            let span = self.tokens[self.index - 1].span;
            let target = self.unary()?;
            if !matches!(target, Expr::Member { .. } | Expr::Index { .. }) {
                return Err(Error::new(
                    span,
                    "`delete` needs an object field or collection entry",
                ));
            }
            return Ok(Expr::Delete {
                target: Box::new(target),
                span,
            });
        }
        if self.eat(&TokenKind::Await) {
            let span = self.tokens[self.index - 1].span;
            let value = self.unary()?;
            return Ok(Expr::Await {
                value: Box::new(value),
                span,
            });
        }
        if self.is_async_arrow() || self.is_arrow() {
            return self.arrow_function();
        }
        self.postfix()
    }

    fn new_expression(&mut self) -> Result<Expr, Error> {
        let span = self.tokens[self.index - 1].span;
        let (first, _) = self.expect_ident("a class name after `new`")?;
        let mut callee = Expr::Var(first, span);
        while self.eat(&TokenKind::Dot) {
            let (name, _) = self.expect_ident("a property name")?;
            callee = Expr::Member {
                object: Box::new(callee),
                name,
                span,
            };
        }
        let mut type_args = Vec::new();
        if self.eat(&TokenKind::Lt) {
            if !matches!(self.peek(), TokenKind::Gt) {
                loop {
                    type_args.push(self.type_expr()?);
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                    if matches!(self.peek(), TokenKind::Gt) {
                        break;
                    }
                }
            }
            self.expect_type_gt("`>` after constructor type arguments")?;
        }
        self.expect(&TokenKind::LParen, "`(` after a class name")?;
        let args = self.call_args()?;
        self.expect(&TokenKind::RParen, "`)` after constructor arguments")?;
        Ok(Expr::New {
            callee: Box::new(callee),
            args,
            type_args,
            span,
        })
    }

    fn postfix(&mut self) -> Result<Expr, Error> {
        let mut expression = self.primary()?;
        loop {
            if matches!(self.peek(), TokenKind::Lt)
                && matches!(
                    expression,
                    Expr::Var(..) | Expr::Member { .. } | Expr::OptionalMember { .. }
                )
                && let Some(call) = self.try_generic_call(&expression)?
            {
                expression = call;
                continue;
            }
            if self.eat(&TokenKind::Dot) {
                let (name, _) = self.expect_ident("a property name")?;
                let span = expression.span();
                expression = if is_optional_chain(&expression) {
                    Expr::OptionalMember {
                        object: Box::new(expression),
                        name,
                        span,
                    }
                } else {
                    Expr::Member {
                        object: Box::new(expression),
                        name,
                        span,
                    }
                };
            } else if self.eat(&TokenKind::QuestionDot) {
                if self.eat(&TokenKind::LParen) {
                    let span = expression.span();
                    let args = self.call_args()?;
                    self.expect(&TokenKind::RParen, "`)` after arguments")?;
                    expression = Expr::Call {
                        callee: Box::new(expression),
                        args,
                        type_args: Vec::new(),
                        optional: true,
                        span,
                    };
                } else if self.eat(&TokenKind::LBracket) {
                    let span = expression.span();
                    let index = self.expression()?;
                    self.expect(&TokenKind::RBracket, "`]` after an index")?;
                    expression = Expr::OptionalIndex {
                        object: Box::new(expression),
                        index: Box::new(index),
                        span,
                    };
                } else {
                    let (name, _) = self.expect_ident("a property name")?;
                    let span = expression.span();
                    expression = Expr::OptionalMember {
                        object: Box::new(expression),
                        name,
                        span,
                    };
                }
            } else if self.eat(&TokenKind::LBracket) {
                let span = expression.span();
                let index = self.expression()?;
                self.expect(&TokenKind::RBracket, "`]` after an index")?;
                expression = if is_optional_chain(&expression) {
                    Expr::OptionalIndex {
                        object: Box::new(expression),
                        index: Box::new(index),
                        span,
                    }
                } else {
                    Expr::Index {
                        object: Box::new(expression),
                        index: Box::new(index),
                        span,
                    }
                };
            } else if self.eat(&TokenKind::LParen) {
                let span = expression.span();
                let optional = is_optional_chain(&expression);
                let args = self.call_args()?;
                self.expect(&TokenKind::RParen, "`)` after arguments")?;
                expression = Expr::Call {
                    callee: Box::new(expression),
                    args,
                    type_args: Vec::new(),
                    optional,
                    span,
                };
            } else if self.eat(&TokenKind::PlusPlus) {
                let span = expression.span();
                expression = Expr::Update {
                    target: Box::new(expression),
                    op: UpdateOp::Increment,
                    prefix: false,
                    span,
                };
            } else if self.eat(&TokenKind::MinusMinus) {
                let span = expression.span();
                expression = Expr::Update {
                    target: Box::new(expression),
                    op: UpdateOp::Decrement,
                    prefix: false,
                    span,
                };
            } else if self.eat(&TokenKind::Bang) {
                let span = expression.span();
                expression = Expr::NonNull {
                    value: Box::new(expression),
                    span,
                };
            } else if matches!(self.peek(), TokenKind::Template(_)) {
                let span = expression.span();
                let token = self.advance();
                let TokenKind::Template(parts) = token.kind else {
                    unreachable!("template token")
                };
                let (strings, exprs) = self.template_parts(parts)?;
                let strings_array = Expr::Array(
                    strings
                        .into_iter()
                        .map(|text| ArrayEntry::Value(Expr::Str(text, span)))
                        .collect(),
                    span,
                );
                let mut args = vec![CallArg::Value(strings_array)];
                args.extend(exprs.into_iter().map(CallArg::Value));
                expression = Expr::Call {
                    callee: Box::new(expression),
                    args,
                    type_args: Vec::new(),
                    optional: false,
                    span,
                };
            } else {
                break;
            }
        }
        Ok(expression)
    }

    fn try_generic_call(&mut self, callee: &Expr) -> Result<Option<Expr>, Error> {
        let saved = self.index;
        self.advance();
        let mut type_args = Vec::new();
        let parsed = (|| -> Result<(), Error> {
            if !matches!(self.peek(), TokenKind::Gt) {
                loop {
                    type_args.push(self.type_expr()?);
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                    if matches!(self.peek(), TokenKind::Gt) {
                        break;
                    }
                }
            }
            self.expect_type_gt("`>` after type arguments")?;
            Ok(())
        })();
        if parsed.is_err() || !matches!(self.peek(), TokenKind::LParen) {
            self.index = saved;
            return Ok(None);
        }
        let span = callee.span();
        self.advance();
        let args = self.call_args()?;
        self.expect(&TokenKind::RParen, "`)` after arguments")?;
        Ok(Some(Expr::Call {
            callee: Box::new(callee.clone()),
            args,
            type_args,
            optional: false,
            span,
        }))
    }

    fn call_args(&mut self) -> Result<Vec<CallArg>, Error> {
        let mut args = Vec::new();
        if matches!(self.peek(), TokenKind::RParen) {
            return Ok(args);
        }
        loop {
            if self.eat(&TokenKind::Ellipsis) {
                let span = self.tokens[self.index - 1].span;
                args.push(CallArg::Spread(self.expression()?, span));
            } else {
                args.push(CallArg::Value(self.expression()?));
            }
            if !self.eat(&TokenKind::Comma) {
                break;
            }
            if matches!(self.peek(), TokenKind::RParen) {
                break;
            }
        }
        Ok(args)
    }

    fn primary(&mut self) -> Result<Expr, Error> {
        let span = self.span();
        match self.peek().clone() {
            TokenKind::Int(value) => {
                self.advance();
                Ok(Expr::Int(value, span))
            }
            TokenKind::Long(value) => {
                self.advance();
                Ok(Expr::Long(value, span))
            }
            TokenKind::Float(value) => {
                self.advance();
                Ok(Expr::Float(value, span))
            }
            TokenKind::Str(value) => {
                self.advance();
                Ok(Expr::Str(value, span))
            }
            TokenKind::Template(parts) => {
                self.advance();
                self.template(parts, span)
            }
            TokenKind::True => {
                self.advance();
                Ok(Expr::Bool(true, span))
            }
            TokenKind::False => {
                self.advance();
                Ok(Expr::Bool(false, span))
            }
            TokenKind::Null => {
                self.advance();
                Ok(Expr::Null(span))
            }
            TokenKind::Undefined => {
                self.advance();
                Ok(Expr::Undefined(span))
            }
            TokenKind::This => {
                self.advance();
                Ok(Expr::Var("this".to_string(), span))
            }
            TokenKind::New => {
                self.advance();
                self.new_expression()
            }
            TokenKind::Ident(name) => {
                self.advance();
                Ok(Expr::Var(name, span))
            }
            // Node-compatible `os.type()`: the keyword is a variable name only
            // when it appears in expression position.
            TokenKind::Type => {
                self.advance();
                Ok(Expr::Var("type".to_string(), span))
            }
            TokenKind::LParen => {
                self.advance();
                let value = self.expression()?;
                self.expect(&TokenKind::RParen, "`)`")?;
                Ok(value)
            }
            TokenKind::LBracket => self.array_literal(),
            TokenKind::LBrace => self.object_literal(),
            TokenKind::Lt => self.jsx_element(),
            TokenKind::Function => self.function_expression(),
            TokenKind::Punct(ch) => Err(Error::new(span, format!("unexpected character '{ch}'"))),
            TokenKind::Eof => Err(Error::new(span, "unexpected end of file")),
            _ => Err(Error::new(span, "expected an expression")),
        }
    }

    fn template(&mut self, parts: Vec<LexTemplatePart>, span: Span) -> Result<Expr, Error> {
        let mut lowered = Vec::new();
        for part in parts {
            match part {
                LexTemplatePart::Text(text) => lowered.push(TemplatePart::Text(text)),
                LexTemplatePart::Expr(source) => {
                    lowered.push(TemplatePart::Expr(parse_expression_source(
                        &source, self.jsx,
                    )?));
                }
            }
        }
        Ok(Expr::Template(lowered, span))
    }

    fn template_parts(
        &mut self,
        parts: Vec<LexTemplatePart>,
    ) -> Result<(Vec<String>, Vec<Expr>), Error> {
        let mut strings = Vec::new();
        let mut expressions = Vec::new();
        let mut current = String::new();
        for part in parts {
            match part {
                LexTemplatePart::Text(text) => current.push_str(&text),
                LexTemplatePart::Expr(source) => {
                    strings.push(std::mem::take(&mut current));
                    expressions.push(parse_expression_source(&source, self.jsx)?);
                }
            }
        }
        strings.push(current);
        Ok((strings, expressions))
    }

    fn array_literal(&mut self) -> Result<Expr, Error> {
        let span = self.expect(&TokenKind::LBracket, "`[`")?;
        let mut values = Vec::new();
        if !matches!(self.peek(), TokenKind::RBracket) {
            loop {
                if self.eat(&TokenKind::Ellipsis) {
                    let spread_span = self.tokens[self.index - 1].span;
                    values.push(ArrayEntry::Spread(self.expression()?, spread_span));
                } else {
                    values.push(ArrayEntry::Value(self.expression()?));
                }
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
                if matches!(self.peek(), TokenKind::RBracket) {
                    break;
                }
            }
        }
        self.expect(&TokenKind::RBracket, "`]` after array elements")?;
        Ok(Expr::Array(values, span))
    }

    fn object_literal(&mut self) -> Result<Expr, Error> {
        let span = self.expect(&TokenKind::LBrace, "`{`")?;
        let mut entries = Vec::new();
        if !matches!(self.peek(), TokenKind::RBrace) {
            loop {
                if self.eat(&TokenKind::Ellipsis) {
                    let value_span = self.tokens[self.index - 1].span;
                    let value = self.expression()?;
                    entries.push(ObjectEntry::Spread {
                        value,
                        span: value_span,
                    });
                } else {
                    let (name, name_span) = match self.peek().clone() {
                        TokenKind::Ident(name) => {
                            let span = self.span();
                            self.advance();
                            (name, span)
                        }
                        TokenKind::Str(name) => {
                            let span = self.span();
                            self.advance();
                            (name, span)
                        }
                        _ => {
                            return Err(Error::new(
                                self.span(),
                                "expected an object property name",
                            ));
                        }
                    };
                    let value = if self.eat(&TokenKind::Colon) {
                        self.expression()?
                    } else {
                        Expr::Var(name.clone(), name_span)
                    };
                    entries.push(ObjectEntry::Field {
                        name,
                        value,
                        span: name_span,
                    });
                }
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
                if matches!(self.peek(), TokenKind::RBrace) {
                    break;
                }
            }
        }
        self.expect(&TokenKind::RBrace, "`}` after object properties")?;
        Ok(Expr::Object(entries, span))
    }

    fn function_expression(&mut self) -> Result<Expr, Error> {
        let span = self.span();
        self.eat(&TokenKind::Function);
        if matches!(self.peek(), TokenKind::Ident(_))
            && matches!(self.peek_at(1), TokenKind::LParen)
        {
            self.advance();
        }
        self.expect(&TokenKind::LParen, "`(` after `function`")?;
        let (this_ty, params) = self.params_with_this()?;
        self.expect(&TokenKind::RParen, "`)` after parameters")?;
        let ret = if self.eat(&TokenKind::Colon) {
            self.type_expr()?
        } else {
            Ty::Any
        };
        let body = self.block()?;
        Ok(Expr::Closure {
            id: fresh_closure_id(),
            params,
            ret,
            body,
            is_async: false,
            dynamic_this: true,
            this_ty,
            span,
        })
    }

    fn params_with_this(&mut self) -> Result<(Option<Ty>, Vec<Param>), Error> {
        let mut this_ty = None;
        if matches!(self.peek(), TokenKind::This) && matches!(self.peek_at(1), TokenKind::Colon) {
            self.advance();
            self.advance();
            this_ty = Some(self.type_expr()?);
            self.eat(&TokenKind::Comma);
        }
        let params = self.params()?;
        Ok((this_ty, params))
    }

    fn is_async_arrow(&self) -> bool {
        if !matches!(self.peek(), TokenKind::Async) {
            return false;
        }
        match self.peek_at(1) {
            TokenKind::LParen => self.arrow_paren_ahead(1),
            TokenKind::Ident(_) => matches!(self.peek_at(2), TokenKind::Arrow),
            _ => false,
        }
    }

    fn is_arrow(&self) -> bool {
        match self.peek() {
            TokenKind::LParen => self.arrow_paren_ahead(0),
            TokenKind::Ident(_) => matches!(self.peek_at(1), TokenKind::Arrow),
            _ => false,
        }
    }

    fn arrow_paren_ahead(&self, offset: usize) -> bool {
        let mut depth = 0i32;
        let mut index = self.index + offset;
        while index < self.tokens.len() {
            match self.tokens[index].kind {
                TokenKind::LParen => depth += 1,
                TokenKind::RParen => {
                    depth -= 1;
                    if depth != 0 {
                        index += 1;
                        continue;
                    }
                    let next = index + 1;
                    match self.tokens.get(next).map(|token| &token.kind) {
                        Some(TokenKind::Arrow) => return true,
                        Some(TokenKind::Colon) => {
                            let mut angle = 0i32;
                            for token in self.tokens.iter().skip(next + 1) {
                                match token.kind {
                                    TokenKind::Lt | TokenKind::Shl => angle += 1,
                                    TokenKind::Gt | TokenKind::Shr => angle -= 1,
                                    TokenKind::Arrow if angle <= 0 => return true,
                                    TokenKind::Eof => return false,
                                    _ => {}
                                }
                            }
                            return false;
                        }
                        _ => return false,
                    }
                }
                TokenKind::Eof => return false,
                _ => {}
            }
            index += 1;
        }
        false
    }

    fn arrow_function(&mut self) -> Result<Expr, Error> {
        let span = self.span();
        let is_async = self.eat(&TokenKind::Async);
        let params = if self.eat(&TokenKind::LParen) {
            let params = self.params()?;
            self.expect(&TokenKind::RParen, "`)` after arrow parameters")?;
            params
        } else {
            let (name, name_span) = self.expect_ident("an arrow parameter")?;
            vec![Param {
                pattern: Pattern::Name(name, name_span),
                ty: Ty::Any,
                default: None,
                rest: false,
                span: name_span,
            }]
        };
        let ret = if self.eat(&TokenKind::Colon) {
            self.type_expr()?
        } else {
            Ty::Any
        };
        self.expect(&TokenKind::Arrow, "`=>` in an arrow function")?;
        let body = if matches!(self.peek(), TokenKind::LBrace) {
            self.block()?
        } else {
            let expression = self.expression()?;
            let statement_span = expression.span();
            Block {
                statements: vec![Stmt::Return {
                    value: Some(expression),
                    span: statement_span,
                }],
                span: statement_span,
            }
        };
        Ok(Expr::Closure {
            id: fresh_closure_id(),
            params,
            ret,
            body,
            is_async,
            dynamic_this: false,
            this_ty: None,
            span,
        })
    }

    // ---- JSX -------------------------------------------------------------

    fn jsx_element(&mut self) -> Result<Expr, Error> {
        let span = self.expect(&TokenKind::Lt, "`<`")?;
        if self.eat(&TokenKind::Gt) {
            let children = self.jsx_children(None, span)?;
            return Ok(self.jsx_call(
                &self.jsx.fragment.clone(),
                vec![CallArg::Value(Expr::Array(
                    children.into_iter().map(ArrayEntry::Value).collect(),
                    span,
                ))],
                span,
            ));
        }

        let name = self.jsx_name()?;
        let mut props = Vec::new();
        loop {
            if self.eat(&TokenKind::Slash) {
                self.expect(&TokenKind::Gt, "`>` after `/`")?;
                return self.jsx_element_call(name, props, Vec::new(), span);
            }
            if self.eat(&TokenKind::Gt) {
                break;
            }
            if self.eat(&TokenKind::LBrace) {
                self.expect(&TokenKind::Ellipsis, "`...` in a JSX spread")?;
                let value = self.expression()?;
                self.expect(&TokenKind::RBrace, "`}` after a JSX spread")?;
                props.push(JsxProp::Spread(value));
                continue;
            }
            let attribute = self.jsx_attribute_name()?;
            let value = if self.eat(&TokenKind::Assign) {
                match self.peek().clone() {
                    TokenKind::Str(value) => {
                        let span = self.span();
                        self.advance();
                        Expr::Str(value, span)
                    }
                    TokenKind::LBrace => {
                        self.advance();
                        let value = self.expression()?;
                        self.expect(&TokenKind::RBrace, "`}` after a JSX expression")?;
                        value
                    }
                    TokenKind::Lt => self.jsx_element()?,
                    _ => {
                        return Err(Error::new(
                            self.span(),
                            "expected a string, `{expression}`, or JSX element",
                        ));
                    }
                }
            } else {
                Expr::Bool(true, span)
            };
            props.push(JsxProp::Field(attribute, value));
        }

        let children = self.jsx_children(Some(&name), span)?;
        self.jsx_element_call(name, props, children, span)
    }

    fn jsx_name(&mut self) -> Result<String, Error> {
        let (first, _) = self.expect_ident("a JSX tag name")?;
        let mut name = first;
        loop {
            if self.eat(&TokenKind::Dot) {
                let (part, _) = self.expect_ident("a JSX tag name")?;
                name.push('.');
                name.push_str(&part);
            } else if self.eat(&TokenKind::Minus) {
                let (part, _) = self.expect_ident("a JSX tag name")?;
                name.push('-');
                name.push_str(&part);
            } else if self.eat(&TokenKind::Colon) {
                let (part, _) = self.expect_ident("a JSX tag name")?;
                name.push(':');
                name.push_str(&part);
            } else {
                break;
            }
        }
        Ok(name)
    }

    fn jsx_attribute_name(&mut self) -> Result<String, Error> {
        let (first, _) = self.expect_ident("a JSX attribute name")?;
        let mut name = first;
        loop {
            if self.eat(&TokenKind::Minus) {
                let (part, _) = self.expect_ident("a JSX attribute name")?;
                name.push('-');
                name.push_str(&part);
            } else if self.eat(&TokenKind::Colon) {
                let (part, _) = self.expect_ident("a JSX attribute name")?;
                name.push(':');
                name.push_str(&part);
            } else {
                break;
            }
        }
        Ok(name)
    }

    fn jsx_children(&mut self, open: Option<&str>, element_span: Span) -> Result<Vec<Expr>, Error> {
        let mut children = Vec::new();
        loop {
            let start = self.offset();
            let mut stop = self.index;
            while stop < self.tokens.len() {
                if matches!(
                    self.tokens[stop].kind,
                    TokenKind::Lt | TokenKind::LBrace | TokenKind::Eof
                ) {
                    break;
                }
                stop += 1;
            }
            if stop > self.index {
                let end = self.tokens[stop].offset;
                let text = self.source[start..end].trim();
                if !text.is_empty() {
                    children.push(Expr::Str(text.to_string(), element_span));
                }
                self.index = stop;
            }

            match self.peek() {
                TokenKind::LBrace => {
                    self.advance();
                    children.push(self.expression()?);
                    self.expect(&TokenKind::RBrace, "`}` after a JSX child expression")?;
                }
                TokenKind::Lt => {
                    if matches!(self.peek_at(1), TokenKind::Slash) {
                        self.advance();
                        self.advance();
                        if self.eat(&TokenKind::Gt) {
                            if open.is_some() {
                                return Err(Error::new(
                                    element_span,
                                    "closing fragment does not match a JSX element",
                                ));
                            }
                            return Ok(children);
                        }
                        let closing = self.jsx_name()?;
                        self.expect(&TokenKind::Gt, "`>` after a closing tag")?;
                        return match open {
                            Some(expected) if expected == closing => Ok(children),
                            Some(expected) => Err(Error::new(
                                element_span,
                                format!("JSX element `<{expected}>` is closed by `</{closing}>`"),
                            )),
                            None => Err(Error::new(
                                element_span,
                                "closing fragment does not match a JSX element",
                            )),
                        };
                    }
                    children.push(self.jsx_element()?);
                }
                TokenKind::Eof => {
                    return Err(Error::new(element_span, "unterminated JSX element"));
                }
                _ => {
                    unreachable!("JSX text scan did not consume token");
                }
            }
        }
    }

    fn jsx_element_call(
        &mut self,
        name: String,
        props: Vec<JsxProp>,
        children: Vec<Expr>,
        span: Span,
    ) -> Result<Expr, Error> {
        let tag = Expr::JsxTag { name, span };
        let props = jsx_props(props, span)?;
        let children = Expr::Array(children.into_iter().map(ArrayEntry::Value).collect(), span);
        let factory = self.jsx.factory.clone();
        Ok(self.jsx_call(
            &factory,
            vec![
                CallArg::Value(tag),
                CallArg::Value(props),
                CallArg::Value(children),
            ],
            span,
        ))
    }

    fn jsx_call(&self, path: &[String], args: Vec<CallArg>, span: Span) -> Expr {
        Expr::Call {
            callee: Box::new(path_expr(path, span)),
            args,
            type_args: Vec::new(),
            optional: false,
            span,
        }
    }
}

fn fresh_closure_id() -> usize {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn binary(op: BinaryOp, left: Expr, right: Expr, span: Span) -> Expr {
    Expr::Binary {
        op,
        left: Box::new(left),
        right: Box::new(right),
        span,
    }
}

fn is_assignable(expression: &Expr) -> bool {
    matches!(
        expression,
        Expr::Var(..) | Expr::Member { .. } | Expr::Index { .. }
    )
}

fn is_optional_chain(expression: &Expr) -> bool {
    match expression {
        Expr::OptionalMember { .. } | Expr::OptionalIndex { .. } => true,
        Expr::Member { object, .. } | Expr::Index { object, .. } => is_optional_chain(object),
        Expr::Call {
            callee, optional, ..
        } => *optional || is_optional_chain(callee),
        _ => false,
    }
}

/// Lower JSX props to the target's key/value array convention.
fn jsx_props(props: Vec<JsxProp>, span: Span) -> Result<Expr, Error> {
    let mut entries = Vec::new();
    for prop in props {
        match prop {
            JsxProp::Field(name, value) => {
                entries.push(ArrayEntry::Value(Expr::Str(name, span)));
                entries.push(ArrayEntry::Value(value));
            }
            JsxProp::Spread(value) => match value {
                Expr::Object(fields, _) => {
                    append_object_spread(&mut entries, fields, span)?;
                }
                Expr::Var(..) | Expr::Member { .. } => {
                    // Runtime object spread is resolved by the code generator
                    // when the spread value has a known structural type.
                    entries.push(ArrayEntry::Spread(
                        Expr::Object(vec![ObjectEntry::Spread { value, span }], span),
                        span,
                    ));
                }
                other => {
                    return Err(Error::new(
                        other.span(),
                        "JSX spread needs an object expression",
                    ));
                }
            },
        }
    }
    Ok(Expr::Array(entries, span))
}

fn append_object_spread(
    entries: &mut Vec<ArrayEntry>,
    fields: Vec<ObjectEntry>,
    span: Span,
) -> Result<(), Error> {
    for entry in fields {
        match entry {
            ObjectEntry::Field { name, value, .. } => {
                entries.push(ArrayEntry::Value(Expr::Str(name, span)));
                entries.push(ArrayEntry::Value(value));
            }
            ObjectEntry::Spread { value, .. } => match value {
                Expr::Object(inner, _) => append_object_spread(entries, inner, span)?,
                other => {
                    entries.push(ArrayEntry::Spread(
                        Expr::Object(vec![ObjectEntry::Spread { value: other, span }], span),
                        span,
                    ));
                }
            },
        }
    }
    Ok(())
}

fn path_expr(parts: &[String], span: Span) -> Expr {
    let mut parts = parts.iter();
    let Some(first) = parts.next() else {
        return Expr::Var("__juno_jsx_missing_factory".to_string(), span);
    };
    let mut expression = Expr::Var(first.clone(), span);
    for part in parts {
        expression = Expr::Member {
            object: Box::new(expression),
            name: part.clone(),
            span,
        };
    }
    expression
}
