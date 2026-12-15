//! 文字コード・改行コード

pub mod codec;
pub mod line_ending;
pub mod text_encoding;

pub use codec::{
    DecodeError, DecodedFile, EncodeError, EncodedChar, decode, decode_as, decode_like, encode,
    encode_char,
};
pub use line_ending::{
    BreakKind, DefaultLineEndings, DetectedLineEndings, LineEnding, OriginalLineEndings,
    SaveLineEndings,
};
pub use text_encoding::TextEncoding;
