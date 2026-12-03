//! ハイライト

pub mod conf;
pub mod cursor_context;
pub mod delimited;
pub mod dotenv;
pub mod language;
pub mod token;

pub use language::SyntaxLanguage;
pub use token::{HighlightToken, TokenKind};
