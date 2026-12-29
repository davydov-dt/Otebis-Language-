//! Textual LLVM IR code generation from Otebis typed AST. No Rust output is involved.
use super::syntax::{Binary, Type, Unary};
use super::typed::{TypedExpr, TypedFunction, TypedKind, TypedProgram, TypedStmt};
use std::fmt::Write;

fn ir_type(ty: Type) -> &'static str { match ty { Type::Unit => "void", Type::I32 => "i32", Type::I64 => "i64", Type::F64 => "double", Type::Bool => "i1", Type::Str | Type::String => "ptr", Type::Result(..) => "{ i1, i64, ptr }" } }
fn mangled(name: &str) -> String { format!("ot_f_{}", name.bytes().map(|b| format!("{b:02x}")).collect::<String>()) }

#[derive(Default)]
struct Module { data: Vec<Vec<u8>> }
impl Module {
    fn text(&mut self, text: &str) -> String {
        let mut bytes = text.as_bytes().to_vec(); bytes.push(0);
        let id = self.data.iter().position(|v| v == &bytes).unwrap_or_else(|| { let id = self.data.len(); self.data.push(bytes); id });
        format!("@.ot_s_{id}")
    }
    fn globals(&self, out: &mut String) {
        for (i, bytes) in self.data.iter().enumerate() {
            let escaped = bytes.iter().map(|b| format!("\\{b:02X}")).collect::<String>();
            writeln!(out, "@.ot_s_{i} = private unnamed_addr constant [{} x i8] c\"{escaped}\"", bytes.len()).unwrap();
        }
    }
}

#[derive(Clone)]
struct Value { ty: Type, operand: String, temporary: bool }
impl Value {
    fn unit() -> Self { Self { ty: Type::Unit, operand: String::new(), temporary: false } }
}
struct FunctionEmitter<'a> {
    module: &'a mut Module, output: String, next_value: usize, next_label: usize, block: String, terminated: bool, loops: Vec<(String, String, usize)>, scopes: Vec<Vec<(usize,Type)>>,
}
impl<'a> FunctionEmitter<'a> {
    fn new(module: &'a mut Module) -> Self { Self { module, output: String::new(), next_value: 0, next_label: 0, block: "entry".into(), terminated: false, loops: Vec::new(), scopes: vec![Vec::new()] } }
    fn inst(&mut self, line: impl AsRef<str>) { debug_assert!(!self.terminated); writeln!(self.output, "  {}", line.as_ref()).unwrap(); }
    fn term(&mut self, line: impl AsRef<str>) { self.inst(line); self.terminated = true; }
    fn label(&mut self, label: &str) { debug_assert!(self.terminated); writeln!(self.output, "{label}:").unwrap(); self.block = label.into(); self.terminated = false; }
    fn fresh_label(&mut self) -> String { let n = self.next_label; self.next_label += 1; format!("bb{n}") }
    fn value(&mut self, ty: Type, instruction: impl AsRef<str>) -> Value {
        let name = format!("%v{}", self.next_value); self.next_value += 1;
        self.inst(format!("{name} = {}", instruction.as_ref()));
        Value { ty, operand: name, temporary: false }
    }
    fn load(&mut self, id: usize, ty: Type) -> Value { self.value(ty, format!("load {}, ptr %local{id}", ir_type(ty))) }
    fn store(&mut self, id: usize, value: &Value) { self.inst(format!("store {} {}, ptr %local{id}", ir_type(value.ty), value.operand)); }
    fn clear(&mut self,id:usize,ty:Type) { self.inst(format!("store {} {}, ptr %local{id}",ir_type(ty),if ty==Type::String {"null"} else {"zeroinitializer"})); }
    fn drop_owned(&mut self,value:&Value) {
        let ptr=match value.ty {
            Type::String=>value.clone(),
            Type::Result(ok,error) if value.ty.owns()=> {
                let ptr=self.value(Type::String,format!("extractvalue {} {}, 2",ir_type(value.ty),value.operand));
                match (ok.ty().owns(),error.ty().owns()) {
                    (true,true)=>ptr,
                    (a,b)=>{let tag=self.result_tag(value);self.value(Type::String,format!("select i1 {}, ptr {}, ptr {}",tag.operand,if a {ptr.operand.as_str()}else{"null"},if b {ptr.operand.as_str()}else{"null"}))},
                }
            }
            _=>return,
        };
        self.inst(format!("call void @free(ptr {})",ptr.operand));
    }
    fn release(&mut self, value: &Value) { if value.temporary { self.drop_owned(value); } }
    fn cleanup(&mut self, depth: usize) {
        let ids: Vec<_> = self.scopes[depth..].iter().rev().flat_map(|scope| scope.iter().rev().copied()).collect();
        for (id,ty) in ids {let value=self.load(id,ty);self.drop_owned(&value);self.clear(id,ty);}
    }
    fn block(&mut self, statements: &[TypedStmt]) {
        self.block_with_owner(statements,None);
    }
    fn block_with_owner(&mut self,statements:&[TypedStmt],owner:Option<(usize,Type)>) {
        self.scopes.push(owner.filter(|(_,ty)|ty.owns()).into_iter().collect());
        for stmt in statements { self.stmt(stmt); }
        if !self.terminated { self.cleanup(self.scopes.len()-1); }
        self.scopes.pop();
    }
    fn call(&mut self, result: Type, name: &str, values: &[Value]) -> Value {
        let args = values.iter().map(|value| format!("{} {}", ir_type(value.ty), value.operand)).collect::<Vec<_>>().join(", ");
        let instruction = format!("call {} @{}({args})", ir_type(result), mangled(name));
        if result == Type::Unit { self.inst(instruction); Value::unit() } else { self.value(result, instruction) }
    }
    fn result_value(&mut self, ty:Type, success:bool, payload:Value)->Value {
        // Both inactive fields are initialized, no load from undefined storage.
        let kind=if success { "true" } else { "false" };
        let tagged=self.value(ty,format!("insertvalue {} zeroinitializer, i1 {kind}, 0",ir_type(ty)));
        let (index,packed)=match payload.ty {
            Type::Str | Type::String => (2,payload),
            Type::I64 => (1,payload),
            Type::I32|Type::Bool => (1,self.value(Type::I64,format!("zext {} {} to i64",ir_type(payload.ty),payload.operand))),
            Type::F64 => (1,self.value(Type::I64,format!("bitcast double {} to i64",payload.operand))),
            _=>unreachable!("checked Result payload"),
        };
        let mut result=self.value(ty,format!("insertvalue {} {}, {} {}, {index}",ir_type(ty),tagged.operand,ir_type(packed.ty),packed.operand)); result.temporary=ty.owns();result
    }
    fn result_tag(&mut self,value:&Value)->Value { self.value(Type::Bool,format!("extractvalue {} {}, 0",ir_type(value.ty),value.operand)) }
    fn result_payload(&mut self,value:&Value,ty:Type)->Value {
        if matches!(ty,Type::Str|Type::String) { let mut payload=self.value(ty,format!("extractvalue {} {}, 2",ir_type(value.ty),value.operand));payload.temporary=ty.owns();return payload; }
        let bits=self.value(Type::I64,format!("extractvalue {} {}, 1",ir_type(value.ty),value.operand));
        match ty { Type::I64=>bits,Type::I32|Type::Bool=>self.value(ty,format!("trunc i64 {} to {}",bits.operand,ir_type(ty))),Type::F64=>self.value(ty,format!("bitcast i64 {} to double",bits.operand)),_=>unreachable!("checked Result payload") }
    }
    fn printable(&mut self, value: Value) -> Value {
        if value.ty == Type::Bool {
            let a = self.module.text("true"); let b = self.module.text("false");
            self.value(Type::Str, format!("select i1 {}, ptr {a}, ptr {b}", value.operand))
        } else { value }
    }
    fn print_format(&mut self, format: &str, values: Vec<Value>) -> Value {
        let format = self.module.text(format);
        let mut args = String::new();
        for value in &values { let v = self.printable(value.clone()); write!(args, ", {} {}", ir_type(v.ty), v.operand).unwrap(); }
        self.inst(format!("call i32 (ptr, ...) @printf(ptr {format}{args})"));
        for value in &values { self.release(value); }
        Value::unit()
    }
    fn print(&mut self, value: Option<Value>) -> Value {
        let (fmt, arg) = match value {
            None => ("\n", None),
            Some(Value { ty: Type::Bool, operand, .. }) => {
                let a = self.module.text("true"); let b = self.module.text("false");
                let pointer = self.value(Type::Str, format!("select i1 {operand}, ptr {a}, ptr {b}"));
                ("%s\n", Some(pointer))
            }
            Some(v) => (match v.ty { Type::I32 => "%d\n", Type::I64 => "%lld\n", Type::F64 => "%.17g\n", Type::Str | Type::String => "%s\n", _ => unreachable!("type checker rejected unit") }, Some(v)),
        };
        let format = self.module.text(fmt);
        let args = arg.as_ref().map_or_else(String::new, |v| format!(", {} {}", ir_type(v.ty), v.operand));
        self.inst(format!("call i32 (ptr, ...) @printf(ptr {format}{args})"));
        if let Some(value) = arg.as_ref() { self.release(value); }
        Value::unit()
    }
    fn guard_integer_division(&mut self, left: &Value, right: &Value) {
        let ty = ir_type(left.ty);
        let min = if left.ty == Type::I32 { i32::MIN.to_string() } else { i64::MIN.to_string() };
        let zero = self.value(Type::Bool, format!("icmp eq {ty} {}, 0", right.operand));
        let minimum = self.value(Type::Bool, format!("icmp eq {ty} {}, {min}", left.operand));
        let minus_one = self.value(Type::Bool, format!("icmp eq {ty} {}, -1", right.operand));
        let overflow = self.value(Type::Bool, format!("and i1 {}, {}", minimum.operand, minus_one.operand));
        let bad = self.value(Type::Bool, format!("or i1 {}, {}", zero.operand, overflow.operand));
        let trap = self.fresh_label(); let safe = self.fresh_label();
        self.term(format!("br i1 {}, label %{trap}, label %{safe}", bad.operand));
        self.label(&trap); self.inst("call void @llvm.trap()"); self.term("unreachable"); self.label(&safe);
    }
    fn short_circuit(&mut self, op: Binary, left: &TypedExpr, right: &TypedExpr) -> Value {
        let lhs = self.expr(left); let predecessor = self.block.clone();
        let rhs_label = self.fresh_label(); let join = self.fresh_label();
        let (if_true, if_false, skipped) = if op == Binary::And { (&rhs_label, &join, "false") } else { (&join, &rhs_label, "true") };
        self.term(format!("br i1 {}, label %{if_true}, label %{if_false}", lhs.operand));
        self.label(&rhs_label); let rhs = self.expr(right); let rhs_end = self.block.clone();
        self.term(format!("br label %{join}")); self.label(&join);
        self.value(Type::Bool, format!("phi i1 [ {skipped}, %{predecessor} ], [ {}, %{rhs_end} ]", rhs.operand))
    }
    fn expr(&mut self, expr: &TypedExpr) -> Value {
        let ty = expr.ty;
        let literal = |operand: String| Value { ty, operand, temporary: false };
        match &expr.kind {
            TypedKind::I32(n) => literal(n.to_string()), TypedKind::I64(n) => literal(n.to_string()),
            TypedKind::F64(n) => literal(format!("0x{:016X}", n.to_bits())), TypedKind::Bool(b) => literal(b.to_string()),
            TypedKind::Text(s) => literal(self.module.text(s)), TypedKind::Var(id) => self.load(*id, ty),
            TypedKind::MoveVar(id) => {
                let mut value=self.load(*id, ty);
                self.clear(*id,ty); value.temporary=true; value
            }
            TypedKind::Unary(op, inner) => {
                let value = self.expr(inner);
                let code = match (op, ty) { (Unary::Neg, Type::F64) => format!("fneg double {}", value.operand), (Unary::Neg, _) => format!("sub {} 0, {}", ir_type(ty), value.operand), (Unary::Not, _) => format!("xor i1 {}, true", value.operand) };
                self.value(ty, code)
            }
            TypedKind::Binary(op, left, right) if matches!(op, Binary::And | Binary::Or) => self.short_circuit(*op, left, right),
            TypedKind::Binary(op, left, right) => {
                let lhs = self.expr(left); let rhs = self.expr(right); let float = lhs.ty == Type::F64;
                let instruction = match (op, float) {
                    (Binary::Add, false) => "add", (Binary::Sub, false) => "sub", (Binary::Mul, false) => "mul",
                    (Binary::Div, false) => { self.guard_integer_division(&lhs, &rhs); "sdiv" },
                    (Binary::Rem, false) => { self.guard_integer_division(&lhs, &rhs); "srem" },
                    (Binary::Add, true) => "fadd", (Binary::Sub, true) => "fsub", (Binary::Mul, true) => "fmul", (Binary::Div, true) => "fdiv", (Binary::Rem, true) => "frem",
                    (Binary::Eq, false) => "icmp eq", (Binary::Ne, false) => "icmp ne", (Binary::Lt, false) => "icmp slt", (Binary::Le, false) => "icmp sle", (Binary::Gt, false) => "icmp sgt", (Binary::Ge, false) => "icmp sge",
                    (Binary::Eq, true) => "fcmp oeq", (Binary::Ne, true) => "fcmp une", (Binary::Lt, true) => "fcmp olt", (Binary::Le, true) => "fcmp ole", (Binary::Gt, true) => "fcmp ogt", (Binary::Ge, true) => "fcmp oge",
                    _ => unreachable!("type checker rejected this operation"),
                };
                self.value(ty, format!("{instruction} {} {}, {}", ir_type(lhs.ty), lhs.operand, rhs.operand))
            }
            TypedKind::Http(method,url) => {
                let method=self.expr(method);let url=self.expr(url);
                let ptr=self.value(Type::String,format!("call ptr @ot_http_get(ptr {}, ptr {}, ptr %http_ok)",method.operand,url.operand));
                self.release(&method);self.release(&url);
                let is_null=self.value(Type::Bool,format!("icmp eq ptr {}, null",ptr.operand));
                let fail=self.fresh_label();let ready=self.fresh_label();
                self.term(format!("br i1 {}, label %{fail}, label %{ready}",is_null.operand));
                self.label(&fail);self.cleanup(0);self.inst("call void @llvm.trap()");self.term("unreachable");self.label(&ready);
                let status=self.value(Type::I32,"load i32, ptr %http_ok");
                let tag=self.value(Type::Bool,format!("icmp ne i32 {}, 0",status.operand));
                let result=self.value(ty,format!("insertvalue {} zeroinitializer, i1 {}, 0",ir_type(ty),tag.operand));
                let mut result=self.value(ty,format!("insertvalue {} {}, ptr {}, 2",ir_type(ty),result.operand,ptr.operand));
                result.temporary=true;result
            }
            TypedKind::ResultValue {success,payload} => { let payload=self.expr(payload); self.result_value(ty,*success,payload) }
            TypedKind::Propagate {value,caller_result} => {
                let value=self.expr(value);
                let Type::Result(ok,error)=value.ty else {unreachable!("checked Result")};
                let tag=self.result_tag(&value); let yes=self.fresh_label(); let no=self.fresh_label();
                self.term(format!("br i1 {}, label %{yes}, label %{no}",tag.operand));
                self.label(&no); let payload=self.result_payload(&value,error.ty()); let failure=self.result_value(*caller_result,false,payload);
                self.cleanup(0); self.term(format!("ret {} {}",ir_type(*caller_result),failure.operand));
                self.label(&yes); self.result_payload(&value,ok.ty())
            }
            TypedKind::MakeString(source) | TypedKind::CloneString(source) => {
                let source = self.expr(source);
                let mut value = self.value(Type::String, format!("call ptr @ot_copy_text(ptr {})", source.operand));
                self.release(&source); value.temporary = true; value
            }
            TypedKind::Concat(left, right) => {
                let left = self.expr(left); let right = self.expr(right);
                let mut value = self.value(Type::String, format!("call ptr @ot_concat_text(ptr {}, ptr {})", left.operand, right.operand));
                self.release(&left); self.release(&right); value.temporary = true; value
            }
            TypedKind::Length(source) => {
                let source = self.expr(source);
                let value = self.value(Type::I64, format!("call i64 @ot_text_len(ptr {})", source.operand));
                self.release(&source); value
            }
            TypedKind::Call(name, args) => {
                let args: Vec<_> = args.iter().map(|expr| self.expr(expr)).collect();
                // String arguments are consumed by the callee; returned strings become owned temporaries.
                let mut value=self.call(ty, name, &args); value.temporary=ty.owns(); value
            }
            TypedKind::Bazar(value) => { let value = value.as_ref().map(|expr| self.expr(expr)); self.print(value) }
            TypedKind::BazarFormat { format, args } => { let values = args.iter().map(|expr| self.expr(expr)).collect(); self.print_format(format, values) }
        }
    }
    fn stmt(&mut self, stmt: &TypedStmt) {
        match stmt {
            TypedStmt::Let(id, expression) => { let v = self.expr(expression); self.store(*id, &v); if v.ty.owns() { self.scopes.last_mut().unwrap().push((*id,v.ty)); } }
            TypedStmt::Assign(id, expression) => {
                let v = self.expr(expression);
                if v.ty.owns() { let previous=self.load(*id,v.ty);self.drop_owned(&previous); }
                self.store(*id, &v);
            }
            TypedStmt::Expr(expression) => { let v = self.expr(expression); self.release(&v); }
            TypedStmt::Panic(message) => {
                self.expr(message);
                // libc exit flushes output and returns a non-zero process status.
                // There is no stack unwinding; release current-function owners.
                self.cleanup(0); self.inst("call void @exit(i32 1)"); self.term("unreachable");
            }
            TypedStmt::For { id, start, end, inclusive, body } => {
                // Evaluate the bounds once, and do not increment the inclusive maximum.
                let start_value = self.expr(start); let end_value = self.expr(end); let ty = start.ty;
                self.store(*id, &start_value);
                let cond = self.fresh_label(); let work = self.fresh_label(); let next = self.fresh_label(); let exit = self.fresh_label();
                self.term(format!("br label %{cond}")); self.label(&cond);
                let index = self.load(*id, ty);
                let test = self.value(Type::Bool, format!("icmp {} {} {}, {}", if *inclusive { "sle" } else { "slt" }, ir_type(ty), index.operand, end_value.operand));
                self.term(format!("br i1 {}, label %{work}, label %{exit}", test.operand));
                self.label(&work); self.loops.push((exit.clone(), next.clone(), self.scopes.len()));
                self.block(body); self.loops.pop();
                if !self.terminated { self.term(format!("br label %{next}")); }
                self.label(&next); let index = self.load(*id, ty);
                if *inclusive {
                    let last = self.value(Type::Bool, format!("icmp eq {} {}, {}", ir_type(ty), index.operand, end_value.operand));
                    let increment = self.fresh_label(); self.term(format!("br i1 {}, label %{exit}, label %{increment}", last.operand)); self.label(&increment);
                }
                let value = self.value(ty, format!("add {} {}, 1", ir_type(ty), index.operand));
                self.store(*id, &value); self.term(format!("br label %{cond}")); self.label(&exit);
            }
            TypedStmt::While { condition, body } => {
                let cond = self.fresh_label(); let work = self.fresh_label(); let exit = self.fresh_label();
                self.term(format!("br label %{cond}")); self.label(&cond);
                let v = self.expr(condition); self.term(format!("br i1 {}, label %{work}, label %{exit}", v.operand));
                self.label(&work); self.loops.push((exit.clone(), cond.clone(), self.scopes.len()));
                self.block(body); self.loops.pop();
                if !self.terminated { self.term(format!("br label %{cond}")); }
                self.label(&exit);
            }
            TypedStmt::Break | TypedStmt::Continue => {
                let targets = self.loops.last().expect("checked loop control");
                let target = if matches!(stmt, TypedStmt::Break) { targets.0.clone() } else { targets.1.clone() };
                let depth = targets.2; self.cleanup(depth); self.term(format!("br label %{target}"));
            }
            TypedStmt::Match {value,ok_id,ok_body,err_id,err_body,ends} => {
                let value=self.expr(value); let tag=self.result_tag(&value);
                let Type::Result(ok,error)=value.ty else { unreachable!("checked Result") };
                let a=self.fresh_label(); let b=self.fresh_label(); let join=self.fresh_label();
                self.term(format!("br i1 {}, label %{a}, label %{b}",tag.operand));
                self.label(&a); let payload=self.result_payload(&value,ok.ty()); self.store(*ok_id,&payload); self.block_with_owner(ok_body,Some((*ok_id,payload.ty)));
                if !self.terminated {self.term(format!("br label %{join}"));}
                self.label(&b); let payload=self.result_payload(&value,error.ty()); self.store(*err_id,&payload); self.block_with_owner(err_body,Some((*err_id,payload.ty)));
                if !self.terminated {self.term(format!("br label %{join}"));}
                if !ends {self.label(&join);}
            }
            TypedStmt::If { condition, then_body, else_body, ends } => {
                let v = self.expr(condition);
                let then_label = self.fresh_label(); let else_label = self.fresh_label(); let join = self.fresh_label();
                self.term(format!("br i1 {}, label %{then_label}, label %{else_label}", v.operand));
                self.label(&then_label); self.block(then_body);
                if !self.terminated { self.term(format!("br label %{join}")); }
                self.label(&else_label); self.block(else_body);
                if !self.terminated { self.term(format!("br label %{join}")); }
                if !ends { self.label(&join); }
            }
            TypedStmt::Return(value) => {
                let value = value.as_ref().map(|expr| self.expr(expr)).unwrap_or_else(Value::unit);
                self.cleanup(0); if value.ty == Type::Unit { self.term("ret void"); } else { self.term(format!("ret {} {}", ir_type(value.ty), value.operand)); }
            }
        }
    }
    fn function(mut self, f: &TypedFunction) -> String {
        let params = f.params.iter().enumerate().map(|(i, ty)| format!("{} %arg{i}", ir_type(*ty))).collect::<Vec<_>>().join(", ");
        writeln!(self.output, "define {} @{}({params}) {{\nentry:", ir_type(f.result), mangled(&f.name)).unwrap();
        for (id, ty) in f.locals.iter().enumerate() { self.inst(format!("%local{id} = alloca {}", ir_type(*ty))); }
        for (id, ty) in f.params.iter().enumerate() { self.store(id, &Value { ty: *ty, operand: format!("%arg{id}"), temporary: false }); if ty.owns() { self.scopes[0].push((id,*ty)); } }
        for stmt in &f.body { self.stmt(stmt); }
        if !self.terminated { debug_assert_eq!(f.result, Type::Unit); self.cleanup(0); self.term("ret void"); }
        writeln!(self.output, "}}\n").unwrap();
        if self.output.contains("@ot_http_get(") {self.output=self.output.replacen("\nentry:\n","\nentry:\n  %http_ok = alloca i32\n",1);}
        self.output
    }
}

/// Produce valid LLVM IR for a semantically checked Otebis module.
pub fn generate(program: &TypedProgram) -> String {
    let mut module = Module::default(); let mut functions = String::new();
    for function in &program.functions { functions.push_str(&FunctionEmitter::new(&mut module).function(function)); }
    let mut out = String::from("; Generated directly from Otebis typed AST\nsource_filename = \"otebis\"\n\ndeclare i32 @printf(ptr, ...)\ndeclare void @llvm.trap()\ndeclare void @exit(i32) noreturn\n\n");
    if program.functions.iter().any(|f| f.locals.iter().any(|ty|ty.owns())) || functions.contains("@free(") || functions.contains("@ot_copy_text(") || functions.contains("@ot_text_len(") || functions.contains("@ot_concat_text(") {
        let size = if usize::BITS == 64 { "i64" } else { "i32" };
        let wide = if usize::BITS == 64 { "  ret i64 %len" } else { "  %wide = zext i32 %len to i64\n  ret i64 %wide" };
        writeln!(out, "declare ptr @malloc({size})\ndeclare void @free(ptr)\ndeclare {size} @strlen(ptr)\ndeclare ptr @memcpy(ptr, ptr, {size})\n\ndefine internal i64 @ot_text_len(ptr %text) {{\nentry:\n  %len = call {size} @strlen(ptr %text)\n{wide}\n}}\n\ndefine internal ptr @ot_copy_text(ptr %text) {{\nentry:\n  %len = call {size} @strlen(ptr %text)\n  %overflow = icmp eq {size} %len, -1\n  br i1 %overflow, label %bad, label %alloc\nalloc:\n  %size = add {size} %len, 1\n  %mem = call ptr @malloc({size} %size)\n  %null = icmp eq ptr %mem, null\n  br i1 %null, label %bad, label %copy\ncopy:\n  call ptr @memcpy(ptr %mem, ptr %text, {size} %size)\n  ret ptr %mem\nbad:\n  call void @llvm.trap()\n  unreachable\n}}\n").unwrap();
        writeln!(out, "define internal ptr @ot_concat_text(ptr %a, ptr %b) {{\nentry:\n  %alen = call {size} @strlen(ptr %a)\n  %blen = call {size} @strlen(ptr %b)\n  %room = sub {size} -1, %blen\n  %overflow = icmp uge {size} %alen, %room\n  br i1 %overflow, label %bad, label %alloc\nalloc:\n  %len = add {size} %alen, %blen\n  %size = add {size} %len, 1\n  %mem = call ptr @malloc({size} %size)\n  %null = icmp eq ptr %mem, null\n  br i1 %null, label %bad, label %copy\ncopy:\n  call ptr @memcpy(ptr %mem, ptr %a, {size} %alen)\n  %tail = getelementptr i8, ptr %mem, {size} %alen\n  %bsize = add {size} %blen, 1\n  call ptr @memcpy(ptr %tail, ptr %b, {size} %bsize)\n  ret ptr %mem\nbad:\n  call void @llvm.trap()\n  unreachable\n}}\n").unwrap();
    }
    if functions.contains("@ot_http_get(") {out.push_str("declare ptr @ot_http_get(ptr, ptr, ptr)\n\n");}
    module.globals(&mut out); out.push('\n'); out.push_str(&functions);
    let main = program.functions.iter().find(|f| f.name == "main").expect("checked main");
    out.push_str("define i32 @main() {\nentry:\n");
    if main.result == Type::Unit { writeln!(out, "  call void @{}()\n  ret i32 0\n}}", mangled("main")).unwrap(); }
    else { writeln!(out, "  %result = call i32 @{}()\n  ret i32 %result\n}}", mangled("main")).unwrap(); }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn validate_with_opt(ir: &str) {
        if let Some(opt) = std::env::var_os("OTEBIS_LLVM_OPT") {
            use std::{io::Write, process::{Command, Stdio}};
            let mut child = Command::new(opt).args(["-passes=verify", "-disable-output", "-"]).stdin(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
            child.stdin.take().unwrap().write_all(ir.as_bytes()).unwrap();
            let result = child.wait_with_output().unwrap(); assert!(result.status.success(), "{}\n{ir}", String::from_utf8_lossy(&result.stderr));
        }
    }
    #[test]
    fn emits_real_scalar_llvm_ir_and_checks_it() {
        let program = crate::llvm::typed::parse_and_check("koroche twice(n:i64)->i64 { otebis n*2; } koroche main(){ gaz x:i64 = twice(21); bazar(x); bazar(1.0f64 / 2.0); bazar(true); bazar(\"Привет\"); }").unwrap();
        let ir = generate(&program);
        assert!(ir.contains("mul i64")); assert!(ir.contains("fdiv double")); assert!(ir.contains("call i32 (ptr, ...) @printf")); assert!(ir.contains("define i32 @main()"));
        validate_with_opt(&ir);
    }
    #[test]
    fn division_is_guarded_and_logic_short_circuits() {
        let p = crate::llvm::typed::parse_and_check("koroche main(){ gaz x = false && (10/0 == 1); bazar(x); }").unwrap();
        let ir = generate(&p); assert!(ir.contains("call void @llvm.trap()")); assert!(ir.contains("phi i1")); validate_with_opt(&ir);
    }
}
