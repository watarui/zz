//! ファイルの読み書き（IO はこのファイルに集める）。

use std::path::{Path, PathBuf};

use zz_core::encoding::{DecodedDocument, EncodeError, LineEnding, TextEncoding};

/// 読めなかった理由。文面は [`std::fmt::Display`]
#[derive(Debug)]
pub enum LoadError {
    Io(std::io::Error),
    UnknownEncoding,
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(f, "{error}"),
            Self::UnknownEncoding => write!(f, "文字コードが分かりません"),
        }
    }
}

/// 保存できなかった理由
#[derive(Debug)]
pub enum SaveError {
    Io(std::io::Error),
    Encode(EncodeError),
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(f, "{error}"),
            Self::Encode(EncodeError::Unrepresentable {
                character,
                encoding,
                ..
            }) => write!(
                f,
                "「{character}」は {} で表せません",
                encoding.display_name()
            ),
        }
    }
}

/// ファイルを読み、文字コード・改行コードを判別して LF にそろえる
pub fn load(path: &Path) -> Result<(PathBuf, DecodedDocument), LoadError> {
    let bytes = std::fs::read(path).map_err(LoadError::Io)?;
    let document = zz_core::encoding::decode(&bytes).map_err(|_| LoadError::UnknownEncoding)?;
    // 相対パスで開いても、保存先がずれないように絶対パスにしておく
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    Ok((path, document))
}

/// 文字コード・改行コードを変えて保存する
pub fn save(
    path: &Path,
    text: &str,
    encoding: TextEncoding,
    line_ending: LineEnding,
) -> Result<(), SaveError> {
    let bytes =
        zz_core::encoding::encode(text, encoding, line_ending).map_err(SaveError::Encode)?;
    std::fs::write(path, bytes).map_err(SaveError::Io)
}
