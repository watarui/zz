//! ハイライト

pub mod conf;
pub mod definition;
pub mod delimited;
pub mod dotenv;
pub mod language;
pub mod registry;
pub mod rules;
pub mod token;

pub use definition::{Engine, Syntax, SyntaxError};
pub use language::SyntaxLanguage;
pub use registry::{Language, Languages, PLAIN_NAME};
pub use token::{HighlightToken, TokenKind};
