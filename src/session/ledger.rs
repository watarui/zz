//! 書いた本文の控え: タブごとに、どの本文をどのファイルに書いたか。
//!
//! 本文が前に書いたものと同じタブは書き直さず、前のファイルを指す（大きな保存していないタブがあっても、ほかの
//! タブで打つたびに書き直さない）。同じかどうかは中身を比べずに決める:
//! - 画面の本文（[`SessionText::Live`]）は、画面の番号と文書の世代と長さが同じなら同じ
//! - 読んである本文（[`SessionText::Stored`]）は、同じ `Arc` なら同じ（控えが `Arc` を持つので、別の本文が同じ
//!   番地に来ることはない）
//! - 本文のファイル（[`SessionText::File`]）は書かずに、そのファイルを指す
//!
//! 控えを置き換えるのは、書き出しが最後まで（`session.json` まで）終わってから（[`Ledger::commit`]）。
//! 途中で失敗したら、次の書き出しでまた書く。

use std::collections::HashMap;
use std::sync::Arc;

use zz_core::app::tabs::TabId;

use super::{Session, SessionText, TextRef, TextVersion};

/// 書いた本文の控え
#[derive(Debug, Default)]
pub struct Ledger {
    tabs: HashMap<TabId, (Key, TextRef)>,
}

/// 書いた本文を見分けるもの
#[derive(Debug)]
enum Key {
    Live(TextVersion, usize),
    Stored(Arc<str>),
}

impl Key {
    fn of(text: &SessionText) -> Option<Self> {
        match text {
            SessionText::Live(live) => Some(Self::Live(live.version, live.rope.len())),
            SessionText::Stored(text) => Some(Self::Stored(text.clone())),
            SessionText::File(_) => None,
        }
    }

    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Live(a, a_len), Self::Live(b, b_len)) => a == b && a_len == b_len,
            (Self::Stored(a), Self::Stored(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

/// 1 回の書き出しで書いた本文（または前のものを指した本文）
#[derive(Debug)]
pub struct Written {
    /// タブと同じ並びの、本文のファイルの参照（本文を残さないタブは `None`）
    pub texts: Vec<Option<TextRef>>,
    /// 書き出しが終わったら置き換える控え
    next: Ledger,
}

impl Ledger {
    /// `session` の本文を書く。前に書いたものと同じ本文は書かずにそのファイルを指し、ほかは `write` で書く
    /// （返すのは書いたファイルの参照）。本文のファイルのまま（[`SessionText::File`]）の本文は、いつもそのファイルを
    /// 指し、`write` に渡さない。控えはまだ変えない（[`Self::commit`]）
    pub fn write(
        &self,
        session: &Session,
        mut write: impl FnMut(TabId, &SessionText) -> std::io::Result<TextRef>,
    ) -> std::io::Result<Written> {
        let mut next = Self::default();
        let mut texts = Vec::with_capacity(session.tabs.len());
        for session_tab in &session.tabs {
            let id = session_tab.tab.id;
            let Some(text) = &session_tab.text else {
                texts.push(None);
                continue;
            };
            let reference = match (text, self.unchanged(id, text)) {
                (SessionText::File(file), _) => file.reference().clone(),
                (_, Some(reference)) => reference.clone(),
                (_, None) => write(id, text)?,
            };
            if let Some(key) = Key::of(text) {
                next.tabs.insert(id, (key, reference.clone()));
            }
            texts.push(Some(reference));
        }
        Ok(Written { texts, next })
    }

    /// 書き出しが最後まで終わった。控えを今度のものにする
    pub fn commit(&mut self, written: Written) {
        *self = written.next;
    }

    /// 前に書いたものと同じ本文なら、そのファイル
    fn unchanged(&self, id: TabId, text: &SessionText) -> Option<&TextRef> {
        let key = Key::of(text)?;
        let (written, reference) = self.tabs.get(&id)?;
        written.same(&key).then_some(reference)
    }
}
