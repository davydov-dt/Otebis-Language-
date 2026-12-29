//! Real grammar/AST for native functions and expressions.
use super::tokens::{tokenize, Tag, Token};
use crate::parser::ParseError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Type { Unit, I32, I64, F64, Bool, Str, String, Result(Atom, Atom) }
/// Non-recursive payload types of the initial concrete Result family.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Atom { I32, I64, F64, Bool, Str, String }
impl Atom {
    pub fn ty(self) -> Type { match self { Self::I32=>Type::I32, Self::I64=>Type::I64, Self::F64=>Type::F64, Self::Bool=>Type::Bool, Self::Str=>Type::Str, Self::String=>Type::String } }
    fn from_type(ty:Type)->Option<Self> { Some(match ty { Type::I32=>Self::I32,Type::I64=>Self::I64,Type::F64=>Self::F64,Type::Bool=>Self::Bool,Type::Str=>Self::Str,Type::String=>Self::String,_=>return None }) }
}
impl Type {
    pub fn owns(self)->bool { matches!(self,Self::String|Self::Result(Atom::String,_)|Self::Result(_,Atom::String)) }
    pub fn name(self) -> String { match self { Self::Unit => "()", Self::I32 => "i32", Self::I64 => "i64", Self::F64 => "f64", Self::Bool => "bool", Self::Str => "str", Self::String => "String", Self::Result(ok,err)=>return format!("Result<{},{}>",ok.ty().name(),err.ty().name()) }.into() }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Binary { Add, Sub, Mul, Div, Rem, Eq, Ne, Lt, Le, Gt, Ge, And, Or }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unary { Neg, Not }
#[derive(Debug, Clone, PartialEq)]
pub struct Expr { pub offset: usize, pub kind: ExprKind, height: usize }
#[derive(Debug, Clone, PartialEq)]
pub enum ExprKind {
    Number(String), Bool(bool), Text(String), Var(String),
    Unary(Unary, Box<Expr>), Binary(Binary, Box<Expr>, Box<Expr>), Call(String, Vec<Expr>), Propagate(Box<Expr>),
}
#[derive(Debug, Clone, PartialEq)]
pub struct Stmt { pub offset: usize, pub kind: StmtKind }
#[derive(Debug, Clone, PartialEq)]
pub enum StmtKind {
    Let { name: String, mutable: bool, annotation: Option<Type>, value: Expr },
    Assign { name: String, op: Option<Binary>, value: Expr },
    Return(Option<Expr>), Expr(Expr),
    If { condition: Expr, then_body: Vec<Stmt>, else_body: Option<Vec<Stmt>> },
    While { condition: Expr, body: Vec<Stmt> }, Break, Continue,
    Match { value: Expr, ok_name: String, ok_body: Vec<Stmt>, err_name: String, err_body: Vec<Stmt> },
    For { name: String, start: Expr, end: Expr, inclusive: bool, body: Vec<Stmt> },
}
#[derive(Debug, Clone, PartialEq)]
pub struct Function { pub offset: usize, pub name: String, pub params: Vec<(String, Type)>, pub result: Type, pub infer_result: bool, pub body: Vec<Stmt> }
#[derive(Debug, Clone, PartialEq)]
pub struct Program { pub functions: Vec<Function> }

const MAX_RECURSION: usize = 128;
struct Parser<'a> { source: &'a str, tokens: Vec<Token<'a>>, at: usize, depth: usize }

fn reserved(text: &str) -> bool {
    matches!(text, "gaz" | "v_pol" | "koroche" | "otebis" | "tashi" | "esli" | "inache" | "poka" | "kruti" | "in" | "itd" | "hvatit" | "dalshe" | "razberi" | "zaebis" | "ne_vyvez" | "ti_pon" | "pofig" | "bazar" | "pizdec" | "poehali" | "zhdi" | "pozovi" | "true" | "false" | "i32" | "i64" | "f64" | "bool" | "str" | "String" | "len" | "clone" | "Result")
}

fn binding(op: &str) -> Option<(Binary, u8)> {
    Some(match op {
        "||" => (Binary::Or, 1), "&&" => (Binary::And, 2),
        "==" => (Binary::Eq, 3), "!=" => (Binary::Ne, 3),
        "<" => (Binary::Lt, 4), "<=" => (Binary::Le, 4), ">" => (Binary::Gt, 4), ">=" => (Binary::Ge, 4),
        "+" => (Binary::Add, 5), "-" => (Binary::Sub, 5),
        "*" => (Binary::Mul, 6), "/" => (Binary::Div, 6), "%" => (Binary::Rem, 6),
        _ => return None,
    })
}
fn assignment(text: &str) -> Option<Option<Binary>> {
    Some(match text { "=" => None, "+=" => Some(Binary::Add), "-=" => Some(Binary::Sub), "*=" => Some(Binary::Mul), "/=" => Some(Binary::Div), "%=" => Some(Binary::Rem), _ => return None })
}

fn decode_text(token: &Token<'_>) -> Result<String, ParseError> {
    let fail = |message: &str| ParseError { offset: token.offset, message: message.into() };
    if token.text.starts_with('r') {
        if let Some(first_quote) = token.text.find('"') {
            let hashes = first_quote - 1;
            if token.text[1..first_quote].chars().all(|c| c == '#') {
                return Ok(token.text[first_quote + 1..token.text.len() - hashes - 1].to_owned());
            }
        }
        return Err(fail("native backend supports text literals, not raw identifiers"));
    }
    let Some(body) = token.text.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
        return Err(fail("native backend supports text literals, not byte/character literals or lifetimes"));
    };
    let mut result = String::new();
    let mut chars = body.chars();
    while let Some(c) = chars.next() {
        if c != '\\' { result.push(c); continue; }
        let escape = chars.next().ok_or_else(|| fail("incomplete text escape"))?;
        result.push(match escape { 'n' => '\n', 't' => '\t', 'r' => '\r', '\\' => '\\', '"' => '"', '0' => '\0', _ => return Err(fail("unsupported text escape in native backend")) });
    }
    Ok(result)
}

impl<'a> Parser<'a> {
    fn current(&self) -> &Token<'a> { &self.tokens[self.at] }
    fn peek(&self, n: usize) -> &str { self.tokens.get(self.at + n).map_or("", |t| t.text) }
    fn error(&self, message: impl Into<String>) -> ParseError { ParseError { offset: self.current().offset, message: message.into() } }
    fn take(&mut self) -> Token<'a> { let token = self.current().clone(); if token.tag != Tag::End { self.at += 1; } token }
    fn eat(&mut self, text: &str) -> bool { if self.current().text == text { self.take(); true } else { false } }
    fn expect(&mut self, text: &str) -> Result<(), ParseError> {
        if self.eat(text) { Ok(()) } else { Err(self.error(format!("expected `{text}`, found `{}`", self.current().text))) }
    }
    fn separated(&self, before: usize, after: usize) -> bool {
        let Some(previous) = self.tokens.get(before) else { return false; };
        let Some(next) = self.tokens.get(after) else { return false; };
        self.source[previous.offset + previous.text.len()..next.offset].contains('\n')
    }
    fn at_statement_end(&self) -> bool {
        matches!(self.current().text, ";" | "}") || self.current().tag == Tag::End ||
            (self.at > 0 && self.separated(self.at - 1, self.at))
    }
    fn terminator(&mut self) -> Result<(), ParseError> {
        if self.eat(";") || self.at_statement_end() { Ok(()) }
        else { Err(self.error("expected `;` or a line break after the statement")) }
    }
    fn ident(&mut self) -> Result<String, ParseError> {
        let token = self.current();
        if token.tag != Tag::Word || reserved(token.text) { return Err(self.error("expected an identifier")); }
        Ok(self.take().text.to_owned())
    }
    fn ty(&mut self) -> Result<Type, ParseError> {
        let result = match self.current().text {
            "Result" => {
                self.take(); self.expect("<")?;
                let a=self.payload_type()?; self.expect(",")?; let b=self.payload_type()?; self.expect(">")?;
                return Ok(Type::Result(a,b));
            }
            "i32" => Type::I32, "i64" => Type::I64, "f64" => Type::F64, "bool" => Type::Bool, "str" => Type::Str, "String" => Type::String,
            "(" => { self.take(); self.expect(")")?; return Ok(Type::Unit); }
            other => return Err(self.error(format!("type `{other}` is not supported by the native LLVM backend yet"))),
        };
        self.take(); Ok(result)
    }
    fn payload_type(&mut self) -> Result<Atom, ParseError> {
        let ty=match self.current().text { "i32"=>Type::I32,"i64"=>Type::I64,"f64"=>Type::F64,"bool"=>Type::Bool,"str"=>Type::Str,"String"=>Type::String,_=>return Err(self.error("Result payload must be i32, i64, f64, bool, str or String; nested Result is not supported yet")) };
        self.take(); Ok(Atom::from_type(ty).expect("allowed atom"))
    }
    fn nested<T>(&mut self, parse: impl FnOnce(&mut Self) -> Result<T, ParseError>) -> Result<T, ParseError> {
        if self.depth >= MAX_RECURSION { return Err(self.error("native syntax nesting exceeds 128 levels")); }
        self.depth += 1;
        let result = parse(self);
        self.depth -= 1;
        result
    }
    fn function(&mut self) -> Result<Function, ParseError> {
        let offset = self.current().offset;
        if !self.eat("koroche") { return Err(self.error("native LLVM backend expects `koroche` function declarations")); }
        let name = self.ident()?;
        self.expect("(")?;
        let mut params = Vec::new();
        while !self.eat(")") {
            let name = self.ident()?; self.expect(":")?; let ty = self.ty()?;
            params.push((name, ty));
            if self.eat(")") { break; }
            self.expect(",")?;
        }
        let result = if self.eat("->") { Some(self.ty()?) } else { None };
        let expression_body = self.eat("=");
        let body = if expression_body {
            let expression = self.expr(1)?; self.terminator()?;
            vec![Stmt { offset: expression.offset, kind: StmtKind::Return(Some(expression)) }]
        } else { self.block()? };
        Ok(Function { offset, name, params, result: result.unwrap_or(Type::Unit), infer_result: expression_body && result.is_none(), body })
    }
    fn block(&mut self) -> Result<Vec<Stmt>, ParseError> {
        self.expect("{")?;
        self.nested(|p| {
            let mut statements = Vec::new();
            while !p.eat("}") {
                if p.current().tag == Tag::End { return Err(p.error("unclosed function/block; expected `}`")); }
                statements.push(p.stmt()?);
            }
            Ok(statements)
        })
    }
    fn stmt(&mut self) -> Result<Stmt, ParseError> {
        let offset = self.current().offset;
        let kind = if self.eat("gaz") {
            let mutable = self.eat("v_pol"); let name = self.ident()?;
            let annotation = if self.eat(":") { Some(self.ty()?) } else { None };
            self.expect("=")?; let value = self.expr(1)?; self.terminator()?;
            StmtKind::Let { name, mutable, annotation, value }
        } else if self.eat("kruti") {
            let name = self.ident()?; self.expect("in")?;
            let start = self.expr(1)?;
            let inclusive = if self.eat("itd") || self.eat("..=") { true } else if self.eat("..") { false }
                else { return Err(self.error("native kruti requires an integer range (start itd end or start..end)")); };
            let end = self.expr(1)?; let body = self.block()?;
            StmtKind::For { name, start, end, inclusive, body }
        } else if self.eat("poka") {
            let condition = self.expr(1)?; let body = self.block()?;
            StmtKind::While { condition, body }
        } else if self.eat("hvatit") {
            self.terminator()?; StmtKind::Break
        } else if self.eat("dalshe") {
            self.terminator()?; StmtKind::Continue
        } else if self.eat("razberi") {
            let value=self.expr(1)?; self.expect("{")?;
            let mut ok=None; let mut error=None;
            while !self.eat("}") {
                let success=if self.eat("zaebis") { true } else if self.eat("ne_vyvez") { false } else { return Err(self.error("razberi Result expects zaebis and ne_vyvez arms")); };
                self.expect("(")?; let name=self.ident()?; self.expect(")")?;
                self.eat("=>"); let body=self.block()?; self.eat(",");
                let slot=if success { &mut ok } else { &mut error };
                if slot.replace((name,body)).is_some() { return Err(self.error("duplicate razberi Result arm")); }
            }
            let (ok_name,ok_body)=ok.ok_or_else(||self.error("non-exhaustive razberi: missing zaebis arm"))?;
            let (err_name,err_body)=error.ok_or_else(||self.error("non-exhaustive razberi: missing ne_vyvez arm"))?;
            StmtKind::Match { value,ok_name,ok_body,err_name,err_body }
        } else if self.eat("esli") {
            let condition = self.expr(1)?;
            let then_body = self.block()?;
            let else_body = if self.eat("inache") {
                Some(if self.current().text == "esli" { vec![self.nested(Self::stmt)?] } else { self.block()? })
            } else { None };
            StmtKind::If { condition, then_body, else_body }
        } else if self.eat("pofig") {
            let value = self.expr(1)?; self.terminator()?; StmtKind::Expr(value)
        } else if self.eat("otebis") {
            let value = if self.at_statement_end() { None }
                        else if self.current().text == "zaebis" && (matches!(self.peek(1), ";" | "}" | "") || self.separated(self.at, self.at + 1)) { self.take(); None }
                        else { Some(self.expr(1)?) };
            self.terminator()?; StmtKind::Return(value)
        } else if self.current().tag == Tag::Word && assignment(self.peek(1)).is_some() {
            let name = self.ident()?; let op = assignment(self.take().text).unwrap();
            let value = self.expr(1)?; self.terminator()?;
            StmtKind::Assign { name, op, value }
        } else {
            let expr = self.expr(1)?; self.terminator()?; StmtKind::Expr(expr)
        };
        Ok(Stmt { offset, kind })
    }
    fn expr(&mut self, minimum: u8) -> Result<Expr, ParseError> {
        self.nested(|p| {
            let mut lhs = p.prefix()?;
            loop {
                if p.current().text=="ti_pon" {
                    p.take(); let offset=lhs.offset; let height=lhs.height+1;
                    if height>MAX_RECURSION {return Err(p.error("native expression tree exceeds 128 levels"));}
                    lhs=Expr {offset,kind:ExprKind::Propagate(Box::new(lhs)),height}; continue;
                }
                let Some((op,precedence))=binding(p.current().text) else {break;};
                if precedence < minimum { break; }
                p.take();
                let offset = lhs.offset;
                let rhs = p.expr(precedence + 1)?;
                let height = lhs.height.max(rhs.height) + 1;
                if height > MAX_RECURSION { return Err(p.error("native expression tree exceeds 128 levels")); }
                lhs = Expr { offset, kind: ExprKind::Binary(op, Box::new(lhs), Box::new(rhs)), height };
            }
            Ok(lhs)
        })
    }
    fn prefix(&mut self) -> Result<Expr, ParseError> {
        let token = self.take(); let offset = token.offset;
        let kind = match (token.tag, token.text) {
            (_, "(") => { let expr = self.expr(1)?; self.expect(")")?; return Ok(expr); }
            (_, "-" | "!") => ExprKind::Unary(if token.text == "-" { Unary::Neg } else { Unary::Not }, Box::new(self.expr(7)?)),
            (Tag::Number, _) => ExprKind::Number(token.text.to_owned()),
            (Tag::Literal, _) => ExprKind::Text(decode_text(&token)?),
            (Tag::Word, "true" | "false") => ExprKind::Bool(token.text == "true"),
            (Tag::Word, name) if !reserved(name) || matches!(name, "bazar" | "pizdec" | "String" | "len" | "clone" | "zaebis" | "ne_vyvez" | "pozovi") => {
                if self.eat("(") {
                    let mut args = Vec::new();
                    while !self.eat(")") { args.push(self.expr(1)?); if self.eat(")") { break; } self.expect(",")?; }
                    ExprKind::Call(name.into(), args)
                } else { ExprKind::Var(name.into()) }
            }
            _ => return Err(ParseError { offset, message: format!("unsupported native LLVM expression starting at `{}`", token.text) }),
        };
        let height = match &kind {
            ExprKind::Unary(_, value) => value.height + 1,
            ExprKind::Call(_, args) => args.iter().map(|arg| arg.height).max().unwrap_or(0) + 1,
            _ => 1,
        };
        if height > MAX_RECURSION { return Err(self.error("native expression tree exceeds 128 levels")); }
        Ok(Expr { offset, kind, height })
    }
}

pub fn parse_program(source: &str) -> Result<Program, ParseError> {
    let mut p = Parser { source, tokens: tokenize(source)?, at: 0, depth: 0 };
    let mut functions = Vec::new();
    let mut script = Vec::new();
    while p.current().tag != Tag::End {
        if p.current().text == "koroche" { functions.push(p.function()?); }
        else { script.push(p.stmt()?); }
    }
    if !script.is_empty() || functions.is_empty() {
        let offset = script.first().map_or(0, |stmt| stmt.offset);
        if functions.iter().any(|f| f.name == "main") {
            return Err(ParseError { offset, message: "top-level script statements cannot be mixed with an explicit main function".into() });
        }
        functions.push(Function { offset, name: "main".into(), params: Vec::new(), result: Type::Unit, infer_result: false, body: script });
    }
    Ok(Program { functions })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_functions_typed_declarations_and_precedence() {
        let p = parse_program("koroche add(x:i32, y:i32)->i32 { gaz v_pol n:i32 = x + y * 2; n += 3; otebis n; }").unwrap();
        let f = &p.functions[0]; assert_eq!(f.name, "add"); assert_eq!(f.result, Type::I32);
        let StmtKind::Let { value, mutable, .. } = &f.body[0].kind else { panic!("expected let") };
        assert!(*mutable);
        let ExprKind::Binary(Binary::Add, _, rhs) = &value.kind else { panic!("expected add") };
        assert!(matches!(rhs.kind, ExprKind::Binary(Binary::Mul, _, _)));
        assert!(matches!(f.body[1].kind, StmtKind::Assign { op: Some(Binary::Add), .. }));
    }
    #[test]
    fn parses_calls_and_literal_escapes() {
        let p = parse_program(r#"koroche main() { bazar("hi\nмир"); otebis zaebis; }"#).unwrap();
        let StmtKind::Expr(Expr { kind: ExprKind::Call(_, args), .. }) = &p.functions[0].body[0].kind else { panic!("call") };
        assert_eq!(args[0].kind, ExprKind::Text("hi\nмир".into()));
    }
    #[test]
    fn optional_semicolons_allow_unambiguous_multiline_statements() {
        let p = parse_program("koroche main() {\n gaz v_pol x = 1\n x += 2\n + 3\n bazar(x)\n otebis zaebis\n}").unwrap();
        assert_eq!(p.functions[0].body.len(), 4);
        assert!(parse_program("koroche main(){ gaz x=1 bazar(x) }").is_err());
        assert!(parse_program("koroche main(){ bazar(1) }").is_ok());
    }
    #[test]
    fn top_level_script_gets_an_implicit_main() {
        let p = parse_program("koroche twice(n:i32)->i32 { otebis n*2 }\n gaz x=twice(21)\n bazar(x)").unwrap();
        assert_eq!(p.functions.len(), 2); assert_eq!(p.functions[1].name, "main");
        assert_eq!(p.functions[1].body.len(), 2);
        assert!(parse_program("bazar(1)\nkoroche main(){}" ).unwrap_err().message.contains("explicit main"));
    }
    #[test]
    fn expression_functions_can_omit_block_and_local_return_annotation() {
        let p = parse_program("koroche square(x:i32) = x*x\n bazar(square(4))").unwrap();
        assert!(p.functions[0].infer_result);
        assert!(matches!(p.functions[0].body[0].kind, StmtKind::Return(Some(_))));
    }
    #[test]
    fn long_left_associative_expressions_cannot_overflow_checker_stack() {
        let source = format!("gaz x = 1{}\n", "+ 1".repeat(10_000));
        let error = parse_program(&source).unwrap_err();
        assert!(error.message.contains("expression tree"));
    }
    #[test]
    fn diagnoses_unsupported_syntax() {
        assert!(parse_program("koroche main(x:Vec) {}").unwrap_err().message.contains("not supported"));
        assert!(parse_program("koroche main(){ gaze = ; }").is_err());
    }
}
