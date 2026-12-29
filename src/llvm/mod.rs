//! Independent Otebis frontend and direct textual LLVM IR backend.
//! This path does not generate Rust source or use rustc as an output backend.
mod tokens;

pub mod syntax;

pub mod typed;
mod ownership;

pub mod ir;

pub fn emit_llvm(source: &str) -> Result<String, crate::parser::ParseError> {
    Ok(ir::generate(&typed::parse_and_check(source)?))
}

pub mod toolchain;
