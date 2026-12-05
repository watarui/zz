//! 文字コード・改行コード・ファイルのアクセス権

pub mod codec;
pub mod line_ending;
pub mod permissions;
pub mod text_encoding;

pub use codec::{DecodeError, DecodedDocument, EncodeError, decode, decode_as, encode};
pub use line_ending::{
    BreakKind, DetectedLineEndings, LineEnding, LineEndings, OriginalLineEndings, SaveLineEndings,
};
pub use permissions::FileMode;
pub use text_encoding::TextEncoding;
