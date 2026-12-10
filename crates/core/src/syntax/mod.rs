//! ハイライト

pub mod definition;
pub mod delimited;
pub mod lines;
pub mod record_fields;
pub mod registry;
pub mod rules;

pub use definition::{Engine, LanguageDefinition, LanguageDefinitionError, Sensitivity};
pub use registry::{Language, Languages, PLAIN_NAME, code_block_word};
