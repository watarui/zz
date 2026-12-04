//! ハイライト

pub mod definition;
pub mod delimited;
pub mod lines;
pub mod registry;
pub mod rules;

pub use definition::{Engine, Syntax, SyntaxError};
pub use registry::{Language, Languages, PLAIN_NAME};
