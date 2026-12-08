//! ほかで書き換えられたファイルに、タブに戻ったときに気づく（タブを選んだ・ウインドウにフォーカスが戻った・
//! 起動して選んでいるタブを見せた）。
//!
//! 書き換えられたか・どうするか（保存していない変更がなければ読み直す・あれば知らせる）は付帯情報が決める
//! （[`DocumentEvent::Returned`]。比べ方は保存の前の判定と同じ）。ここはディスクの今の印を取って渡し、
//! 頼まれたら読み直す。
//!
//! ファイルの見張り（watcher）は使わない。印を取る（stat する）のは、ファイルのタブに戻るたびに 1 回で、画面の
//! スレッドで取る（裏で取ると、その間の保存と順番が入れ替わり、保存した自分の書き込みを、ほかの書き換えと
//! 見誤ることがある）。

use std::path::{Path, PathBuf};

use gpui_kit::{Context, Window};
use zz_core::app::document::{DiskStamp, DocumentEvent, Reading};
use zz_core::encoding::DecodedFile;

use super::DocumentView;
use super::notices::Severity;
use crate::i18n::tf;
use crate::rope_text::RopeText;

impl DocumentView {
    /// タブに戻った: ファイルのタブなら、ディスクの今の印を付帯情報に渡す
    pub(super) fn check_disk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.document.path() else {
            return;
        };
        let disk = self.host.disk_stamp(path);
        self.send_document(DocumentEvent::Returned { disk }, window, cx);
    }

    /// ほかで書き換えられた、保存していない変更のないタブのファイルを、今の文字コードで読み直す
    /// （[`DocumentEffect::ReadAgain`](zz_core::app::document::DocumentEffect::ReadAgain)）。カーソルの行と列は
    /// 付帯情報が保つ。読めなければ誤りとして知らせる（同じ書き換えには、もう読み直そうとしない）
    pub(super) fn read_again(
        &mut self,
        disk: DiskStamp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.document.path().map(Path::to_path_buf) else {
            return;
        };
        match self.host.load_file_as(&path, self.document.encoding()) {
            Ok(document) => {
                log::debug!("external change: reloaded a tab without unsaved changes");
                let cursor = {
                    let editor = self.editor.read(cx);
                    zz_core::cli::position_at(&RopeText(editor.text()), editor.cursor())
                };
                let reading = Reading::ChangedElsewhere { cursor };
                self.apply_reading(path, document, Some(disk), reading, window, cx);
            }
            Err(error) => {
                log::debug!("external change: cannot reload a tab without unsaved changes");
                self.show_notice_text(
                    tf!("Cannot reload the file changed elsewhere: {}", error),
                    Severity::Error,
                );
            }
        }
    }

    /// 読んだファイルを付帯情報に渡し、テキストを置き換える（`:e!`・文字コードを指定して開き直す・ほかで
    /// 書き換えられたときの読み直し）。`disk` は読む前に取ったディスクの印
    pub(super) fn apply_reading(
        &mut self,
        path: PathBuf,
        document: DecodedFile,
        disk: Option<DiskStamp>,
        reading: Reading,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let language = crate::languages::detect(&path, &document.text);
        self.send_document(
            DocumentEvent::Loaded {
                path,
                document,
                language,
                disk,
                reading,
            },
            window,
            cx,
        );
        self.log_soft_wrap_off_for_size(cx);
        self.refresh_file_mode();
    }
}
