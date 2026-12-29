//! Front end for the Otebis systems language.
/// Compiler version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub mod lexer;

pub mod parser;

pub mod lower;

pub mod diagnostics;

pub mod backend;

pub mod llvm;
