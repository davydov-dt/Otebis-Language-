//! Conservative, structured definite ownership for the native String subset.
//! No references/borrow lifetime escape; only synchronous built-in read operations.
use super::{syntax::Type, typed::{TypedExpr, TypedFunction, TypedKind, TypedStmt}};
use crate::parser::ParseError;
use std::collections::HashSet;

#[derive(Clone, Default)]
struct State { visible: HashSet<usize>, live: HashSet<usize> }
struct Ownership<'a> { locals: &'a [Type], loop_outer: Vec<HashSet<usize>>, held: Vec<usize> }
impl Ownership<'_> {
    fn error(expr: &TypedExpr, message: &str) -> ParseError { ParseError { offset: expr.offset, message: message.into() } }
    fn expression(&mut self, expr: &mut TypedExpr, consume: bool, state: &mut State) -> Result<(), ParseError> {
        match &mut expr.kind {
            TypedKind::Var(id) if expr.ty.owns() => {
                let id = *id;
                if !state.live.contains(&id) { return Err(Self::error(expr, "use of moved String or owning Result; clone String before moving it or reinitialize a mutable variable")); }
                if consume {
                    if self.held.contains(&id) { return Err(Self::error(expr, "cannot move a String while an earlier operand of this expression reads it; clone or split the expression")); }
                    if self.loop_outer.iter().any(|outer| outer.contains(&id)) { return Err(Self::error(expr, "moving an outer String or owning Result inside a loop is not supported; clone String instead")); }
                    state.live.remove(&id); expr.kind = TypedKind::MoveVar(id);
                }
            }
            TypedKind::Propagate {value,..} | TypedKind::ResultValue { payload:value,.. } => self.expression(value,value.ty.owns(),state)?,
            TypedKind::MakeString(value) | TypedKind::CloneString(value) | TypedKind::Length(value) | TypedKind::Unary(_,value) => self.expression(value,false,state)?,
            TypedKind::Binary(_,left,right) => { self.expression(left,false,state)?; self.expression(right,false,state)?; }
            TypedKind::Concat(left,right) | TypedKind::Http(left,right) => {
                self.expression(left,false,state)?;
                let mark=self.held.len();
                if left.ty==Type::String { if let TypedKind::Var(id)=left.kind { self.held.push(id); } }
                self.expression(right,false,state)?; self.held.truncate(mark);
            }
            TypedKind::Call(_,args) => { for arg in args { self.expression(arg,arg.ty.owns(),state)?; } }
            TypedKind::BazarFormat { args,.. } => {
                let mark=self.held.len();
                for arg in args {
                    self.expression(arg,false,state)?;
                    if arg.ty==Type::String { if let TypedKind::Var(id)=arg.kind { self.held.push(id); } }
                }
                self.held.truncate(mark);
            }
            TypedKind::Bazar(value) => { if let Some(value) = value { self.expression(value,false,state)?; } }
            _ => {}
        }
        Ok(())
    }
    fn block(&mut self, body: &mut [TypedStmt], state: &mut State) -> Result<(), ParseError> {
        let outer = state.visible.clone();
        for stmt in body {
            match stmt {
                TypedStmt::Let(id, expression) | TypedStmt::Assign(id, expression) => {
                    self.expression(expression, self.locals[*id].owns(), state)?;
                    if self.locals[*id].owns() { state.visible.insert(*id); state.live.insert(*id); }
                }
                TypedStmt::Return(value) => { if let Some(value) = value { self.expression(value,value.ty.owns(),state)?; } }
                TypedStmt::Expr(value) | TypedStmt::Panic(value) => self.expression(value,false,state)?,
                TypedStmt::Match {value,ok_id,ok_body,err_id,err_body,..} => {
                    self.expression(value,value.ty.owns(),state)?;
                    let mut a=state.clone();let mut b=state.clone();
                    for (id,branch,body) in [(*ok_id,&mut a,&mut *ok_body),(*err_id,&mut b,&mut *err_body)] {
                        if self.locals[id].owns(){branch.visible.insert(id);branch.live.insert(id);}
                        self.block(body,branch)?;branch.visible.remove(&id);branch.live.remove(&id);
                    }
                    state.live=match(ok_body.last().is_some_and(TypedStmt::terminates),err_body.last().is_some_and(TypedStmt::terminates)) {
                        (true,false)=>b.live,(false,true)=>a.live,_=>a.live.intersection(&b.live).copied().collect(),
                    };
                }
                TypedStmt::If { condition, then_body, else_body, .. } => {
                    self.expression(condition,false,state)?;
                    let mut a=state.clone(); let mut b=state.clone();
                    self.block(then_body,&mut a)?; self.block(else_body,&mut b)?;
                    state.live = match (then_body.last().is_some_and(TypedStmt::terminates), else_body.last().is_some_and(TypedStmt::terminates)) {
                        (true,false) => b.live,
                        (false,true) => a.live,
                        _ => a.live.intersection(&b.live).copied().collect(),
                    };
                }
                TypedStmt::While { condition, body } => {
                    self.loop_outer.push(state.visible.clone());
                    self.expression(condition,false,state)?; let mut inner=state.clone();
                    self.block(body,&mut inner)?; self.loop_outer.pop();
                }
                TypedStmt::For { start,end,body,.. } => {
                    self.expression(start,false,state)?; self.expression(end,false,state)?;
                    self.loop_outer.push(state.visible.clone()); let mut inner=state.clone();
                    self.block(body,&mut inner)?; self.loop_outer.pop();
                }
                TypedStmt::Break | TypedStmt::Continue => {}
            }
        }
        state.visible=outer; state.live.retain(|id| state.visible.contains(id));
        Ok(())
    }
}

pub fn check(function: &mut TypedFunction) -> Result<(), ParseError> {
    let mut state=State::default();
    for (id,ty) in function.params.iter().enumerate() {
        if ty.owns() { state.visible.insert(id); state.live.insert(id); }
    }
    Ownership { locals: &function.locals, loop_outer: Vec::new(), held: Vec::new() }.block(&mut function.body,&mut state)
}

#[cfg(test)]
mod tests {
    use crate::llvm::typed::parse_and_check;
    #[test]
    fn rejects_use_after_move_even_on_conditional_path() {
        for source in [
            "gaz a=String(\"a\"); gaz b=a; bazar(a)",
            "gaz a=String(\"a\"); esli true { gaz b=a } bazar(a)",
            "gaz a=String(\"a\"); gaz b=a; bazar(\"{a}\")",
            "gaz a=String(\"a\"); gaz b=a; bazar(clone(a))",
        ] { assert!(parse_and_check(source).unwrap_err().message.contains("moved String"), "{source}"); }
        assert!(parse_and_check("gaz a=String(\"a\"); poka true { gaz b=a; hvatit }").unwrap_err().message.contains("outer String"));
        assert!(parse_and_check("gaz v_pol a=String(\"a\"); esli true { gaz b=a } a=String(\"new\"); bazar(a)").is_ok());
    }
}

#[cfg(test)]
mod call_tests {
    use crate::llvm::typed::parse_and_check;
    #[test]
    fn prevents_move_when_an_earlier_operand_still_reads_string() {
        for source in [
            "koroche id(s:String)=s\ngaz a=String(\"a\"); bazar(\"{a} {}\",id(a))",
            "koroche id(s:String)=s\ngaz a=String(\"a\"); bazar(a+id(a))",
            "koroche both(a:String,b:String)=a+b\ngaz a=String(\"a\"); bazar(both(a,a))",
            "koroche test(s:String)=len(s)>0\ngaz a=String(\"a\"); poka test(a) { hvatit }",
        ] { assert!(parse_and_check(source).is_err(), "{source}"); }
        assert!(parse_and_check("koroche id(s:String)=s\ngaz a=String(\"a\"); bazar(\"{a} {}\",id(clone(a)))").is_ok());
        assert!(parse_and_check("koroche recurse(n:i32,s:String)->String { esli n==0 { otebis s } otebis recurse(n-1,s+\"x\") }\nbazar(recurse(3,String(\"a\")))").is_ok());
    }
}

#[cfg(test)]
mod owning_result_tests {
    use crate::llvm::typed::parse_and_check;
    #[test]
    fn owning_results_cannot_alias_payloads_or_be_matched_twice() {
        for source in [
          "gaz s=String(\"a\"); gaz r:Result<String,bool> = zaebis(s); bazar(s)",
          "gaz r:Result<String,bool> = zaebis(String(\"a\")); razberi r {zaebis(x){} ne_vyvez(e){}} razberi r {zaebis(x){} ne_vyvez(e){}}",
          "gaz r:Result<String,bool> = zaebis(String(\"a\")); gaz q=r; pofig r",
          "gaz r:Result<String,bool> = zaebis(String(\"a\")); razberi r {zaebis(x){gaz y=x; bazar(x)} ne_vyvez(e){}}",
        ] {let error=parse_and_check(source).unwrap_err();assert!(error.message.contains("moved String or owning Result"),"{source}: {}",error.message);}
    }
}
