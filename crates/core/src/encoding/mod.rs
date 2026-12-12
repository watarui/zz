//! 文字コード・改行コード・ファイルのアクセス権

pub mod codec;
pub mod line_ending;
pub mod original_bytes;
pub mod permissions;
pub mod text_encoding;

pub use codec::{
    DecodeError, DecodedFile, EncodeError, EncodedChar, decode, decode_as, decode_like, encode,
    encode_char, encode_with,
};
pub use line_ending::{
    BreakKind, DefaultLineEndings, DetectedLineEndings, LineEnding, OriginalLineEndings,
    SaveLineEndings,
};
pub use original_bytes::{CodeWidths, KeptCounts, OriginalBytes, SaveBytes};
pub use permissions::FileMode;
pub use text_encoding::TextEncoding;
