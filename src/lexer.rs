//! Juno lexer.
//!
//! The lexer is deliberately permissive: unknown punctuation becomes a
//! [`TokenKind::Punct`] token so the JSX parser can take raw source slices for
//! element text. The parser rejects punctuation that is not valid in a context.

use crate::ast::Span;
use crate::error::Error;

#[derive(Clone, Debug, PartialEq)]
pub enum LexTemplatePart {
    Text(String),
    Expr(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum TokenKind {
    Ident(String),
    Int(i64),
    Long(i64),
    Float(f64),
    Str(String),
    Template(Vec<LexTemplatePart>),
    Let,
    Const,
    Function,
    Fn,
    If,
    Else,
    While,
    For,
    Of,
    In,
    Do,
    Switch,
    Case,
    Default,
    Match,
    Class,
    New,
    This,
    Enum,
    Try,
    Catch,
    Finally,
    With,
    Throw,
    Delete,
    Async,
    Await,
    Return,
    Break,
    Continue,
    Import,
    From,
    Export,
    Extern,
    Type,
    Interface,
    Namespace,
    Implements,
    Keyof,
    As,
    Extends,
    True,
    False,
    Null,
    Undefined,
    LBrace,
    RBrace,
    LParen,
    RParen,
    LBracket,
    RBracket,
    Comma,
    Semi,
    Colon,
    Dot,
    Ellipsis,
    Arrow,
    ThinArrow,
    Assign,
    EqEq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Plus,
    Minus,
    Star,
    StarStar,
    Slash,
    Percent,
    AndAnd,
    OrOr,
    Amp,
    Pipe,
    Caret,
    Tilde,
    At,
    Shl,
    Shr,
    ShrU,
    Bang,
    Question,
    QuestionDot,
    QuestionQuestion,
    PlusPlus,
    MinusMinus,
    PlusAssign,
    MinusAssign,
    StarAssign,
    StarStarAssign,
    SlashAssign,
    PercentAssign,
    AmpAssign,
    PipeAssign,
    CaretAssign,
    AndAndAssign,
    OrOrAssign,
    QuestionQuestionAssign,
    ShlAssign,
    ShrAssign,
    ShrUAssign,
    Punct(char),
    Eof,
}

#[derive(Clone, Debug)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
    /// Byte offset of the token start in the original source.
    pub offset: usize,
}

pub fn lex(source: &str) -> Result<Vec<Token>, Error> {
    Lexer::new(source).run()
}

struct Lexer<'a> {
    source: &'a str,
    chars: Vec<char>,
    index: usize,
    offset: usize,
    line: usize,
    column: usize,
}

impl<'a> Lexer<'a> {
    fn new(source: &'a str) -> Self {
        Self {
            source,
            chars: source.chars().collect(),
            index: 0,
            offset: 0,
            line: 1,
            column: 1,
        }
    }

    fn run(mut self) -> Result<Vec<Token>, Error> {
        let mut tokens = Vec::new();
        loop {
            self.skip_trivia()?;
            let span = self.span();
            let offset = self.offset;
            let Some(ch) = self.peek() else {
                tokens.push(Token {
                    kind: TokenKind::Eof,
                    span,
                    offset,
                });
                return Ok(tokens);
            };

            let kind = match ch {
                '{' => self.single(TokenKind::LBrace),
                '}' => self.single(TokenKind::RBrace),
                '(' => self.single(TokenKind::LParen),
                ')' => self.single(TokenKind::RParen),
                '[' => self.single(TokenKind::LBracket),
                ']' => self.single(TokenKind::RBracket),
                ',' => self.single(TokenKind::Comma),
                ';' => self.single(TokenKind::Semi),
                ':' => self.single(TokenKind::Colon),
                '~' => self.single(TokenKind::Tilde),
                '@' => self.single(TokenKind::At),
                '.' => {
                    self.bump();
                    if self.peek() == Some('.') && self.peek_next() == Some('.') {
                        self.bump();
                        self.bump();
                        TokenKind::Ellipsis
                    } else {
                        TokenKind::Dot
                    }
                }
                '-' => {
                    self.bump();
                    if self.eat('>') {
                        TokenKind::ThinArrow
                    } else if self.eat('-') {
                        TokenKind::MinusMinus
                    } else if self.eat('=') {
                        TokenKind::MinusAssign
                    } else {
                        TokenKind::Minus
                    }
                }
                '+' => {
                    self.bump();
                    if self.eat('+') {
                        TokenKind::PlusPlus
                    } else if self.eat('=') {
                        TokenKind::PlusAssign
                    } else {
                        TokenKind::Plus
                    }
                }
                '*' => {
                    self.bump();
                    if self.eat('*') {
                        if self.eat('=') {
                            TokenKind::StarStarAssign
                        } else {
                            TokenKind::StarStar
                        }
                    } else if self.eat('=') {
                        TokenKind::StarAssign
                    } else {
                        TokenKind::Star
                    }
                }
                '/' => {
                    self.bump();
                    if self.eat('=') {
                        TokenKind::SlashAssign
                    } else {
                        TokenKind::Slash
                    }
                }
                '%' => {
                    self.bump();
                    if self.eat('=') {
                        TokenKind::PercentAssign
                    } else {
                        TokenKind::Percent
                    }
                }
                '=' => {
                    self.bump();
                    if self.eat('=') {
                        self.eat('=');
                        TokenKind::EqEq
                    } else if self.eat('>') {
                        TokenKind::Arrow
                    } else {
                        TokenKind::Assign
                    }
                }
                '!' => {
                    self.bump();
                    if self.eat('=') {
                        self.eat('=');
                        TokenKind::Ne
                    } else {
                        TokenKind::Bang
                    }
                }
                '<' => {
                    self.bump();
                    if self.eat('<') {
                        if self.eat('=') {
                            TokenKind::ShlAssign
                        } else {
                            TokenKind::Shl
                        }
                    } else if self.eat('=') {
                        TokenKind::Le
                    } else {
                        TokenKind::Lt
                    }
                }
                '>' => {
                    self.bump();
                    if self.eat('>') {
                        if self.eat('>') {
                            if self.eat('=') {
                                TokenKind::ShrUAssign
                            } else {
                                TokenKind::ShrU
                            }
                        } else if self.eat('=') {
                            TokenKind::ShrAssign
                        } else {
                            TokenKind::Shr
                        }
                    } else if self.eat('=') {
                        TokenKind::Ge
                    } else {
                        TokenKind::Gt
                    }
                }
                '&' => {
                    self.bump();
                    if self.eat('&') {
                        if self.eat('=') {
                            TokenKind::AndAndAssign
                        } else {
                            TokenKind::AndAnd
                        }
                    } else if self.eat('=') {
                        TokenKind::AmpAssign
                    } else {
                        TokenKind::Amp
                    }
                }
                '|' => {
                    self.bump();
                    if self.eat('|') {
                        if self.eat('=') {
                            TokenKind::OrOrAssign
                        } else {
                            TokenKind::OrOr
                        }
                    } else if self.eat('=') {
                        TokenKind::PipeAssign
                    } else {
                        TokenKind::Pipe
                    }
                }
                '^' => {
                    self.bump();
                    if self.eat('=') {
                        TokenKind::CaretAssign
                    } else {
                        TokenKind::Caret
                    }
                }
                '?' => {
                    self.bump();
                    if self.eat('.') {
                        TokenKind::QuestionDot
                    } else if self.eat('?') {
                        if self.eat('=') {
                            TokenKind::QuestionQuestionAssign
                        } else {
                            TokenKind::QuestionQuestion
                        }
                    } else {
                        TokenKind::Question
                    }
                }
                '"' | '\'' => self.string(span)?,
                '`' => self.template(span)?,
                ch if ch.is_ascii_digit() => self.number(span)?,
                ch if ch.is_alphabetic() || ch == '_' || ch == '$' => self.ident(),
                other => {
                    self.bump();
                    TokenKind::Punct(other)
                }
            };

            tokens.push(Token { kind, span, offset });
        }
    }

    fn span(&self) -> Span {
        Span::new(self.line, self.column)
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.index).copied()
    }

    fn peek_next(&self) -> Option<char> {
        self.chars.get(self.index + 1).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let ch = self.chars.get(self.index).copied()?;
        self.index += 1;
        self.offset += ch.len_utf8();
        if ch == '\n' {
            self.line += 1;
            self.column = 1;
        } else {
            self.column += 1;
        }
        Some(ch)
    }

    fn eat(&mut self, expected: char) -> bool {
        if self.peek() == Some(expected) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn single(&mut self, kind: TokenKind) -> TokenKind {
        self.bump();
        kind
    }

    fn skip_trivia(&mut self) -> Result<(), Error> {
        loop {
            match self.peek() {
                Some(ch) if ch.is_whitespace() => {
                    self.bump();
                }
                Some('/') if self.peek_next() == Some('/') => {
                    while let Some(ch) = self.peek() {
                        if ch == '\n' {
                            break;
                        }
                        self.bump();
                    }
                }
                Some('/') if self.peek_next() == Some('*') => {
                    let start = self.span();
                    self.bump();
                    self.bump();
                    loop {
                        match self.peek() {
                            Some('*') if self.peek_next() == Some('/') => {
                                self.bump();
                                self.bump();
                                break;
                            }
                            Some(_) => {
                                self.bump();
                            }
                            None => return Err(Error::new(start, "unterminated block comment")),
                        }
                    }
                }
                _ => return Ok(()),
            }
        }
    }

    fn ident(&mut self) -> TokenKind {
        let mut value = String::new();
        while let Some(ch) = self.peek() {
            if ch.is_alphanumeric() || ch == '_' || ch == '$' {
                value.push(ch);
                self.bump();
            } else {
                break;
            }
        }
        match value.as_str() {
            "let" | "var" => TokenKind::Let,
            "const" => TokenKind::Const,
            "function" | "func" => TokenKind::Function,
            "fn" => TokenKind::Fn,
            "if" => TokenKind::If,
            "else" => TokenKind::Else,
            "while" => TokenKind::While,
            "for" => TokenKind::For,
            "of" => TokenKind::Of,
            "in" => TokenKind::In,
            "do" => TokenKind::Do,
            "switch" => TokenKind::Switch,
            "case" => TokenKind::Case,
            "default" => TokenKind::Default,
            "match" => TokenKind::Match,
            "class" => TokenKind::Class,
            "new" => TokenKind::New,
            "this" => TokenKind::This,
            "enum" => TokenKind::Enum,
            "try" => TokenKind::Try,
            "catch" => TokenKind::Catch,
            "finally" => TokenKind::Finally,
            "with" => TokenKind::With,
            "throw" => TokenKind::Throw,
            "delete" => TokenKind::Delete,
            "async" => TokenKind::Async,
            "await" => TokenKind::Await,
            "return" => TokenKind::Return,
            "break" => TokenKind::Break,
            "continue" => TokenKind::Continue,
            "import" => TokenKind::Import,
            "from" => TokenKind::From,
            "export" => TokenKind::Export,
            "extern" => TokenKind::Extern,
            "type" => TokenKind::Type,
            "interface" => TokenKind::Interface,
            "namespace" => TokenKind::Namespace,
            "implements" => TokenKind::Implements,
            "keyof" => TokenKind::Keyof,
            "as" => TokenKind::As,
            "extends" => TokenKind::Extends,
            "true" => TokenKind::True,
            "false" => TokenKind::False,
            "null" => TokenKind::Null,
            "undefined" => TokenKind::Undefined,
            _ => TokenKind::Ident(value),
        }
    }

    fn number(&mut self, span: Span) -> Result<TokenKind, Error> {
        let mut text = String::new();
        let hex = self.peek() == Some('0') && matches!(self.peek_next(), Some('x' | 'X'));
        if hex {
            text.push(self.bump().unwrap());
            text.push(self.bump().unwrap());
            while let Some(ch) = self.peek() {
                if ch.is_ascii_hexdigit() || ch == '_' {
                    text.push(ch);
                    self.bump();
                } else {
                    break;
                }
            }
            let digits = text[2..].replace('_', "");
            if digits.is_empty() {
                return Err(Error::new(span, "expected hex digits"));
            }
            let value = i64::from_str_radix(&digits, 16)
                .map_err(|_| Error::new(span, "integer literal is too large"))?;
            if self.eat('L') || self.eat('l') {
                return Ok(TokenKind::Long(value));
            }
            return Ok(TokenKind::Int(value));
        }

        while let Some(ch) = self.peek() {
            if ch.is_ascii_digit() || ch == '_' {
                text.push(ch);
                self.bump();
            } else {
                break;
            }
        }
        let mut float = false;
        if self.peek() == Some('.') && matches!(self.peek_next(), Some(ch) if ch.is_ascii_digit()) {
            float = true;
            text.push(self.bump().unwrap());
            while let Some(ch) = self.peek() {
                if ch.is_ascii_digit() || ch == '_' {
                    text.push(ch);
                    self.bump();
                } else {
                    break;
                }
            }
        }
        if matches!(self.peek(), Some('e' | 'E')) {
            float = true;
            text.push(self.bump().unwrap());
            if matches!(self.peek(), Some('+' | '-')) {
                text.push(self.bump().unwrap());
            }
            while let Some(ch) = self.peek() {
                if ch.is_ascii_digit() {
                    text.push(ch);
                    self.bump();
                } else {
                    break;
                }
            }
        }
        let cleaned = text.replace('_', "");
        if float {
            let value = cleaned
                .parse::<f64>()
                .map_err(|_| Error::new(span, "invalid floating-point literal"))?;
            return Ok(TokenKind::Float(value));
        }
        let value = cleaned
            .parse::<i64>()
            .map_err(|_| Error::new(span, "integer literal is too large"))?;
        if self.eat('L') || self.eat('l') {
            Ok(TokenKind::Long(value))
        } else {
            Ok(TokenKind::Int(value))
        }
    }

    fn string(&mut self, span: Span) -> Result<TokenKind, Error> {
        let quote = self.bump().unwrap();
        let mut value = String::new();
        loop {
            match self.bump() {
                Some(ch) if ch == quote => return Ok(TokenKind::Str(value)),
                Some('\\') => match self.bump() {
                    Some('n') => value.push('\n'),
                    Some('r') => value.push('\r'),
                    Some('t') => value.push('\t'),
                    Some('0') => value.push('\0'),
                    Some('"') => value.push('"'),
                    Some('\'') => value.push('\''),
                    Some('`') => value.push('`'),
                    Some('$') => value.push('$'),
                    Some('\\') => value.push('\\'),
                    Some(other) => {
                        return Err(Error::new(span, format!("unsupported escape '\\{other}'")));
                    }
                    None => return Err(Error::new(span, "unterminated string")),
                },
                Some('\n') | None => return Err(Error::new(span, "unterminated string")),
                Some(ch) => value.push(ch),
            }
        }
    }

    fn template(&mut self, span: Span) -> Result<TokenKind, Error> {
        self.bump(); // `
        let mut parts = Vec::new();
        let mut text = String::new();
        loop {
            match self.bump() {
                Some('`') => {
                    if !text.is_empty() || parts.is_empty() {
                        parts.push(LexTemplatePart::Text(text));
                    }
                    return Ok(TokenKind::Template(parts));
                }
                Some('\\') => match self.bump() {
                    Some('n') => text.push('\n'),
                    Some('r') => text.push('\r'),
                    Some('t') => text.push('\t'),
                    Some('`') => text.push('`'),
                    Some('$') => text.push('$'),
                    Some('\\') => text.push('\\'),
                    Some(other) => text.push(other),
                    None => return Err(Error::new(span, "unterminated template literal")),
                },
                Some('$') if self.peek() == Some('{') => {
                    self.bump(); // {
                    if !text.is_empty() {
                        parts.push(LexTemplatePart::Text(std::mem::take(&mut text)));
                    }
                    let start = self.offset;
                    self.scan_template_expression(span)?;
                    let end = self.offset.saturating_sub(1);
                    let expression = self.source[start..end].to_string();
                    parts.push(LexTemplatePart::Expr(expression));
                }
                Some(ch) => text.push(ch),
                None => return Err(Error::new(span, "unterminated template literal")),
            }
        }
    }

    /// Consume a balanced `${ ... }` expression, including nested strings,
    /// templates, and comments. The opening `${` has already been consumed.
    fn scan_template_expression(&mut self, span: Span) -> Result<(), Error> {
        let mut depth = 1usize;
        loop {
            match self.peek() {
                Some('{') => {
                    self.bump();
                    depth += 1;
                }
                Some('}') => {
                    self.bump();
                    depth -= 1;
                    if depth == 0 {
                        return Ok(());
                    }
                }
                Some('"') | Some('\'') | Some('`') => {
                    let quote = self.bump().unwrap();
                    loop {
                        match self.bump() {
                            Some('\\') => {
                                self.bump();
                            }
                            Some(ch) if ch == quote => break,
                            Some(_) => {}
                            None => return Err(Error::new(span, "unterminated template literal")),
                        }
                    }
                }
                Some('/') if self.peek_next() == Some('/') => {
                    while let Some(ch) = self.peek() {
                        if ch == '\n' {
                            break;
                        }
                        self.bump();
                    }
                }
                Some('/') if self.peek_next() == Some('*') => {
                    self.bump();
                    self.bump();
                    loop {
                        match self.peek() {
                            Some('*') if self.peek_next() == Some('/') => {
                                self.bump();
                                self.bump();
                                break;
                            }
                            Some(_) => {
                                self.bump();
                            }
                            None => return Err(Error::new(span, "unterminated template literal")),
                        }
                    }
                }
                Some(_) => {
                    self.bump();
                }
                None => return Err(Error::new(span, "unterminated template literal")),
            }
        }
    }
}
