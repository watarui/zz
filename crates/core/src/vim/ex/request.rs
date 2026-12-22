//! Ex コマンドが Shell に頼むもの（保存・閉じる・タブ・表示の設定・外部コマンド）

use super::super::incoming::IncomingLines;
use crate::config::TabWidth;
use crate::user_text::UserText;

/// Shell に頼むもの。`ex::apply` は [`super::super::step::Effect::App`] で返すだけで、どれも Shell が当てる
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppRequest {
    /// `:w` `:w!`
    Write(Overwrite),
    /// `:w ファイル` `:w! ファイル`（このタブの名前は変えずに、テキストをそのファイルに書く。無題のタブなら
    /// `:sav` と同じ）
    WriteCopy {
        name: UserText,
        overwrite: Overwrite,
    },
    /// `:sav ファイル` `:sav! ファイル`
    SaveAs {
        name: UserText,
        overwrite: Overwrite,
    },
    /// `:q` `:close` `:bd` `:tabc`（失うものがあれば尋ねる）
    Close,
    /// `:q!`: 保存していない変更を捨てて、尋ねずに閉じる
    Discard,
    /// `:wq` `:wq!`: いつも書いてから閉じる（書けなければ閉じない）
    WriteAndClose(Overwrite),
    /// `:x` `:x!`: 保存していない変更があるときだけ書いてから閉じる
    Exit(Overwrite),
    /// `:e!`: 変更を捨ててファイルを読み直す
    Revert,
    Tabs(TabRequest),
    /// `:set wrap` `:set nonu` `:set list!`
    SetOption(VimOption, Toggle),
    /// `:set tabstop=4` `:set shiftwidth=4` と `:retab 4`（zz の字下げの幅はタブの幅と同じ 1 つ）
    SetTabWidth(TabWidth),
    /// `:r ファイル` `:r !コマンド`: 届いた中身を `incoming` のとおりに差し込む
    InsertLines {
        source: InsertSource,
        incoming: IncomingLines,
    },
    /// `:!コマンド`
    RunExternal(UserText),
    /// `:{範囲}!コマンド`: 範囲の行（[`IncomingLines::input`]）をコマンドに通して、`incoming` のとおりに出力で
    /// 置き換える
    Filter {
        command: UserText,
        incoming: IncomingLines,
    },
}

impl AppRequest {
    /// テキストを書いて、開いたままにする頼みごとか（マクロの中なら、このあともテキストを変えうる。書いてから閉じる
    /// 頼みごとは、残りの枠を捨てるので（[`Self::leaves`]）、あとで変わらない）
    #[must_use]
    pub const fn writes_text(&self) -> bool {
        matches!(
            self,
            Self::Write(_) | Self::WriteCopy { .. } | Self::SaveAs { .. }
        )
    }

    /// タブを替えるか閉じる頼みごとか（出したら、流している残りの枠を捨てる。その先は別のタブに当てるものかも
    /// しれないので）
    #[must_use]
    pub const fn leaves(&self) -> bool {
        match self {
            Self::Tabs(_)
            | Self::Close
            | Self::Discard
            | Self::Exit(_)
            | Self::WriteAndClose(_)
            | Self::Revert => true,
            Self::Write(_)
            | Self::WriteCopy { .. }
            | Self::SaveAs { .. }
            | Self::SetOption(..)
            | Self::SetTabWidth(_)
            | Self::InsertLines { .. }
            | Self::RunExternal(_)
            | Self::Filter { .. } => false,
        }
    }
}

/// 読み取り専用のタブのファイルにも書くか（`:w!` `:wq!` `:wa!` `:sav!` の `!`）。
/// `!` は、読んだあとにほかで書き換えられたファイルへの上書きも通す（Vim と同じ）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Overwrite {
    /// 読み取り専用のタブのファイルには書かない
    Unforced,
    /// `!` を付けた: 読み取り専用のタブのファイルにも書く
    Forced,
}

/// `:r` で差し込むもの
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InsertSource {
    File(UserText),
    /// コマンドの標準出力
    External(UserText),
}

/// タブ（Vim のバッファ）を扱う頼み
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TabRequest {
    /// `:ls` `:buffers` `:files`（タブの一覧から選ぶ）
    List,
    /// `:bn` `:tabn`
    Next,
    /// `:bp` `:bN` `:tabp`
    Previous,
    /// `:b 3` `:tabn 3`。タブの位置（0 始まり。`:b 3` なら 2）
    Go(usize),
    /// 最後のタブ（`]B`。Ex コマンドからは作らない）
    Last,
    /// 前に選んでいたタブ（`:b#` `:e#`。Vim の alternate file）
    Alternate,
    /// `:enew` `:tabnew`（新しい空のタブ）
    New,
    /// `:e ファイル` `:tabe ファイル`（開いていればそのタブ、なければ新しいタブで開く）
    Edit(UserText),
    /// `:wa` `:wa!`（変更のあるタブをすべて保存）
    WriteAll(Overwrite),
    /// `:qa`（すべてのタブを閉じる）
    CloseAll,
    /// `:qa!`（すべてのタブを、保存していない変更を捨てて、尋ねずに閉じる）
    DiscardAll,
    /// `:wqa` `:xa`（変更のあるタブをすべて保存してから、すべてのタブを閉じる）
    WriteAndCloseAll(Overwrite),
    /// `:help` `:h`（キーの一覧のタブを開く。Vim のヘルプの代わり）
    Keys,
}

/// `:set` で切り替えられる表示の設定
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VimOption {
    /// `wrap`
    Wrap,
    /// `number`
    LineNumbers,
    /// `list`
    Invisibles,
    /// `table`（Vim にはない。CSV / TSV を表で見せる）
    Table,
    /// `preview`（Vim にはない。Markdown をプレビューで見せる）
    Preview,
    /// `syntax`（このタブの色付けを入り切りする。Neovim の `syntax` は色付けの名前を持つ文字列の設定で、別のもの）
    Highlight,
}

/// 設定をどうするか（`:set wrap` / `:set nowrap` / `:set wrap!`）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Toggle {
    On,
    Off,
    Flip,
}
