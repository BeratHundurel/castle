//! Workflow definitions, validation and evaluation shared by storage and the
//! workflow UI. Kept free of GPUI so headless crates build without it.

mod evaluate;
mod mermaid;
mod model;
mod validate;

pub use evaluate::evaluate;
pub use mermaid::to_mermaid;
pub use model::*;
pub use validate::validate;
