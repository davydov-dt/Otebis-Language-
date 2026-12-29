//! Semantic checking and typed intermediate tree, independent of rustc.
use super::syntax::{self, *};
use crate::parser::ParseError;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone)]
pub struct TypedProgram { pub functions: Vec<TypedFunction> }
#[derive(Debug, Clone)]
pub struct TypedFunction {
    pub name: String, pub params: Vec<Type>, pub result: Type, pub locals: Vec<Type>, pub body: Vec<TypedStmt>,
}
#[derive(Debug, Clone)]
pub enum TypedStmt {
    Let(usize, TypedExpr), Assign(usize, TypedExpr), Return(Option<TypedExpr>), Expr(TypedExpr), Panic(TypedExpr),
    If { condition: TypedExpr, then_body: Vec<TypedStmt>, else_body: Vec<TypedStmt>, ends: bool },
    While { condition: TypedExpr, body: Vec<TypedStmt> }, Break, Continue,
    Match { value: TypedExpr, ok_id: usize, ok_body: Vec<TypedStmt>, err_id: usize, err_body: Vec<TypedStmt>, ends: bool },
    For { id: usize, start: TypedExpr, end: TypedExpr, inclusive: bool, body: Vec<TypedStmt> },
}
impl TypedStmt { pub(super) fn terminates(&self) -> bool { matches!(self, Self::Return(_) | Self::If { ends: true, .. } | Self::Match { ends: true, .. } | Self::Break | Self::Continue | Self::Panic(_)) } }
#[derive(Debug, Clone)]
pub struct TypedExpr { pub ty: Type, pub kind: TypedKind, pub offset: usize }
#[derive(Debug, Clone)]
pub enum TypedKind {
    I32(i32), I64(i64), F64(f64), Bool(bool), Text(String), Var(usize), MoveVar(usize),
    Unary(Unary, Box<TypedExpr>), Binary(Binary, Box<TypedExpr>, Box<TypedExpr>),
    Call(String, Vec<TypedExpr>), ResultValue { success: bool, payload: Box<TypedExpr> }, Propagate {value:Box<TypedExpr>, caller_result:Type}, Http(Box<TypedExpr>,Box<TypedExpr>), MakeString(Box<TypedExpr>), CloneString(Box<TypedExpr>), Concat(Box<TypedExpr>, Box<TypedExpr>), Length(Box<TypedExpr>), Bazar(Option<Box<TypedExpr>>), BazarFormat { format: String, args: Vec<TypedExpr> },
}
#[derive(Clone)]
struct Signature { params: Vec<Type>, result: Type }
#[derive(Clone, Copy)]
struct Local { id: usize, ty: Type, mutable: bool }
struct Checker<'a> { sigs: &'a HashMap<String, Signature>, vars: Vec<HashMap<String,Local>>, locals: Vec<Type>, result: Type, loop_depth: usize }

fn err(offset: usize, message: impl Into<String>) -> ParseError { ParseError { offset, message: message.into() } }
fn text_type(t: Type) -> bool { matches!(t, Type::Str | Type::String) }
fn numeric(t: Type) -> bool { matches!(t, Type::I32 | Type::I64 | Type::F64) }
fn comparison(op: Binary) -> bool { matches!(op, Binary::Eq | Binary::Ne | Binary::Lt | Binary::Le | Binary::Gt | Binary::Ge) }
fn logical(op: Binary) -> bool { matches!(op, Binary::And | Binary::Or) }
fn type_hint_number(text: &str) -> Option<Type> {
    if text.ends_with("i32") { Some(Type::I32) }
    else if text.ends_with("i64") { Some(Type::I64) }
    else if text.ends_with("f64") || text.contains(['.', 'e', 'E']) { Some(Type::F64) }
    else { None }
}
fn numeric_literal(text: &str, negative: bool, expected: Option<Type>, offset: usize) -> Result<TypedExpr, ParseError> {
    let ty = type_hint_number(text).or(expected.filter(|t| numeric(*t))).unwrap_or(Type::I32);
    let mut value = text.trim_end_matches(if text.ends_with("i32") { "i32" } else if text.ends_with("i64") { "i64" } else if text.ends_with("f64") { "f64" } else { "\0" }).replace('_', "");
    if negative { value.insert(0, '-'); }
    let invalid = || err(offset, format!("invalid or out-of-range {} literal `{value}`", ty.name()));
    let kind = match ty {
        Type::I32 => TypedKind::I32(value.parse().map_err(|_| invalid())?),
        Type::I64 => TypedKind::I64(value.parse().map_err(|_| invalid())?),
        Type::F64 => { let n: f64 = value.parse().map_err(|_| invalid())?; if !n.is_finite() { return Err(invalid()); } TypedKind::F64(n) }
        _ => unreachable!(),
    };
    Ok(TypedExpr { ty, kind, offset })
}

impl<'a> Checker<'a> {
    fn add_var(&mut self, name: String, ty: Type, mutable: bool) -> Local {
        let local = Local { id: self.locals.len(), ty, mutable };
        self.locals.push(ty);
        self.vars.last_mut().expect("scope").insert(name, local);
        local
    }
    fn lookup(&self, name: &str, offset: usize) -> Result<Local, ParseError> {
        self.vars.iter().rev().find_map(|s| s.get(name).copied()).ok_or_else(|| err(offset, format!("unknown variable `{name}`")))
    }
    fn hint(&self, expr: &Expr) -> Option<Type> {
        match &expr.kind {
            ExprKind::Propagate(value) => self.hint(value).and_then(|ty| if let Type::Result(ok,_) = ty {Some(ok.ty())} else {None}),
            ExprKind::Number(text) => type_hint_number(text), ExprKind::Bool(_) => Some(Type::Bool), ExprKind::Text(_) => Some(Type::Str),
            ExprKind::Var(name) => self.lookup(name, expr.offset).ok().map(|x| x.ty),
            ExprKind::Unary(Unary::Not, _) => Some(Type::Bool), ExprKind::Unary(Unary::Neg, inner) => self.hint(inner),
            ExprKind::Binary(op, _, _) if comparison(*op) || logical(*op) => Some(Type::Bool),
            ExprKind::Binary(Binary::Add, left, right) if self.hint(left).is_some_and(text_type) && self.hint(right).is_some_and(text_type) => Some(Type::String),
            ExprKind::Binary(_, left, right) => self.hint(left).or_else(|| self.hint(right)),
            ExprKind::Call(name, _) => self.sigs.get(name).map(|x| x.result).or_else(|| match name.as_str() { "bazar" => Some(Type::Unit), "String" | "clone" => Some(Type::String), "len" => Some(Type::I64), "pozovi"=>Some(Type::Result(Atom::String,Atom::String)), _ => None }),
        }
    }
    fn expression(&mut self, expr: &Expr, expected: Option<Type>) -> Result<TypedExpr, ParseError> {
        let offset = expr.offset;
        let typed = match &expr.kind {
            ExprKind::Propagate(_) => return Err(err(offset,"ti_pon is currently allowed only as the whole statement value (e.g. gaz x = work() ti_pon); split nested expressions")),
            ExprKind::Number(text) => numeric_literal(text, false, expected, offset)?,
            ExprKind::Bool(value) => TypedExpr { ty: Type::Bool, kind: TypedKind::Bool(*value), offset },
            ExprKind::Text(text) => {
                if text.contains('\0') { return Err(err(offset, "native str cannot contain embedded NUL; it is static NUL-terminated text")); }
                TypedExpr { ty: Type::Str, kind: TypedKind::Text(text.clone()), offset }
            }
            ExprKind::Var(name) => { let var = self.lookup(name, offset)?; TypedExpr { ty: var.ty, kind: TypedKind::Var(var.id), offset } }
            ExprKind::Unary(Unary::Neg, inner) if matches!(inner.kind, ExprKind::Number(_)) => {
                let ExprKind::Number(text) = &inner.kind else { unreachable!() };
                numeric_literal(text, true, expected, offset)?
            }
            ExprKind::Unary(op, inner) => {
                let value = self.expression(inner, if *op == Unary::Not { Some(Type::Bool) } else { expected })?;
                if (*op == Unary::Neg && !numeric(value.ty)) || (*op == Unary::Not && value.ty != Type::Bool) {
                    return Err(err(offset, format!("invalid unary operator for {}", value.ty.name())));
                }
                TypedExpr { ty: value.ty, kind: TypedKind::Unary(*op, Box::new(value)), offset }
            }
            ExprKind::Binary(op, left, right) => {
                let operand_type = if logical(*op) { Some(Type::Bool) }
                    else { self.hint(left).or_else(|| self.hint(right)).or(expected.filter(|t| !comparison(*op) && numeric(*t))) };
                let text_add = *op == Binary::Add && (self.hint(left).is_some_and(text_type) || self.hint(right).is_some_and(text_type));
                let lhs = self.expression(left, if text_add { None } else { operand_type })?;
                let rhs = self.expression(right, if text_add { None } else { Some(lhs.ty) })?;
                self.binary(*op, lhs, rhs, offset)?
            }
            ExprKind::Call(name, args) if name == "zaebis" || name == "ne_vyvez" => {
                if args.len()!=1 { return Err(err(offset,"Result constructor expects one payload")); }
                let Some(ty @ Type::Result(ok,error))=expected else { return Err(err(offset,"Result constructor needs explicit Result<T,E> context")); };
                let success=name=="zaebis";
                let payload=self.expression(&args[0],Some(if success {ok.ty()} else {error.ty()}))?;
                TypedExpr { ty,kind:TypedKind::ResultValue { success,payload:Box::new(payload) },offset }
            }
            ExprKind::Call(name, args) if name == "pozovi" => {
                if args.len()!=2 { return Err(err(offset,"pozovi expects method and URL")); }
                let method=self.expression(&args[0],None)?;let url=self.expression(&args[1],None)?;
                if !text_type(method.ty)||!text_type(url.ty) {return Err(err(offset,"pozovi method and URL must be str or String"));}
                TypedExpr {ty:Type::Result(Atom::String,Atom::String),kind:TypedKind::Http(Box::new(method),Box::new(url)),offset}
            }
            ExprKind::Call(name, args) if name == "String" => {
                if args.len() != 1 { return Err(err(offset, "String expects one static str argument")); }
                TypedExpr { ty: Type::String, kind: TypedKind::MakeString(Box::new(self.expression(&args[0], Some(Type::Str))?)), offset }
            }
            ExprKind::Call(name, args) if name == "clone" => {
                if args.len() != 1 { return Err(err(offset, "clone expects one String argument")); }
                TypedExpr { ty: Type::String, kind: TypedKind::CloneString(Box::new(self.expression(&args[0], Some(Type::String))?)), offset }
            }
            ExprKind::Call(name, args) if name == "len" => {
                if args.len() != 1 { return Err(err(offset, "len expects one text argument")); }
                let value = self.expression(&args[0], None)?;
                if !matches!(value.ty, Type::Str | Type::String) { return Err(err(offset, "len expects str or String")); }
                TypedExpr { ty: Type::I64, kind: TypedKind::Length(Box::new(value)), offset }
            }
            ExprKind::Call(name, args) if name == "bazar" => self.bazar(args, offset)?,
            ExprKind::Call(name, args) => {
                let sig = self.sigs.get(name).cloned().ok_or_else(|| err(offset, format!("unknown native function `{name}`")))?;
                if args.len() != sig.params.len() { return Err(err(offset, format!("`{name}` expects {} argument(s), found {}", sig.params.len(), args.len()))); }
                let args = args.iter().zip(sig.params).map(|(arg, ty)| self.expression(arg, Some(ty))).collect::<Result<_,_>>()?;
                TypedExpr { ty: sig.result, kind: TypedKind::Call(name.clone(), args), offset }
            }
        };
        if let Some(expected) = expected {
            if expected != typed.ty { return Err(err(offset, format!("expected {}, found {}", expected.name(), typed.ty.name()))); }
        }
        Ok(typed)
    }
    fn statement_expression(&mut self, expr:&Expr, expected:Option<Type>)->Result<TypedExpr,ParseError> {
        let ExprKind::Propagate(value)=&expr.kind else {return self.expression(expr,expected);};
        let value=self.expression(value,None)?;
        let Type::Result(ok,error)=value.ty else {return Err(err(expr.offset,"ti_pon requires a Result value"));};
        let Type::Result(_,caller_error)=self.result else {return Err(err(expr.offset,"ti_pon requires the enclosing function to return Result"));};
        if error!=caller_error {return Err(err(expr.offset,format!("ti_pon error type mismatch: expected {}, found {}",caller_error.ty().name(),error.ty().name())));}
        let ty=ok.ty();
        if let Some(expected)=expected {if expected!=ty {return Err(err(expr.offset,format!("expected {}, found {}",expected.name(),ty.name())));}}
        Ok(TypedExpr {ty,kind:TypedKind::Propagate {value:Box::new(value),caller_result:self.result},offset:expr.offset})
    }
    fn bazar(&mut self, args: &[Expr], offset: usize) -> Result<TypedExpr, ParseError> {
        let kind = if let Some(Expr { kind: ExprKind::Text(text), .. }) = args.first() {
            if text.contains('\0') { return Err(err(offset, "native format string cannot contain embedded NUL")); }
            let mut format = String::new(); let mut values = Vec::new(); let mut positional = 1;
            let mut chars = text.chars().peekable();
            while let Some(c) = chars.next() {
                match c {
                    '%' => format.push_str("%%"),
                    '{' if chars.peek() == Some(&'{') => { chars.next(); format.push('{'); }
                    '}' if chars.peek() == Some(&'}') => { chars.next(); format.push('}'); }
                    '}' => return Err(err(offset, "unmatched `}` in bazar text; use `}}` for literal braces")),
                    '{' => {
                        let mut name = String::new(); let mut closed = false;
                        for c in chars.by_ref() { if c == '}' { closed = true; break; } if c == '{' { return Err(err(offset, "nested braces in bazar interpolation")); } name.push(c); }
                        if !closed { return Err(err(offset, "unclosed `{` in bazar text; use `{{` for literal braces")); }
                        let name = name.trim();
                        let value = if name.is_empty() {
                            let arg = args.get(positional).ok_or_else(|| err(offset, "not enough values for bazar placeholders"))?;
                            positional += 1; self.expression(arg, None)?
                        } else {
                            let local = self.lookup(name, offset)?;
                            TypedExpr { ty: local.ty, kind: TypedKind::Var(local.id), offset }
                        };
                        format.push_str(match value.ty {
                            Type::I32 => "%d", Type::I64 => "%lld", Type::F64 => "%.17g", Type::Bool | Type::Str | Type::String => "%s",
                            Type::Unit | Type::Result(..) => return Err(err(offset, "bazar cannot print unit or Result; razberi Result first")),
                        });
                        values.push(value);
                    }
                    c => format.push(c),
                }
            }
            if positional != args.len() { return Err(err(offset, "too many values for bazar placeholders")); }
            format.push('\n');
            TypedKind::BazarFormat { format, args: values }
        } else {
            if args.len() > 1 { return Err(err(offset, "bazar accepts one non-format value or a literal format string")); }
            let value = args.first().map(|arg| self.expression(arg, None)).transpose()?;
            if value.as_ref().is_some_and(|x| matches!(x.ty,Type::Unit|Type::Result(..))) { return Err(err(offset, "bazar cannot print unit or Result; razberi Result first")); }
            TypedKind::Bazar(value.map(Box::new))
        };
        Ok(TypedExpr { ty: Type::Unit, kind, offset })
    }
    fn binary(&self, op: Binary, lhs: TypedExpr, rhs: TypedExpr, offset: usize) -> Result<TypedExpr, ParseError> {
        let ty = lhs.ty;
        if op == Binary::Add && text_type(ty) && text_type(rhs.ty) {
            return Ok(TypedExpr { ty: Type::String, kind: TypedKind::Concat(Box::new(lhs), Box::new(rhs)), offset });
        }
        let valid = lhs.ty == rhs.ty && if logical(op) { ty == Type::Bool }
            else if matches!(op, Binary::Eq | Binary::Ne) { numeric(ty) || ty == Type::Bool } else { numeric(ty) };
        if !valid { return Err(err(offset, format!("operator {op:?} cannot combine {} and {}", lhs.ty.name(), rhs.ty.name()))); }
        Ok(TypedExpr { ty: if comparison(op) || logical(op) { Type::Bool } else { ty }, kind: TypedKind::Binary(op, Box::new(lhs), Box::new(rhs)), offset })
    }
    fn block(&mut self, statements: &[Stmt], scoped: bool) -> Result<(Vec<TypedStmt>, bool), ParseError> {
        if scoped { self.vars.push(HashMap::new()); }
        let result = (|| {
            let mut output = Vec::new(); let mut ends = false;
            for stmt in statements {
                if ends { return Err(err(stmt.offset, "statement is unreachable after terminating control flow")); }
                let typed = self.statement(stmt)?; ends = typed.terminates(); output.push(typed);
            }
            Ok((output, ends))
        })();
        if scoped { self.vars.pop(); }
        result
    }
    fn statement(&mut self, stmt: &Stmt) -> Result<TypedStmt, ParseError> {
        let offset = stmt.offset;
        Ok(match &stmt.kind {
            StmtKind::Let { name, mutable, annotation, value } => {
                let value = self.statement_expression(value, *annotation)?;
                if value.ty == Type::Unit { return Err(err(offset, "a variable cannot store unit type")); }
                let id = self.add_var(name.clone(), value.ty, *mutable).id;
                TypedStmt::Let(id, value)
            }
            StmtKind::Assign { name, op, value } => {
                let var = self.lookup(name, offset)?;
                if !var.mutable { return Err(err(offset, format!("`{name}` is immutable; declare `gaz v_pol` to permit assignment"))); }
                let value = if op.is_none() {self.statement_expression(value,Some(var.ty))?} else {self.expression(value,Some(var.ty))?};
                let value = if let Some(op) = op { self.binary(*op, TypedExpr { ty: var.ty, kind: TypedKind::Var(var.id), offset }, value, offset)? } else { value };
                TypedStmt::Assign(var.id, value)
            }
            StmtKind::For { name, start, end, inclusive, body } => {
                let hint = self.hint(start).or_else(|| self.hint(end));
                let start = self.expression(start, hint)?; let end = self.expression(end, Some(start.ty))?;
                if !matches!(start.ty, Type::I32 | Type::I64) { return Err(err(offset, "kruti range bounds must be i32 or i64")); }
                self.vars.push(HashMap::new());
                let id = self.add_var(name.clone(), start.ty, false).id;
                self.loop_depth += 1; let checked = self.block(body, false); self.loop_depth -= 1; self.vars.pop();
                TypedStmt::For { id, start, end, inclusive: *inclusive, body: checked?.0 }
            }
            StmtKind::While { condition, body } => {
                let condition = self.expression(condition, Some(Type::Bool))?;
                self.loop_depth += 1; let checked = self.block(body, true); self.loop_depth -= 1;
                TypedStmt::While { condition, body: checked?.0 }
            }
            StmtKind::Break | StmtKind::Continue => {
                if self.loop_depth == 0 { return Err(err(offset, "hvatit and dalshe are valid only inside a loop")); }
                if matches!(stmt.kind, StmtKind::Break) { TypedStmt::Break } else { TypedStmt::Continue }
            }
            StmtKind::Match { value,ok_name,ok_body,err_name,err_body } => {
                let value=self.expression(value,None)?;
                let Type::Result(ok,error)=value.ty else { return Err(err(offset,"razberi requires a Result value")); };
                self.vars.push(HashMap::new()); let ok_id=self.add_var(ok_name.clone(),ok.ty(),false).id;
                let a=self.block(ok_body,false); self.vars.pop(); let (ok_body,ok_ends)=a?;
                self.vars.push(HashMap::new()); let err_id=self.add_var(err_name.clone(),error.ty(),false).id;
                let b=self.block(err_body,false); self.vars.pop(); let (err_body,err_ends)=b?;
                TypedStmt::Match {value,ok_id,ok_body,err_id,err_body,ends:ok_ends&&err_ends}
            }
            StmtKind::If { condition, then_body, else_body } => {
                let condition = self.expression(condition, Some(Type::Bool))?;
                let (then_body, then_ends) = self.block(then_body, true)?;
                let (else_body, else_ends) = self.block(else_body.as_deref().unwrap_or(&[]), true)?;
                TypedStmt::If { condition, then_body, else_body, ends: then_ends && else_ends }
            }
            StmtKind::Return(value) => {
                let value = value.as_ref().map(|value| self.expression(value, Some(self.result))).transpose()?;
                if value.is_none() && self.result != Type::Unit { return Err(err(offset, format!("otebis must return {}", self.result.name()))); }
                TypedStmt::Return(value)
            }
            StmtKind::Expr(Expr { kind: ExprKind::Call(name, args), .. }) if name == "pizdec" => {
                let message = if args.is_empty() {
                    TypedExpr { ty: Type::Unit, kind: TypedKind::BazarFormat { format: "pizdec\n".into(), args: Vec::new() }, offset }
                } else { self.bazar(args, offset)? };
                TypedStmt::Panic(message)
            }
            StmtKind::Expr(expr) => TypedStmt::Expr(self.statement_expression(expr, None)?),
        })
    }
}

fn unresolved_calls(expr: &Expr, names: &HashSet<String>, sigs: &HashMap<String,Signature>) -> bool {
    match &expr.kind {
        ExprKind::Unary(_, inner) | ExprKind::Propagate(inner) => unresolved_calls(inner, names, sigs),
        ExprKind::Binary(_, left, right) => unresolved_calls(left, names, sigs) || unresolved_calls(right, names, sigs),
        ExprKind::Call(name, args) => (names.contains(name) && !sigs.contains_key(name)) || args.iter().any(|arg| unresolved_calls(arg, names, sigs)),
        _ => false,
    }
}

fn function_checker<'a>(f: &Function, sigs: &'a HashMap<String, Signature>, result: Type) -> Result<Checker<'a>, ParseError> {
    let mut checker = Checker { sigs, vars: vec![HashMap::new()], locals: Vec::new(), result, loop_depth: 0 };
    for (name, ty) in &f.params {
        if checker.vars[0].contains_key(name) { return Err(err(f.offset, format!("duplicate parameter `{name}`"))); }
        checker.add_var(name.clone(), *ty, false);
    }
    Ok(checker)
}

pub fn check_program(program: &Program) -> Result<TypedProgram, ParseError> {
    let mut sigs = HashMap::new(); let mut names = HashSet::new(); let mut pending = Vec::new();
    for f in &program.functions {
        let params: Vec<_> = f.params.iter().map(|(_, ty)| *ty).collect();
        if params.contains(&Type::Unit) { return Err(err(f.offset, "unit is not a valid parameter type")); }
        if !names.insert(f.name.clone()) { return Err(err(f.offset, format!("duplicate function `{}`", f.name))); }
        if f.infer_result { pending.push(f); }
        else { sigs.insert(f.name.clone(), Signature { params, result: f.result }); }
    }
    // Expression-bodied local functions may have an inferred return. Resolve
    // declarations in dependency order; cycles need explicit return annotations.
    while !pending.is_empty() {
        let mut next = Vec::new(); let count = pending.len();
        for f in pending {
            let StmtKind::Return(Some(expr)) = &f.body[0].kind else { unreachable!("inferred expression body") };
            if unresolved_calls(expr, &names, &sigs) { next.push(f); continue; }
            let mut checker = function_checker(f, &sigs, Type::Unit)?;
            let result = checker.expression(expr, None)?.ty;
            sigs.insert(f.name.clone(), Signature { params: f.params.iter().map(|(_, ty)| *ty).collect(), result });
        }
        if next.len() == count { return Err(err(next[0].offset, "recursive or mutually dependent functions need explicit `-> Type` return annotations")); }
        pending = next;
    }
    let main = sigs.get("main").ok_or_else(|| err(0, "native program needs `koroche main()`"))?;
    if !main.params.is_empty() || !matches!(main.result, Type::Unit | Type::I32) { return Err(err(0, "main must have no arguments and return () or i32")); }
    let mut functions = Vec::new();
    for f in &program.functions {
        let signature = &sigs[&f.name];
        let mut checker = function_checker(f, &sigs, signature.result)?;
        let (body, returned) = checker.block(&f.body, false)?;
        if !returned && signature.result != Type::Unit { return Err(err(f.offset, format!("function `{}` does not return {}", f.name, signature.result.name()))); }
        let mut function = TypedFunction { name: f.name.clone(), params: signature.params.clone(), result: signature.result, locals: checker.locals, body };
        super::ownership::check(&mut function)?;
        functions.push(function);
    }
    Ok(TypedProgram { functions })
}

pub fn parse_and_check(source: &str) -> Result<TypedProgram, ParseError> { check_program(&syntax::parse_program(source)?) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn infers_literals_and_checks_function_arguments() {
        let p = parse_and_check("koroche twice(n:i64)->i64 { otebis n*2; } koroche main(){ gaz x:i64 = twice(21); bazar(x); }").unwrap();
        assert_eq!(p.functions[0].locals, [Type::I64]);
        assert_eq!(p.functions[1].locals, [Type::I64]);
    }
    #[test]
    fn rejects_mutability_type_range_and_undefined_errors() {
        for (s, msg) in [
            ("gaz x = 1; x = 2;", "immutable"),
            ("gaz x:i32 = true;", "expected i32, found bool"),
            ("gaz x = 2147483648;", "out-of-range"),
            ("bazar(unknown);", "unknown variable"),
            ("bazar(\"hello\\0there\");", "embedded NUL"),
        ] { let program = format!("koroche main() {{ {s} }}"); assert!(parse_and_check(&program).unwrap_err().message.contains(msg), "{program}"); }
        assert!(parse_and_check("koroche main() { gaz min:i32 = -2147483648; bazar(min); }").is_ok());
    }
    #[test]
    fn checks_branch_scopes_and_complete_returns() {
        assert!(parse_and_check("koroche f(x:bool)->i32 { esli x { otebis 1; } inache { otebis 2; } } koroche main(){ bazar(f(true)); }").is_ok());
        assert!(parse_and_check("koroche f(x:bool)->i32 { esli x { otebis 1; } } koroche main(){}").is_err());
        assert!(parse_and_check("koroche main(){ esli true { gaz n = 1; } bazar(n); }").is_err());
        assert!(parse_and_check("koroche main(){ esli 1 { bazar(1); } }").is_err());
    }
    #[test]
    fn loop_control_requires_a_loop_and_boolean_condition() {
        assert!(parse_and_check("koroche main(){ hvatit; }").unwrap_err().message.contains("inside a loop"));
        assert!(parse_and_check("koroche main(){ poka 42 {} }").is_err());
        assert!(parse_and_check("koroche main(){ poka true { dalshe; } }").is_ok());
    }
    #[test]
    fn range_loop_binding_is_immutable_and_scoped() {
        assert!(parse_and_check("koroche main(){ kruti i in 1 itd 3 { i=2; } }").unwrap_err().message.contains("immutable"));
        assert!(parse_and_check("koroche main(){ kruti i in 1 itd 3 {} bazar(i); }").is_err());
        assert!(parse_and_check("koroche main(){ kruti i in 1.0 itd 3.0 {} }").is_err());
    }
    #[test]
    fn interpolation_validates_placeholders_and_escapes_percent() {
        let p = parse_and_check("gaz x=42\n bazar(\"%n {x} {} {{ok}}\", true)").unwrap();
        let TypedStmt::Expr(TypedExpr { kind: TypedKind::BazarFormat { format, args }, .. }) = &p.functions[0].body[1] else { panic!("expected format") };
        assert_eq!(format, "%%n %d %s {ok}\n"); assert_eq!(args.len(), 2);
        assert!(parse_and_check("bazar(\"{unknown}\")").is_err());
        assert!(parse_and_check("bazar(\"{}\")").is_err());
        assert!(parse_and_check("bazar(\"hello\", 1)").is_err());
    }
    #[test]
    fn expression_function_return_inference_handles_forward_calls_and_rejects_cycles() {
        let p = parse_and_check("koroche square(x:i32) = times(x,x)\n koroche times(x:i32,y:i32) = x*y\n bazar(square(4))").unwrap();
        assert_eq!(p.functions[0].result, Type::I32);
        assert!(parse_and_check("koroche again(x:i32) = again(x)\n koroche main(){}").unwrap_err().message.contains("explicit"));
    }
    #[test]
    fn checks_return_signatures() {
        assert!(parse_and_check("koroche f()->i32 {} koroche main(){}").unwrap_err().message.contains("does not return"));
        assert!(parse_and_check("koroche f(n:i32)->i32 { otebis n; } koroche main(){ bazar(f(true)); }").is_err());
    }
}

#[cfg(test)]
mod string_tests {
    use super::*;
    #[test]
    fn owned_string_rejects_unsupported_aliases_and_escapes() {
        for (src,msg) in [
            ("gaz a=String(\"a\"); gaz b=a; bazar(a)", "moved String"),
            ("gaz a=String(\"a\"); a=String(\"b\")", "immutable"),
            ("koroche f(s:String){}\ngaz a=String(\"a\"); f(a); bazar(a)", "moved String"),
            ("koroche f()->String { otebis 1 }\nkoroche main(){}", "expected String"),
            ("gaz a=String(42)", "expected str"),
        ] { assert!(parse_and_check(src).unwrap_err().message.contains(msg), "{src}"); }
    }
}

#[cfg(test)]
mod result_tests {
    use super::*;
    #[test]
    fn result_requires_concrete_types_and_exhaustive_arms() {
        for (src,msg) in [
            ("gaz a=zaebis(1)", "explicit Result"),
            ("gaz a:Result<i32,bool> = zaebis(false)", "expected i32"),
            ("gaz a:Result<i32,bool> = zaebis(1); razberi a { zaebis(x){} }", "missing ne_vyvez"),
            ("gaz a:Result<i32,bool> = zaebis(1); razberi a { zaebis(x){} zaebis(y){} ne_vyvez(e){} }", "duplicate"),
            ("gaz a:Result<i32,bool> = zaebis(1); bazar(a)", "razberi Result"),
            ("gaz a:Result<Result<i32,bool>,bool> = zaebis(1)", "payload"),
        ] { let error=parse_and_check(src).unwrap_err(); assert!(error.message.contains(msg), "{src}: {}",error.message); }
    }
}

#[cfg(test)]
mod propagation_tests {
    use super::*;
    #[test]
    fn propagation_checks_enclosing_error_type_and_expression_position(){
        for (src,msg) in [
          ("gaz a:Result<i32,str> = zaebis(1); gaz b=a ti_pon", "enclosing function"),
          ("koroche f()->Result<i32,str> {gaz a=1 ti_pon; otebis zaebis(a)}\nkoroche main(){}", "requires a Result"),
          ("koroche f()->Result<i32,str> {gaz a:Result<i32,bool> = zaebis(1); gaz b=a ti_pon; otebis zaebis(b)}\nkoroche main(){}", "error type mismatch"),
          ("koroche f()->Result<i32,str> {gaz a:Result<i32,str> = zaebis(1); gaz b=(a ti_pon)+1; otebis zaebis(b)}\nkoroche main(){}", "whole statement"),
        ] {let error=parse_and_check(src).unwrap_err(); assert!(error.message.contains(msg),"{src}: {}",error.message);}
    }
}

#[cfg(test)]
mod http_tests {
    use super::*;
    #[test]
    fn pozovi_has_a_typed_owning_result_and_rejects_bad_args() {
        let program=parse_and_check("gaz r=pozovi(\"GET\",\"http://127.0.0.1:1\")").unwrap();
        assert_eq!(program.functions[0].locals,[Type::Result(Atom::String,Atom::String)]);
        assert!(parse_and_check("gaz r=pozovi(42,\"url\")").unwrap_err().message.contains("str or String"));
        assert!(parse_and_check("gaz r=pozovi(\"GET\")").unwrap_err().message.contains("method and URL"));
        assert!(parse_and_check("koroche move(s:String)=s\ngaz s=String(\"GET\"); gaz r=pozovi(s,move(s))").unwrap_err().message.contains("earlier operand"));
    }
}
