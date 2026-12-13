//! 日本語の対訳表（英語の文 → 日本語の文）。
//!
//! 英語の文はコードに書いたものと 1 字も違わないこと（`catalog_tests` が確かめる）。
//! 並びは英語の文の順（`catalog_tests` が確かめる）にしておくと、探しやすく、差分も読みやすい。

use std::collections::HashMap;
use std::sync::OnceLock;

/// 対訳表。`{}` の数（`{0}` のような番号でもよい）は英語と合わせる
pub(super) const TABLE: &[(&str, &str)] = &[
    (" (HEAD)", "（HEAD）"),
    (" (saved)", "（保存済み）"),
    (" · {}", "・{}"),
    (" · {} = unknown value", "・{} = 知らない値"),
    (" · {} = {}", "・{} = {}"),
    (" · {} is not {}", "・{} は {} でない"),
    ("\"name\" is missing", "\"name\" がありません"),
    (
        "\"{}\" cannot be represented in {}",
        "「{}」は {} で表せません",
    ),
    (
        "\"{}\" goes past the width ({})",
        "\"{}\" が幅（{}）からはみ出しています",
    ),
    (
        "\"{}\" has \"{}\", which cannot be written in {}",
        "\"{0}\" に、{2} で書けない字 \"{1}\" があります",
    ),
    (
        "\"{}\" has an invalid value",
        "\"{}\" の値が正しくありません",
    ),
    ("\"{}\" is missing", "\"{}\" がありません"),
    (
        "\"{}\" is not a command",
        "\"{}\" というコマンドはありません",
    ),
    (
        "\"{}\" is not a key: write modifiers and a key name joined with -, such as ctrl-s",
        "\"{}\" はキーとして読めません（ctrl-s のように、修飾キーとキーの名前を - でつなぎます）",
    ),
    (
        "\"{}\" is not a valid regular expression: {}",
        "\"{}\" は正規表現として読めません: {}",
    ),
    (
        "\"{}\" is not one key: write one letter, digit, symbol or space",
        "\"{}\" は 1 つのキーではありません（英数字・記号・空白を 1 文字で書きます）",
    ),
    (
        "\"{}\" is sensitive, so the definition needs sensitive = true at the top",
        "\"{}\" を伏せるには、定義のいちばん上に sensitive = true が要ります",
    ),
    (
        "\"{}\" must be {} long, the same as \"len\"",
        "\"{}\" の長さは \"len\" と同じ {} にします",
    ),
    (
        "\"{}\" overlaps \"{}\"",
        "\"{}\" が \"{}\" と重なっています",
    ),
    (
        "(Not text, so there is no preview)",
        "（文字ではないのでプレビューできません）",
    ),
    ("(changed in settings)", "（設定で変更）"),
    ("(no output)", "（出力なし）"),
    (", ", "、"),
    (", then ", " → "),
    ("1 character", "1 文字"),
    ("1 cursor", "カーソル 1"),
    (
        ": opens like the command palette and lists matching Ex commands as you type",
        ": はコマンドパレットのように開き、打つたびに合う Ex コマンドを並べる",
    ),
    ("<Leader> (app commands)", "<Leader>（アプリのコマンド）"),
    (
        "A Ctrl key after `g` `z` `Z` `]` `[` or after a key that waits for a character (`f` `t` `r` `m` `q` `@` and so on) drops the half-typed command and does nothing (`Ctrl-D` after `r` replaces with that control character)",
        "`g` `z` `Z` `]` `[` のあと、または文字を待つキー（`f` `t` `r` `m` `q` `@` など）のあとに Ctrl のキーを打つと、打ちかけのコマンドを捨てて何もしない（`r` のあとの `Ctrl-D` は、その制御文字で置き換える）",
    ),
    (
        "A Vim quirk that changes text you did not expect with a motion that does not move. Matching it gains nothing",
        "動かないモーションで思わぬ所の文字が変わる、Vim の癖。まねても得がない",
    ),
    (
        "A `;` after the search offset starts another search from the match found (`/foo/;/bar` goes to the bar after the next foo)",
        "検索のオフセットの後ろの `;` は、見つけた一致からさらに探す（`/foo/;/bar` は次の foo の後ろの bar へ）",
    ),
    (
        "A `g^` that does not move (the cursor is already on the first non-blank) sets the column that `j` and `k` keep to the start of the line (on a of `    abc` with a longer line below: `g^j` lands at the start of the line below)",
        "動かない `g^`（カーソルがもう最初の空白でない文字にある）は、`j` `k` で保つ列を行頭にする（下に長い行がある `    abc` の a の上で `g^j` は下の行の行頭へ）",
    ),
    (
        "A backwards range (`:3,1d` in a 3-line text, `:2,$>` in a one-line text) asks whether to swap it (y/n) and takes the next key as the answer (y swaps and runs it; `:2,$>` still has no line 2, so E16)",
        "後ろ向きの範囲（3 行のテキストで `:3,1d`、1 行のテキストで `:2,$>`）を打つと、入れ替えてよいか（y/n）を聞き、次に打つキーを答えにする（y なら入れ替えて実行する。`:2,$>` は入れ替えても 2 行目がないので E16）",
    ),
    (
        "A backwards range is almost always meant to be swapped. Without the question, the next key is never taken as an answer",
        "後ろ向きの範囲は、ほとんどが入れ替えてほしいとき。聞かなければ、次に打つキーを答えに取られることもない",
    ),
    (
        "A block yanked with `$` turns each line short of the block into spaces one wider than the block, and putting it pads the other lines only to the block width (on a of the three lines `abc`, `d`, `efgh`: `$<C-v>jjy` and then `<C-v>jjp` makes line 3 `efghh`, and `0P` makes the lines `c abc`, `   d`, `ghefgh`)",
        "`$` でヤンクした矩形では、矩形の左端に届かない行が矩形の幅より 1 つ多い空白になり、貼るときはほかの行を矩形の幅までしか埋めない（`abc` `d` `efgh` の 3 行の a の上で `$<C-v>jjy` のあと `<C-v>jjp` は、3 行目を `efghh` にする。`0P` は 3 行を `c abc` `   d` `ghefgh` にする）",
    ),
    (
        "A change that changes nothing (`<` on a line without indent, `gu` on lowercase text, Backspace in Replace mode before anything is typed over) still makes an undo step, so `u` undoes it: the text stays and only the cursor moves. In Replace mode the step starts where such a key is typed (on f of `abc def`, `RZ<C-w><C-w>x<Esc>u` goes back to f)",
        "何も変えない変更（字下げのない行の `<`、小文字だけの `gu`、置換モードで何も上書きしないうちの Backspace）も元に戻す段になり、`u` はそれを戻す: テキストはそのままで、カーソルだけが動く。置換モードの段は、そういうキーを打った所から始まる（`abc def` の f で `RZ<C-w><C-w>x<Esc>u` は f へ戻る）",
    ),
    ("A character is not in {}", "{} にない字がある"),
    (
        "A count past 99999 is only typed by mistake. A smaller limit keeps such a count from repeating an insert or a put for a long time",
        "99999 を超える回数は打ち間違いでしか打たない。上限を小さくして、そうした回数で入力や貼り付けを長く繰り返さないようにする",
    ),
    (
        "A count stops growing at 99999 (the same keys make 99999)",
        "回数は 99999 で頭打ちになる（同じキーで 99999 になる）",
    ),
    (
        "A count stops growing at 999999999 (on 0, `1234567890<C-a>` makes 999999999)",
        "回数は 999999999 で頭打ちになる（0 の上で `1234567890<C-a>` を打つと 999999999 になる）",
    ),
    (
        "A failed motion (`b` at the start of the text, a `/` search with no match, `2$` on the last line) still sets the column that `j` and `k` keep to the current one (on a of the lines `a`, `bcd`: `$bj` goes to the start of line 2)",
        "失敗したモーション（テキストの先頭の `b`、見つからない `/` の検索、最後の行の `2$`）でも、`j` `k` で保つ列を今の列に変える（`a` `bcd` の 2 行の a の上で `$bj` は 2 行目の行頭へ）",
    ),
    (
        "A failed motion changes nothing (the same `$bj` goes to the end of line 2). A counted `b` or `ge` that reaches the start of the text partway fails but stays there, as in Neovim",
        "失敗したモーションは何も変えない（同じ `$bj` は 2 行目の行末へ）。回数付きの `b` `ge` が途中でテキストの先頭に着いたときは、Neovim と同じく失敗してもそこに残る",
    ),
    (
        "A final line break ends the last line, and nothing is drawn after it: a file with the lines `a` and `b` and a final line break shows lines 1 and 2 only. A click below line 2 puts the cursor on line 2 in any mode",
        "最後の改行は最後の行の終わりで、その後ろには何も描かない: `a` `b` の 2 行が改行で終わるファイルは、1 行目と 2 行目だけを見せる。2 行目より下を押すと、どのモードでもカーソルは 2 行目に置かれる",
    ),
    (
        "A line break does not fit in a field",
        "改行は項目に入らない",
    ),
    (
        "A macro keeps the arrow keys pressed in Insert mode (recording `ixy<Left>z<Esc>` into register a and playing it on `abc` gives `xzyabc`)",
        "マクロは Insert モードで押した矢印キーも残す（`ixy<Left>z<Esc>` をレジスタ a に記録して `abc` で再生すると `xzyabc`）",
    ),
    (
        "A macro keeps what was typed in Insert mode as text, without the arrow keys (the same `@a` gives `xzabc`). Undo steps and `\".` are cut at the move as in Neovim, and so is `.`, as in Vim (`.` of Neovim types the moves again)",
        "マクロは Insert モードで打ったものを文字として残し、矢印キーは残さない（同じ `@a` は `xzabc`）。元に戻す段と `\".` は、Neovim と同じく動いた所で切る。`.` も、Vim と同じく動いた所で切る（Neovim の `.` は動きも打ち直す）",
    ),
    (
        "A macro recorded with `qa` is the content of register a (the keys as text). `\"ap` puts it to edit, and `\"ay$` takes it back to use again",
        "`qa` で記録したマクロは、レジスタ a の中身（キーを並べた文字）になる。`\"ap` で貼って直し、`\"ay$` で取り込み直して使える",
    ),
    (
        "A macro that plays another macro which undoes goes on after the undo (register b holds `u` and register a holds `@bx`: `@a` undoes, then `x` deletes)",
        "元に戻すマクロを中で再生するマクロは、戻したあとも続ける（レジスタ b が `u`、レジスタ a が `@bx` なら、`@a` は戻してから `x` で消す）",
    ),
    (
        "A mark with an uppercase letter (`mA`) remembers the file too: `'A` jumps there from any other file",
        "大文字の印（`mA`）はファイルも覚える: ほかのファイルからも `'A` でそこへ飛ぶ",
    ),
    (
        "A new mode touches how modes are kept, how the first typed character goes in, Japanese input, `.` and the table view (about 600 to 1000 lines). Rarely used",
        "モードが 1 つ増えるので、モードの持ち方・最初に打った文字の入れ方・日本語入力・`.`・表表示に手が入る（600〜1000 行ほど）。めったに使わない",
    ),
    (
        "A pinned tab stays until you unpin it, as with `:q` and `:qa`",
        "ピン留めしたタブは、外すまで残る（`:q` `:qa` と同じ）",
    ),
    (
        "A popular mapping, built in as a setting ([vim] escape_sequences; empty to turn off)",
        "よく使われる割り当てを設定に入れた（[vim] escape_sequences。空にすると使わない）",
    ),
    (
        "A question in the middle of typing keys stops them. Nothing is lost by stopping: the other change stays on disk and yours in the tab until you choose with `:w!` or `:e!`",
        "キーを打っている途中で聞かれると、打つ手が止まる。止めても失うものはない: `:w!` か `:e!` で選ぶまで、ほかの変更はディスクに、自分の変更はタブに残る",
    ),
    (
        "A quirk of mappings in Neovim. Matching it gains nothing",
        "Neovim の割り当ての癖。合わせても得がない",
    ),
    (
        "A quirk that silently changes a character you did not type in Replace mode. Matching it gains nothing",
        "Replace モードで、打っていない文字を黙って変える癖。まねても得がない",
    ),
    (
        "A regular expression cannot be compared with < or >: {}",
        "正規表現は < や > で比べられません: {}",
    ),
    (
        "A sentence ends at `.` `!` `?` followed by a space or the line end. 。！？ do not end one, so `)` in Japanese text without spaces jumps to the next paragraph",
        "文は、後ろに空白か行末がある `.` `!` `?` で終わる。`。！？` では終わらないので、空白のない日本語の文章で `)` を打つと次の段落まで飛ぶ",
    ),
    ("A to Z", "A から Z"),
    (
        "A zz tab holds one file, and each tab keeps its own Vim state. Going back across tabs needs a jump list shared by the tabs (`gt` and `Ctrl-^` switch tabs)",
        "zz のタブは 1 つのファイルで、Vim の状態もタブごとに持つ。タブをまたいで戻るには、タブで分け合うジャンプリストが要る（タブは `gt` `Ctrl-^` で切り替える）",
    ),
    (
        "A zz tab holds one file, so there is no alternate file (`Ctrl-^` goes to the tab you came from), and expressions need Vim script, which zz does not have. E354 says so instead of putting another register, and a delete still keeps what it deleted",
        "zz のタブは 1 つのファイルなので、オルタネートファイルはない（`Ctrl-^` は前にいたタブへ移る）。式には Vim script が要るが、zz にはない。E354 でそう知らせ、ほかのレジスタを貼らない。削除は消したものを残す",
    ),
    (
        "Add a blank line above (a count adds more)",
        "上に空の行を足す（回数でその行数）",
    ),
    (
        "Add a blank line below (a count adds more)",
        "下に空の行を足す（回数でその行数）",
    ),
    ("Add a row above and edit it", "上に行を足して書き始める"),
    (
        "Add a row below / above and edit it",
        "下 / 上に行を足して書き始める",
    ),
    ("Add a row below and edit it", "下に行を足して書き始める"),
    (
        "Add more on each selected line (makes a sequence)",
        "選んだ行ごとに 1 つずつ多く足す（連番を作る）",
    ),
    ("Add to the number under the cursor", "カーソルの数に足す"),
    ("Added", "追加済み"),
    (
        "After Replace mode with Backspace, `Ctrl-W`, `Ctrl-U` or Tab, `\".` holds the text Replace mode left (the same `\".p` puts the same 3 spaces)",
        "Backspace・`Ctrl-W`・`Ctrl-U`・Tab を打った Replace モードのあとも、`\".` は Replace モードが残した文字列を持つ（同じ `\".p` は同じ 3 つの空白を入れる）",
    ),
    ("After Z", "Z のあと"),
    ("After ] or [", "] か [ のあと"),
    (
        "After `:` from Visual mode, `\":` and `@:` hold the command with `'<,'>` in front (after `Vj:s/a/b/`, `@:` runs it again on the lines last selected)",
        "Visual モードから `:` を打ったあとの `\":` と `@:` は、前に `'<,'>` の付いたコマンドを持つ（`Vj:s/a/b/` のあとの `@:` は、最後に選んだ行にもう一度当てる）",
    ),
    ("After an operator", "オペレータのあと"),
    ("After g", "g のあと"),
    (
        "After moving with the arrow keys, Home, End or the word moves in Insert mode, `.` types the whole insert again, the moves included (on `abc`, `ixy<Left>z<Esc>$.` gives `xzyabxzyc`)",
        "Insert モードで矢印キー・Home・End・語の移動で動いたあと、`.` は動きも含めて入力の全部を打ち直す（`abc` で `ixy<Left>z<Esc>$.` は `xzyabxzyc`）",
    ),
    (
        "After replacing a character with `r`, going back with Backspace in Replace mode (`R`) past where typing started also restores what `r` replaced (on a of `abc`: `rQlR<BS>` gives `abc`)",
        "`r` で 1 文字を置き換えたあと、Replace モード（`R`）の Backspace で打ち始めより前へ戻ると、`r` で置き換えた文字まで元に戻す（`abc` の a の上で `rQlR<BS>` は `abc`）",
    ),
    ("After z", "z のあと"),
    ("Already recording a scene", "もう記録しています"),
    ("Also", "ほかの書き方"),
    ("Always the meaning in Normal", "どこでも Normal での意味"),
    (
        "An empty last line brought back by undo or redo does not count as a line until the cursor goes onto it (the same keys stay on line 1). One added by an edit with Vim keys counts at once, as in Neovim",
        "元に戻す・やり直すで戻った空の最後の行は、カーソルが乗るまで行に数えない（同じキーは 1 行目にとどまる）。Vim のキーの編集で足したものは、Neovim と同じくすぐに行に数える",
    ),
    (
        "An empty last line brought back by undo or redo is a line: on `abc`, `]<Space>u<C-r>j` goes to line 2",
        "元に戻す・やり直すで戻った空の最後の行は 1 行: `abc` で `]<Space>u<C-r>j` は 2 行目へ動く",
    ),
    (
        "An error message is in the status bar (not shown here while a sensitive tab is open)",
        "ステータスバーにエラーの通知メッセージがあります（機微なタブが開いている間は、ここに文を出しません）",
    ),
    (
        "An undo that changes nothing looks as if it did not work. The undo history keeps only the changes to the text",
        "何も変えない `u` は、効かなかったように見える。元に戻す履歴は、テキストの変更だけを覚える",
    ),
    ("Angle brackets", "山括弧"),
    (
        "Another zz is using the session, so the tabs in this window will not be kept.",
        "ほかの zz がセッションを使っているので、このウインドウのタブは残しません",
    ),
    (
        "Any other motion or text object works too",
        "ほかのモーション・テキストオブジェクトも使えます",
    ),
    ("Anywhere", "どこでも"),
    ("App commands", "アプリのコマンド"),
    (
        "App commands that the editor and list components handle themselves: {}",
        "エディタコンポーネントと一覧のコンポーネントが自分で受けるアプリのコマンド: {}",
    ),
    (
        "App commands, as in the text",
        "テキストと同じアプリのコマンド",
    ),
    ("App shortcuts", "アプリのショートカット"),
    ("Append to a macro", "マクロの後ろに足して記録する"),
    (
        "Append to a named register",
        "名前付きのレジスタの後ろに足す",
    ),
    ("Apply leftward", "左へ向けて当てる"),
    ("Apply to the selected cells", "選んだセルに当てる"),
    ("Apply to the selected lines", "選んだ行の全体に当てる"),
    ("Around a text object", "テキストオブジェクトの周りも含めて"),
    ("Ascending", "昇順"),
    ("Back to Normal", "Normal に戻る"),
    (
        "Back to a character on the line",
        "行の中の、次に打つ文字まで戻る",
    ),
    (
        "Back to just after a character on the line",
        "行の中の、次に打つ文字の手前まで戻る",
    ),
    ("Back to the enclosing (", "カーソルを囲む ( へ戻る"),
    ("Back to the enclosing {", "カーソルを囲む { へ戻る"),
    (
        "Back to the end of the previous WORD",
        "前の WORD（空白区切り）の終わりへ",
    ),
    ("Back to the end of the previous word", "前の単語の終わりへ"),
    ("Back to the start of the WORD", "WORD の頭まで戻る"),
    ("Back to the start of the paragraph", "段落の頭まで戻る"),
    ("Back to the start of the sentence", "文の頭まで戻る"),
    ("Back to the start of the word", "単語の頭まで戻る"),
    (
        "Back to the text (closes the Keys tab)",
        "テキストに戻る（キーの台帳のタブなら閉じる）",
    ),
    (
        "Before where typing started, the cursor only moves and no character changes (the same keys leave `Qbc`)",
        "打ち始めより前では、カーソルが動くだけで文字は変わらない（同じキーで `Qbc` のまま）",
    ),
    (
        "Besides the commands in the chapter \"{}\", : in the table view reads these. In the text view they are not commands.",
        "表表示の : は、「{}」の章のコマンドのほかにこれも読む。テキスト表示ではコマンドではない。",
    ),
    (
        "Between two strings (on x in `\"a\" x \"b\"`), `ci\"` takes what lies between them (x and the spaces around it) as the inside of quotes and changes it",
        "2 つの文字列の間（`\"a\" x \"b\"` の x の上）で `ci\"` を打つと、文字列の間（x と前後の空白）を引用符の内側として変える",
    ),
    ("Black hole (keeps nothing)", "何も覚えない"),
    (
        "Both start empty: before the first jump, `''` says the mark is not set and `Ctrl-O` does nothing",
        "どちらも空で始まる。最初に飛ぶまでは、`''` は印がないと知らせ、`Ctrl-O` は何もしない",
    ),
    ("Branch: {}", "ブランチ: {}"),
    (
        "Break the line; the new line keeps the indent",
        "改行する。新しい行は今の行の字下げを引き継ぐ",
    ),
    (
        "By default (`clipboard` empty), neither yanks nor deletes touch the OS clipboard (only with `\"+`, as in `\"+y`)",
        "既定（`clipboard` が空）では、コピーも削除も OS のクリップボードに触らない（`\"+y` のように `\"+` を付けたときだけ）",
    ),
    ("Cancel", "キャンセル"),
    (
        "Cannot change permissions: {}",
        "アクセス権を変えられません: {}",
    ),
    (
        "Cannot change the language: the file matches a sensitive definition",
        "このファイルは機微な定義に当たるので、言語は替えられません",
    ),
    ("Cannot compare with HEAD: {}", "HEAD と比べられません: {}"),
    (
        "Cannot compare: the tab has not been saved",
        "保存していないので比べられません",
    ),
    (
        "Cannot count columns: a character is not in {}",
        "桁を数えられない: {} にない字がある",
    ),
    (
        "Cannot count columns: {} is not in {}",
        "桁を数えられない: {} は {} にない",
    ),
    ("Cannot create {}: {}", "{} を作れません: {}"),
    ("Cannot delete the recording: {}", "記録を消せません: {}"),
    (
        "Cannot edit in the table: unclosed \" (fix it in the text view)",
        "閉じていない \" があるため表では編集できません（テキスト表示で直してください）",
    ),
    (
        "Cannot edit the field here: it has a control character",
        "この項目は入力欄で直せません: 制御文字があります",
    ),
    (
        "Cannot edit the field: a character crosses its edge",
        "項目を直せません: 項目の端をまたぐ字があります",
    ),
    (
        "Cannot edit the field: the line has a character that is not in {}",
        "項目を直せません: 行に {} にない字があります",
    ),
    (
        "Cannot edit the field: the line is too short",
        "項目を直せません: 行が項目の終わりまで届きません",
    ),
    (
        "Cannot edit: the tab is read-only",
        "読み取り専用のため編集できません",
    ),
    (
        "Cannot freeze: the columns up to here are wider than the table",
        "ここまでの列は表より広いため固定できません",
    ),
    (
        "Cannot install the zz command: something other than a link is at {}",
        "zz コマンドを入れられません: {} にリンクでないものがあります",
    ),
    (
        "Cannot install the zz command: {}",
        "zz コマンドを入れられません: {}",
    ),
    (
        "Cannot keep the damaged saved text of {} aside, so the tab is not opened: {}",
        "{} の残した本文が壊れていますが、退避できないのでタブを開きません: {}",
    ),
    ("Cannot locate the file", "ファイルの場所が分かりません"),
    (
        "Cannot locate the settings file (HOME is not set)",
        "設定ファイルの場所が分かりません（HOME がありません）",
    ),
    (
        "Cannot locate the settings folder (HOME is not set)",
        "設定フォルダの場所が分かりません（HOME がありません）",
    ),
    (
        "Cannot locate the state file (HOME is not set)",
        "状態ファイルの場所が分かりません（HOME がありません）",
    ),
    (
        "Cannot open a sensitive file (the reason is shown in the window)",
        "機微なファイルを開けません（わけはウインドウに出します）",
    ),
    ("Cannot open {}: {}", "{} を開けません: {}"),
    ("Cannot pass the input: {}", "入力を渡せません: {}"),
    ("Cannot read as {}", "{} として読めません"),
    (
        "Cannot read syntax {}: {}",
        "言語の定義 {} を読めません: {}",
    ),
    (
        "Cannot read the built-in theme {}: {}",
        "同梱のテーマ {} を読めません: {}",
    ),
    ("Cannot read the result: {}", "結果を読めません: {}"),
    (
        "Cannot read the saved text of {} now, so the tab is not opened (select it again to try again): {}",
        "{} の残した本文を今は読めないので、タブを開きません（もう 1 度選ぶと読み直します）: {}",
    ),
    ("Cannot read theme {}: {}", "テーマ {} を読めません: {}"),
    ("Cannot read {}: {}", "{} を読めません: {}"),
    (
        "Cannot record a scene in a diff tab",
        "差分のタブでは記録できません",
    ),
    (
        "Cannot record a scene in a table view switched by hand",
        "手で切り替えた表表示では記録できません",
    ),
    (
        "Cannot record a scene in the preview",
        "プレビューでは記録できません",
    ),
    (
        "Cannot record a scene in this tab",
        "このタブでは記録できません",
    ),
    (
        "Cannot record a scene while a sensitive tab is open",
        "機微なタブが開いている間は、場面を記録できません",
    ),
    (
        "Cannot record a scene: the text cannot be written in its encoding",
        "記録できません: 本文をその文字コードで書けません",
    ),
    (
        "Cannot reload the file changed elsewhere: {}",
        "ほかで書き換えられたファイルを読み直せません: {}",
    ),
    ("Cannot reopen: {}", "開き直せません: {}"),
    (
        "Cannot restore the previous session (kept as {}): {}",
        "前回のタブを戻せません（{} として残しました）: {}",
    ),
    (
        "Cannot restore the previous session: {}",
        "前回のタブを戻せません: {}",
    ),
    (
        "Cannot restore the tab for {}: {}",
        "{} のタブを戻せません: {}",
    ),
    (
        "Cannot restore the text of this untitled tab (the saved text is missing), so it is empty",
        "この無題のタブの本文を戻せません（残した本文がありません）。空で開きました",
    ),
    (
        "Cannot restore the text of this untitled tab (the saved text was damaged and is kept in {}), so it is empty",
        "この無題のタブの本文を戻せません（残した本文が壊れていたので {} に残しました）。空で開きました",
    ),
    (
        "Cannot restore the unsaved changes of {} (the saved text is damaged and is kept in {}), so the file on disk is opened",
        "{} の保存していない変更を戻せません（残した本文が壊れています。{} に残しました）。ディスクのファイルを開きました",
    ),
    (
        "Cannot restore the unsaved changes of {} (the saved text is missing), so the file on disk is opened",
        "{} の保存していない変更を戻せません（残した本文がありません）。ディスクのファイルを開きました",
    ),
    ("Cannot save the recording: {}", "記録を保存できません: {}"),
    (
        "Cannot save the session (open tabs and untitled tabs): {}",
        "セッション（開いているタブと無題のタブ）を保存できません: {}",
    ),
    (
        "Cannot save the usage counts: {}",
        "使用回数を保存できません: {}",
    ),
    ("Cannot save {}: {}", "{} を保存できません: {}"),
    (
        "Cannot save: the tab is read-only",
        "読み取り専用のため保存できません",
    ),
    ("Cannot save: {}", "保存できません: {}"),
    ("Cannot start {}: {}", "{} を起動できません: {}"),
    ("Cannot write {}: {}", "{} に書けません: {}"),
    (
        "Cells have no words or WORDs. Aliases keep the fingers going",
        "セルには単語も WORD もない。同じ動きにしておけば指が止まらない",
    ),
    ("Change (delete, then type)", "書き換える（消して入力する）"),
    (
        "Change the character under the cursor (the selection in Visual)",
        "カーソルの文字を書き換える（Visual では選択）",
    ),
    ("Change the selected lines", "選んだ行を書き換える"),
    (
        "Change the selected lines (a block: to the end of the line)",
        "選んだ行を書き換える（矩形なら行末まで）",
    ),
    (
        "Change the tab bar style (:tabstyle minimal, flexible or full)",
        "タブバーのスタイルを変える（:tabstyle minimal・flexible・full）",
    ),
    ("Change the whole line", "行全体を書き換える"),
    ("Change to the end of the line", "行末まで書き換える"),
    (
        "Changes nothing (the range is empty, so there is nothing to apply it to)",
        "何も変えない（範囲が空なので、当てるものがない）",
    ),
    ("Changes the next string (b)", "次の文字列（b）を変える"),
    ("Changes the selected lines", "選んだ行を書き直す"),
    (
        "Changing what lies outside the strings is of no use. Taking the next string is more natural",
        "文字列の外を変えても使い道がない。次の文字列を取るほうが自然",
    ),
    (
        "Characters type over the text; these keys bring back the original",
        "打った文字で上書きする。これらのキーで元の文字に戻す",
    ),
    ("Checking the git status", "git の状態を確かめています"),
    (
        "Checks the selected tab when the window gets the focus back or the command palette (also the `:` line) closes, and any other tab when you select it. A tab without unsaved changes is read again, keeping the cursor line and column, and the status bar says so. A tab with unsaved changes is not read: the status bar shows the notice of a blocked save, once for each change. There is no `:checktime` (`:e!` reads the file again)",
        "ウインドウにフォーカスが戻ったとき・コマンドパレット（`:` の行も）を閉じたときに選んでいるタブを、ほかのタブは選んだときに確かめる。保存していない変更がないタブは、カーソルの行と列を保って読み直し、ステータスバーで知らせる。保存していない変更があるタブは読み直さず、保存を止めたときと同じ知らせを、書き換えごとに 1 度だけ出す。`:checktime` はない（`:e!` で読み直す）",
    ),
    (
        "Choose a register for the next command",
        "次のコマンドのレジスタを選ぶ",
    ),
    ("Clear Filter", "絞り込みを解除"),
    ("Clear search highlight", "検索の色を消す"),
    ("Clipboard", "クリップボード"),
    ("Clipboard cleared", "クリップボードを空にしました"),
    ("Close", "閉じる"),
    ("Close \"{}\"?", "「{}」を閉じますか？"),
    ("Close Other Tabs", "ほかのタブを閉じる"),
    ("Close Tab", "タブを閉じる"),
    ("Close Tabs to the Right", "右のタブを閉じる"),
    ("Close all tabs", "すべてのタブを閉じる"),
    ("Close tab", "タブを閉じる"),
    ("Close tab without saving", "保存せずにタブを閉じる"),
    ("Close the Find Bar", "検索バーを閉じる"),
    (
        "Close the Record Field Input",
        "レコードの項目の入力欄を閉じる",
    ),
    ("Close the Sort Bar", "並べ替えバーを閉じる"),
    ("Close the Vim Command Line", "Vim のコマンドラインを閉じる"),
    (
        "Close the tab (the next key says how)",
        "タブを閉じる（閉じ方は次のキー）",
    ),
    (
        "Closed without writing: the file was deleted elsewhere",
        "書かずに閉じた: ファイルはほかで消されていた",
    ),
    (
        "Closes the tab without asking and without writing, but does not close a pinned tab (`:qa!` closes every tab that is not pinned)",
        "尋ねずに、書かずにタブを閉じる。ただしピン留めしたタブは閉じない（`:qa!` はピン留めしていないタブをすべて閉じる）",
    ),
    (
        "Closes the tabs that are not pinned. The app keeps running",
        "ピン留めしていないタブを閉じる。アプリは終わらない",
    ),
    (
        "Closes without asking and without writing, discarding the changes (`:qa!`: of every buffer)",
        "尋ねずに、書かずに閉じ、変更を捨てる（`:qa!` はすべてのバッファの変更）",
    ),
    ("Column given twice: {}", "同じ列を 2 度書いています: {}"),
    (
        "Column of the count (5| is column E, without a count column A)",
        "回数の列へ（5| は E 列、回数がなければ A 列）",
    ),
    ("Command", "コマンド"),
    ("Command Palette", "コマンドパレット"),
    ("Command Palette…", "コマンドパレット…"),
    ("Command line (: / ?)", "コマンドライン（: / ?）"),
    (
        "Comment or uncomment the lines",
        "行のコメントを付け外しする",
    ),
    ("Commit: {} (detached)", "コミット: {}（ブランチにいない）"),
    ("Compare", "比較"),
    ("Compare with HEAD", "HEAD と比べる"),
    ("Compare: Choose File", "比較: ファイルを選ぶ"),
    ("Compare: Clipboard", "比較: クリップボード"),
    (
        "Compare: Last Commit (HEAD)",
        "比較: 最後のコミット（HEAD）",
    ),
    ("Compare: Saved File", "比較: 保存されているファイル"),
    ("Compare: Tab \"{}\"", "比較: タブ「{}」"),
    ("Computing differences…", "差分を計算しています…"),
    ("Computing…", "計算中…"),
    ("Conflicted", "競合"),
    (
        "Convert tabs to spaces (:retab 2 also changes the width)",
        "タブを空白に直す（:retab 2 で幅も変える）",
    ),
    ("Copied path: {}", "パスをコピーしました: {}"),
    ("Copies the row", "行をコピーする"),
    ("Copy", "コピー"),
    ("Copy (yank)", "コピーする（ヤンク）"),
    ("Copy Path", "パスをコピー"),
    (
        "Copy and paste work with other apps as they are. Naming a register means you want to keep the clipboard",
        "ほかのアプリとのコピー・貼り付けがそのまま通じる。レジスタを名指しするのは、クリップボードを残したいとき",
    ),
    ("Copy lines", "行をコピー"),
    (
        "Copy lines (:t. below, :t0 to the top)",
        "行を写す（:t. で下に、:t0 で先頭）",
    ),
    (
        "Copy the row (a count copies more)",
        "行をコピーする（回数でその行数）",
    ),
    (
        "Copy the selected lines (a block: just the block)",
        "選んだ行をコピーする（矩形なら矩形だけ）",
    ),
    ("Copy the selected rows", "選んだ行をコピーする"),
    ("Copy the selection", "選んだ範囲をコピーする"),
    ("Copy to the end of the line", "行末までコピーする"),
    (
        "Copying the row is more common in a table. It does not match D (to the end of the row), knowingly",
        "表では行のコピーのほうがよく使う。D（行の終わりまで）とそろわないのは承知のうえ",
    ),
    ("Count", "回数"),
    (
        "Count for the next command (0 only after another digit)",
        "次のコマンドの回数（0 はほかの数字のあとだけ）",
    ),
    ("Count: {}", "個数: {}"),
    (
        "Count: {}  Sum: {}  Avg: {}",
        "個数: {}  合計: {}  平均: {}",
    ),
    (
        "Counted since {}, on this computer only. In each table the least used come first: 0 means not used once.",
        "{} から、このコンピュータの中だけで数えた回数。どの表も回数の少ないものが先で、0 は 1 度も使っていないもの。",
    ),
    (
        "Counts columns by characters (a full-width character or a tab is 1 column) and never splits a character (the same keys delete only b and ス, leaving `acde` and `テト`)",
        "列を文字の数で数え（全角もタブ文字も 1 列）、文字を割らない（同じキーで b と ス だけを消し、`acde` と `テト` になる）",
    ),
    ("Curly braces", "波括弧"),
    (
        "Cursors are not placed while a macro is recorded or played",
        "マクロの記録中・再生中は、カーソルを置きません",
    ),
    (
        "Cursors are placed, so gQ does nothing (Ctrl-L removes them)",
        "カーソルを置いてあるので、gQ は何もしません（Ctrl-L で消せます）",
    ),
    (
        "Cursors that meet always become one, and it does not make the change again if one of them moved with the main cursor (the same `0QwQdd` deletes one line). `r` leaves the cursor just after it (`ZZcd`). The change is made from the top cursor down (`2lQ0Qj2lde` leaves `q\"`), and a cursor left past the end of its line goes onto its last character",
        "寄ったカーソルはいつも 1 つにまとめ、その中に主のカーソルと一緒に動いたものがあれば、もう一度は変更しない（同じ `0QwQdd` は 1 行消す）。`r` は、すぐ後ろのカーソルを動かさない（`ZZcd`）。変更は上のカーソルから順に行い（`2lQ0Qj2lde` は `q\"` を残す）、行末より後ろに残ったカーソルは、行の最後の文字へ寄せる",
    ),
    ("Cut", "カット"),
    (
        "Cut cells from the cursor rightward (they are emptied)",
        "カーソルから右のセルを切り取る（セルは空になる）",
    ),
    (
        "Cut cells to the column of the count (not the rightmost one; they are emptied)",
        "回数の列までのセルを切り取る（右の端のセルは含まない。セルは空になる）",
    ),
    (
        "Cut the cell (it is emptied)",
        "セルを切り取る（セルは空になる）",
    ),
    (
        "Cut the selection (selected rows are removed, cells are emptied)",
        "選んだ範囲を切り取る（選んだ行は消え、セルは空になる）",
    ),
    (
        "Cut to the end of the row (the cells are emptied)",
        "行の終わりまで切り取る（セルは空になる）",
    ),
    ("Cycle Tab Bar Style", "タブバーのスタイルを切り替え"),
    (
        "Decided when the cursors were made, with no recorded reason",
        "置いたカーソルを作ったときに決まったもので、理由の記録はない",
    ),
    ("Decision", "決めたこと"),
    ("Delete", "消す"),
    (
        "Delete / change / copy, then a motion",
        "消す / 書き換える / コピーする（続けてモーション）",
    ),
    ("Delete Columns", "列を削除"),
    ("Delete Rows", "行を削除"),
    (
        "Delete lines (accepts a range)",
        "行を消す（範囲を付けられる）",
    ),
    ("Delete rows down to the last row", "最後の行までの行を消す"),
    ("Delete rows up to the first row", "最初の行までの行を消す"),
    ("Delete the Next Character", "後ろの文字を消す"),
    ("Delete the Previous Character", "前の文字を消す"),
    ("Delete the character", "カーソルの文字を消す"),
    (
        "Delete the character after the cursor; at the end of a line, join the next line",
        "カーソルの後ろの 1 文字を消す。行末なら次の行をつなぐ",
    ),
    (
        "Delete the character before the cursor",
        "カーソルの前の文字を消す",
    ),
    (
        "Delete the character under the cursor (the selection in Visual)",
        "カーソルの文字を消す（Visual では選択）",
    ),
    (
        "Delete the row (a count deletes more)",
        "行を消す（回数でその行数）",
    ),
    (
        "Delete the selected lines (a block: just the block)",
        "選んだ行を消す（矩形なら矩形だけ）",
    ),
    (
        "Delete the selected lines (a block: to the end of the line)",
        "選んだ行を消す（矩形なら行末まで）",
    ),
    (
        "Delete the word before the cursor / back to the start of the line",
        "カーソルの前の単語を消す / 行頭まで消す",
    ),
    ("Delete this row and the row above", "この行と上の行を消す"),
    ("Delete this row and the row below", "この行と下の行を消す"),
    ("Delete to the End of the Line", "行末まで消す"),
    ("Delete to the end of the line", "行末まで消す"),
    (
        "Deleted text (1 is the newest, - was within a line)",
        "消したもの（1 が新しい。- は行の中で消したもの）",
    ),
    (
        "Deletes once; only the typed text is repeated",
        "1 度だけ消す。繰り返すのは打った文字列だけ",
    ),
    (
        "Deleting a character of the line above from an empty line is a Vim quirk. Matching it gains nothing",
        "空の行から上の行の文字が消えるのは Vim の癖。合わせても得るものがない",
    ),
    (
        "Deleting rows is heavy in a table. To delete rows, select them with V and press d",
        "表で行を消すのは重い操作。行を消すなら V で選んで d",
    ),
    ("Descending", "降順"),
    (
        "Details of putting without typing that are rarely met. Matching them gains little",
        "打たずに貼るときの細部で、めったに出会わない。合わせても得が少ない",
    ),
    (
        "Diff: Changes Only / All Lines",
        "差分: 変更箇所だけ / 全行",
    ),
    (
        "Diff: Toggle Changes Only / All Lines",
        "差分: 変更箇所だけ / 全行を切り替え",
    ),
    (
        "Diff: Toggle Unified / Split",
        "差分: 上下 / 左右を切り替え",
    ),
    ("Diff: Unified / Split", "差分: 上下 / 左右"),
    (
        "Different from Neovim on purpose",
        "わざと Neovim と違えているもの",
    ),
    ("Discard changes and reload", "変更を捨てて読み直す"),
    ("Does", "すること"),
    (
        "Does not ask: `:w` stops without writing (`:wq` also keeps the tab open) and shows a message that names `:w!` (overwrite) and `:e!` (reload). `:wa` saves the other files and names the ones it skipped (`:wa!` overwrites them). `:wq` with no changes closes the tab without writing, as `:x` and `ZZ` do in both",
        "聞かない: `:w` は書かずに止め（`:wq` もタブを閉じない）、`:w!`（上書き）と `:e!`（読み直す）を挙げた知らせを出す。`:wa` はほかのファイルを保存し、飛ばしたファイルを挙げる（`:wa!` で上書き）。変更のない `:wq` は書かずにタブを閉じる（どちらでも `:x` `ZZ` と同じ）",
    ),
    ("Does nothing", "何もしない"),
    (
        "Does nothing (like `J` and `2J`)",
        "何もしない（`J` `2J` と同じ）",
    ),
    (
        "Does nothing (only the pair around the cursor or a later pair on the same line is taken)",
        "何もしない（取るのは、カーソルを囲む組か、同じ行の後ろの組だけ）",
    ),
    ("Down", "下へ"),
    ("Down one display row", "表示の 1 段下へ"),
    (
        "Down to the first non-blank character of the line",
        "下の行の、最初の空白でない文字へ",
    ),
    (
        "Drop a half-typed command and go back to Normal",
        "打ちかけのコマンドを捨てて Normal に戻る",
    ),
    (
        "Drop a half-typed command and the selection",
        "打ちかけのコマンドと選択をやめる",
    ),
    ("Drops the next key", "次のキーを捨てる"),
    (
        "Drops the next key and says macros cannot be played",
        "次のキーを捨て、マクロを再生できないと知らせる",
    ),
    (
        "Drops the next key and says macros cannot be recorded",
        "次のキーを捨て、マクロを記録できないと知らせる",
    ),
    (
        "E13: File exists (add ! to override)",
        "E13: もうあるファイル（! を付けると上書きする）",
    ),
    (
        "E486: Pattern not found (not shown while fields are masked)",
        "E486: パターンは見つかりません（項目を伏せている間は、検索語を出しません）",
    ),
    (
        "Each tab has its own jump list: `Ctrl-O` and `Ctrl-I` go only through places in the file of this tab and never switch tabs",
        "ジャンプリストはタブごとにある。`Ctrl-O` `Ctrl-I` はこのタブのファイルの中の位置だけをたどり、タブを切り替えない",
    ),
    ("Edit", "編集"),
    ("Edit Record Field", "レコードの項目を直す"),
    ("Edit the cell from its end", "セルを末尾から書き始める"),
    ("Edit the cell from its start", "セルを先頭から書き始める"),
    (
        "Edit the cell from its start / end",
        "セルを先頭 / 末尾から書き始める",
    ),
    (
        "Edit the cell with its content selected",
        "セルの中身を選んだ状態で書き始める",
    ),
    (
        "Editable (click to make read-only)",
        "編集できる（押すと読み取り専用にする）",
    ),
    (
        "Emacs-style keys of macOS text fields. On Linux, Ctrl is the shortcut modifier, so they are not bound",
        "macOS の入力欄にある Emacs 風のキー。Linux では Ctrl がショートカットの修飾キーなので、割り当てない",
    ),
    ("Empty the cells and edit", "セルを空にして書き始める"),
    (
        "Empty the selected cells (the register is kept)",
        "選んだセルを空にする（レジスタはそのまま）",
    ),
    (
        "Empty the selection and edit",
        "選んだ範囲を空にして書き始める",
    ),
    ("Encoding for saving", "保存する文字コード"),
    ("End of the screen line", "段の最後の文字"),
    (
        "Ends up unlike Neovim (the same keys delete d, leaving `ab c` on line 1). An original character on the line above may be lost. The same goes for a count (`3R`), which retypes these keys when leaving Replace mode",
        "Neovim と違う結果になる（同じキーで d を消し、1 行目は `ab c`）。前の行の元の文字が消えることがある。回数付き（`3R`）も同じ（置換モードを抜けるときにこれらのキーを打ち直す）",
    ),
    (
        "Enter in Insert mode (the line break and the kept indent) is what the editor component (an upstream library) does. Removing the blanks would mean rebuilding Enter in zz",
        "Insert の Enter（改行と字下げの引き継ぎ）は、エディタコンポーネント（上流のライブラリ）がしている。空白を消すには、Enter を zz で作り直すことになる",
    ),
    (
        "Enter in Insert mode before blanks removes the blanks after the cursor (Enter right after foo in `foo  bar`: the next line is `bar`)",
        "Insert で空白の前で Enter を打つと、カーソルの後ろの空白を消す（`foo  bar` の foo の直後で Enter を打つと、次の行は `bar`）",
    ),
    (
        "Esc closes this list. Any other key closes it and works as usual",
        "Esc で閉じる。ほかのキーを打つと、閉じてそのキーがそのまま効く",
    ),
    ("Esc: close", "Esc: 閉じる"),
    ("Every match of the last search", "直前の検索の一致すべて"),
    (
        "Every match of the word under the cursor",
        "カーソルの語の一致すべて",
    ),
    ("Ex commands", "Ex コマンド"),
    ("Ex commands in the table", "表の Ex コマンド"),
    (
        "Field edit cancelled: the text changed",
        "本文が変わったので、項目の入力をやめました",
    ),
    ("File", "ファイル"),
    (
        "Files changed elsewhere were not saved (:wa! to overwrite): {}",
        "ほかで書き換えられたファイルは保存していません（上書きするには :wa!）: {}",
    ),
    (
        "Files often disappear for a moment, as when you switch branches, and the tab still has everything",
        "ファイルは、ブランチを切り替えるときなどに少しの間なくなることがよくあり、タブには中身がすべて残っている",
    ),
    (
        "Filter (e.g. tokyo  B:osaka  C=abc  D>=100  -draft  /^h\\d/  a OR b)",
        "絞り込み（例: tokyo  B:osaka  C=abc  D>=100  -draft  /^h\\d/  a OR b）",
    ),
    ("Filter Bar", "絞り込みバー"),
    ("Filter by This Cell's Value", "このセルの値で絞り込み"),
    ("Filter…", "絞り込み…"),
    ("Find", "検索"),
    ("Find Bar", "検索バー"),
    ("Find Bar fields", "検索バーの入力欄"),
    ("Find Next", "次を検索"),
    ("Find Previous", "前を検索"),
    (
        "Find works in the text: press q to leave the preview",
        "検索はテキストで使う（q でプレビューを抜ける）",
    ),
    (
        "Find works in the text: use Toggle Markdown Preview to leave the preview",
        "検索はテキストで使う（「Markdown のプレビューを切り替え」でプレビューを抜ける）",
    ),
    ("First / last cell of the row", "行の最初 / 最後のセルへ"),
    ("First / last line", "最初 / 最後の行へ"),
    ("First / last row", "最初 / 最後の行へ"),
    ("First cell of the row", "行の最初のセルへ"),
    ("First key", "最初のキー"),
    (
        "First non-blank character of the screen line",
        "段の最初の空白でない文字",
    ),
    (
        "First row (with a count, that row)",
        "最初の行へ（回数でその行へ）",
    ),
    (
        "First tab (with a count, the tab of that number)",
        "最初のタブ（回数でその番号のタブ）",
    ),
    ("Flexible", "短く（flexible）"),
    ("Folder of the current file", "今のファイルのフォルダ"),
    ("Format the lines", "行を整形する"),
    (
        "Format the lines and keep the cursor",
        "行を整形し、カーソルを動かさない",
    ),
    (
        "Forward to a character on the line",
        "行の中の、次に打つ文字まで進む",
    ),
    (
        "Forward to just before a character on the line",
        "行の中の、次に打つ文字の手前まで進む",
    ),
    ("Freeze Columns up to Here", "ここまでの列を固定"),
    ("Full", "そのまま（full）"),
    (
        "Go back to an older place in the jump list",
        "ジャンプリストを古い位置へ戻る",
    ),
    (
        "Go forward to a newer place in the jump list",
        "ジャンプリストを新しい位置へ進む",
    ),
    ("Go to File", "ファイルへ移動"),
    ("Go to File…", "ファイルへ移動…"),
    (
        "Go to tab by number (:b 3). :b# goes back to the tab you came from",
        "番号のタブへ移る（:b 3）。:b# は前にいたタブへ戻る",
    ),
    (
        "Go to that line (:$ for the last line)",
        "その行へ移る（:$ で最後の行）",
    ),
    ("Go to the bottom", "末尾へ"),
    (
        "Go to the cell (the letters may be lowercase: :goto b11)",
        "そのセルへ移る（英字は小文字でもよい: :goto b11）",
    ),
    (
        "Go to the cell: the column letters shown above the table and the row number on the left. Uppercase letters only",
        "そのセルへ移る: 表の上に出す列の英字と、左の行番号で指す。英字は大文字だけ",
    ),
    ("Go to the first line", "最初の行へ"),
    (
        "Go to the last line (with a count, that line)",
        "最後の行へ（回数があればその行へ）",
    ),
    ("Go to the other end of the selection", "選択の反対の端へ"),
    ("Go to the top", "先頭へ"),
    ("Half a screen down / up", "半画面下 / 上へスクロールする"),
    (
        "Handy for code, as the selection follows its structure. The Vim keys of zz would need to read the structure of the code, which they do not now",
        "コードの組み立てに沿って選べるので、コードには便利。zz の Vim のキーがコードの組み立てを読めるようにする必要があり、今は読めない",
    ),
    (
        "Handy for links in notes. It needs rules for what counts as a link, since it starts another app",
        "メモの中のリンクに便利。ほかのアプリを起動するので、何をリンクとみなすかの決まりが要る",
    ),
    ("Help", "ヘルプ"),
    (
        "Highlight is always on and cannot be turned off (no `:set hls` or `:set nohls`; `:noh` hides it until the next search, as in Neovim). Only the visible part is painted",
        "強調はいつも入っていて切れない（`:set hls` `:set nohls` はない。`:noh` は Neovim と同じく次の検索まで隠す）。塗るのは見えている所だけ",
    ),
    (
        "Highlights every match of the search (`hlsearch` is on by default). `:noh` hides it until the next search, and `:set nohls` turns it off",
        "検索に合う所をすべて強調する（`hlsearch` は既定で入っている）。`:noh` で次の検索まで隠し、`:set nohls` で切る",
    ),
    (
        "Holds the full path of the file (it changes when the file is saved under another name)",
        "ファイルの絶対パスを持つ（名前を付けて保存したら変わる）",
    ),
    (
        "If you quit now, a file being saved may be left incomplete.",
        "今終了すると、保存しているファイルが書きかけのまま残ることがあります。",
    ),
    (
        "Ignore case in search (noic to match case)",
        "検索で大文字小文字を区別しない（noic で区別）",
    ),
    ("Ignored", "無視"),
    (
        "In Insert mode, `Ctrl-K` and two characters type a special character (a digraph: `Ctrl-K` `e:` types ë, `Ctrl-K` `Co` types ©; over 1,300 pairs)",
        "Insert で `Ctrl-K` と 2 文字を打つと、特別な文字を打てる（ダイグラフ。`Ctrl-K` `e:` で ë、`Ctrl-K` `Co` で ©。組は 1,300 を超える）",
    ),
    (
        "In Insert mode, `Ctrl-N` and `Ctrl-P` complete the word being typed from the words in the open files, with a list of candidates to choose from",
        "Insert で `Ctrl-N` `Ctrl-P` を打つと、打ちかけの語を、開いているファイルの中の語から補う。候補の一覧から選べる",
    ),
    (
        "In Insert mode, `Ctrl-O .` repeats the change made before this Insert session",
        "Insert で `Ctrl-O .` を打つと、この Insert に入る前の変更を繰り返す",
    ),
    (
        "In Insert mode, `Ctrl-R Ctrl-O .` and `Ctrl-R Ctrl-P .` type the last insert again and stay in Insert mode before its last character (after `ixy<Esc>` on c of `abc d`, `A<C-r><C-o>.z<Esc>` makes it `abxyc dxzy`)",
        "Insert モードの `Ctrl-R Ctrl-O .` `Ctrl-R Ctrl-P .` は、最後の入力を打ち直し、Insert モードのまま、その最後の文字の前にいる（`abc d` の c で `ixy<Esc>` のあと、`A<C-r><C-o>.z<Esc>` は `abxyc dxzy` にする）",
    ),
    (
        "In Insert mode, `^ Ctrl-D` deletes all the indent of the line and gives it back on the next line (for a label in code)",
        "Insert モードの `^ Ctrl-D` は、行の字下げをすべて消し、次の行で字下げを戻す（コードのラベルのため）",
    ),
    (
        "In Markdown, `o` on a list item opens the next item as Enter at the end of the line does (`ob` on `1. a` makes `2. b`), and `O` opens an item with the same marker and number above (the numbers below stay). `3o` opens three items. On an item with nothing after the marker, they open a line with the indent only. Turned off with `vim.open_list_items = false`",
        "Markdown では、リストの項目の上の `o` は行末で打つ Enter と同じく次の項目を開き（`1. a` の上の `ob` は `2. b`）、`O` は同じ印と番号の項目を上に開く（下の番号は変えない）。`3o` は 3 つの項目を開く。印のあとに何もない項目の上では、印を入れずに字下げだけの行を開く。`vim.open_list_items = false` で切れる",
    ),
    ("In Neovim", "Neovim では"),
    (
        "In Neovim it sleeps for the count in seconds, which is of no use while editing. zz uses it to jump to a place on the screen",
        "Neovim では数の秒だけ待つ（sleep）が、編集では使い道がない。zz では画面の中の所へ跳ぶのに使う",
    ),
    (
        "In Normal and Visual, Ctrl-H is Backspace (h), Ctrl-J and Ctrl-N are j, Ctrl-P is k and Ctrl-M is Enter (+); in Insert and Replace, Ctrl-H is Backspace, Ctrl-J and Ctrl-M are Enter and Ctrl-I is Tab; on the Vim command line (: / ?), Ctrl-J and Ctrl-M are Enter too (as in Neovim). In the text, these keys give way to a shortcut on the same key: on Linux, Ctrl-H (replace, in every mode) and Ctrl-P (go to file) stay shortcuts.",
        "Normal と Visual では、Ctrl-H は Backspace（h）、Ctrl-J と Ctrl-N は j、Ctrl-P は k、Ctrl-M は Enter（+）。Insert と Replace では、Ctrl-H は Backspace、Ctrl-J と Ctrl-M は Enter、Ctrl-I は Tab。Vim のコマンドライン（: / ?）でも、Ctrl-J と Ctrl-M は Enter（Neovim と同じ）。文書の中でも、同じキーにショートカットがあればそちらが先に取る: Linux の Ctrl-H（置換。どのモードでも）と Ctrl-P（ファイルの検索）はショートカットのまま。",
    ),
    (
        "In Normal mode, `Ctrl-W` and a key split the window, and move between and resize the split windows (`Ctrl-W s`, `Ctrl-W v`, `Ctrl-W w`)",
        "Normal で `Ctrl-W` に続けてキーを打つと、ウィンドウを分け、分けたウィンドウの間を移り、大きさを変える（`Ctrl-W s` `Ctrl-W v` `Ctrl-W w`）",
    ),
    (
        "In Replace mode (`R`), `Ctrl-O` runs one Normal command and comes back to Replace mode",
        "Replace モード（`R`）の `Ctrl-O` は、Normal のコマンドを 1 つ実行して Replace モードへ戻る",
    ),
    (
        "In Replace mode (`R`), erasing right after `Ctrl-W` or `Ctrl-U` goes back to the line above, or erasing back to a line with only blanks with `Ctrl-W` or `Ctrl-U` (or with Backspace after them), may turn original characters into spaces (on the space after d of `ab cd ef`: `R<CR><C-w><BS><Esc>` turns d into a space, leaving `ab c` and a space on line 1)",
        "Replace モード（`R`）で `Ctrl-W` か `Ctrl-U` で前の行へ戻った直後に消すか、`Ctrl-W` か `Ctrl-U`（そのあとの Backspace も）で空白だけの行へ戻ると、元の文字が空白になることがある（`ab cd ef` の d の後ろの空白の上で `R<CR><C-w><BS><Esc>` は d を空白にし、1 行目は `ab c` と空白 1 つ）",
    ),
    (
        "In Replace mode (`R`), text committed by a Japanese input method types over the characters after the cursor, one by one",
        "Replace モード（`R`）で日本語の入力メソッドが確定した文字は、カーソルの後ろの文字を 1 文字ずつ上書きする",
    ),
    (
        "In Visual mode and after an operator, `an` selects the syntax node around the selection and `in` the node inside it; in Visual mode, `]n` `[n` select the next or previous node. They need a parser for the file type (a default of Neovim only)",
        "Visual とオペレータのあとで、`an` は選択を囲む構文のまとまり（ノード）を、`in` はその内側のノードを選ぶ。Visual の `]n` `[n` は次・前のノードを選ぶ。ファイルの種類の構文解析器が要る（Neovim だけの既定）",
    ),
    (
        "In Visual mode, `*` and `#` typed right after `f` and its character search the selection from before `f` moved (and nothing when `f` fails)",
        "Visual で `f` と文字のすぐあとに `*` `#` を打つと、`f` で動く前の選択を探す（`f` が失敗すると探さない）",
    ),
    (
        "In Visual mode, `gt` and `gT` end Visual mode when they go to another tab page. When the tab page stays the same (only one tab page, `1gt` on the first one, a count past the last one), Visual mode goes on",
        "Visual モードの `gt` `gT` は、ほかのタブページへ移るときに Visual モードを終える。タブページが変わらないとき（タブページが 1 つだけ・1 つ目で `1gt`・最後のタブページより大きい回数）は、Visual モードのまま",
    ),
    (
        "In Visual mode, a quote object again grows the selection: `vi\"` then `i\"` takes the quotes too, and `va\"` then `a\"` adds the next string (on a of `\"ab\" \"cd\"`, `va\"a\"` selects both strings)",
        "Visual で引用符のテキストオブジェクトをもう一度打つと、選択を広げる: `vi\"` に続く `i\"` は引用符も含め、`va\"` に続く `a\"` は次の文字列まで足す（`\"ab\" \"cd\"` の a の上で `va\"a\"` は 2 つの文字列を選ぶ）",
    ),
    (
        "In a Markdown list, the next item is what you open a line for. It follows the same rules as Enter in Insert mode, so `o` and Enter give the same marker",
        "Markdown のリストで行を開くのは、次の項目を書くため。Insert モードの Enter と同じ決まりなので、`o` と Enter で同じ印になる",
    ),
    (
        "In a block, swaps the left and right corners (otherwise the same as o)",
        "矩形では左右の角を入れ替える（ほかは o と同じ）",
    ),
    (
        "In a counted Replace mode (`3R`), Enter right after the indent and two Backspaces (taking back the automatic indent and the line break) undo each other, also when the count repeats them (on the first non-blank of `  abc`: `3R<CR><BS><BS><Esc>` leaves `  abc`)",
        "回数付きの置換モード（`3R`）で、字下げのすぐ後ろの Enter と 2 つの Backspace（自動の字下げと改行を取り消す）は、回数の分を打ち直しても打ち消し合う（`  abc` の最初の空白でない文字で `3R<CR><BS><BS><Esc>` は `  abc` のまま）",
    ),
    (
        "In the preview (Toggle Markdown Preview, :set preview) nothing is typed, so these keys read on with or without Vim. <Leader> and the key after it run app commands there as in the text. Keys opens in the preview.",
        "プレビュー（「Markdown のプレビューを切り替え」・:set preview）では文字を打たないので、Vim を使うときも使わないときも、これらのキーで読み進める。<Leader> とそのあとのキーは、テキストと同じくアプリのコマンドを呼ぶ。キーの台帳はプレビューで開く。",
    ),
    ("In zz", "zz では"),
    ("Indent", "字下げする"),
    (
        "Indent / outdent the line by the indent width; 0 Ctrl-D deletes the typed 0 and all the indent",
        "行を字下げの幅だけ字下げする / 戻す。0 Ctrl-D は打った 0 と字下げをすべて消す",
    ),
    ("Indent width (>> <<)", "字下げの幅（>> <<）"),
    ("Insert", "Insert"),
    (
        "Insert / delete by the indent width (smarttab)",
        "字下げの幅で入れる / 消す（smarttab）",
    ),
    ("Insert Column Left", "左に列を挿入"),
    ("Insert Column Right", "右に列を挿入"),
    ("Insert Row Above", "上に行を挿入"),
    ("Insert Row Below", "下に行を挿入"),
    (
        "Insert a file (:r !date for command output)",
        "ファイルを読み込む（:r !date でコマンドの出力）",
    ),
    (
        "Insert a register as typed (Ctrl-R a); Ctrl-R Ctrl-O puts it as is, Ctrl-R Ctrl-P fixes its indent",
        "レジスタを打ったように入れる（Ctrl-R a）。Ctrl-R Ctrl-O はそのまま貼り、Ctrl-R Ctrl-P は字下げを合わせて貼る",
    ),
    ("Insert after the cursor", "カーソルの後ろから入力する"),
    ("Insert at the end of the line", "行末から入力する"),
    (
        "Insert at the first non-blank character",
        "最初の空白でない文字から入力する",
    ),
    (
        "Insert at the very start of the line",
        "行頭（字下げの前）から入力する",
    ),
    (
        "Insert before / after the cursor",
        "カーソルの前 / 後ろから入力する",
    ),
    ("Insert before the cursor", "カーソルの前から入力する"),
    (
        "Insert on every line at the left / right edge; swap the left and right corners; extend to the line ends",
        "左端 / 右端からすべての行に入力する。左右の角を入れ替える。行末まで広げる",
    ),
    (
        "Insert the character above the cursor (at the same column of the line above)",
        "カーソルの上の文字を入れる（上の行の同じ列の文字）",
    ),
    (
        "Insert where you last stopped typing",
        "最後に入力を終えた所から入力する",
    ),
    (
        "Inserts it without typing over (the characters after it stay). With several cursors, only the main cursor gets it",
        "上書きせずに差し込む（後ろの文字は残る）。カーソルが複数あっても、入るのは主のカーソルだけ",
    ),
    (
        "Inserts the same text that was typed (the same `j0l.` puts 4 spaces)",
        "打ったときと同じ文字を入れる（同じ `j0l.` は空白 4 つ）",
    ),
    (
        "Inserts the same text that went in, with the indent it got the first time (the same `gg.` indents it by 2 spaces)",
        "入った文字を、最初に入った字下げのまま入れる（同じ `gg.` は空白 2 つで字下げする）",
    ),
    ("Inside a text object", "テキストオブジェクトの内側"),
    ("Install Shell Command", "シェルコマンドを入れる"),
    (
        "Installed the zz command: {}",
        "zz コマンドを入れました: {}",
    ),
    ("Invalid regular expression", "不正な正規表現"),
    ("Invalid regular expression: /{}/", "不正な正規表現: /{}/"),
    (
        "Invalid regular expression: {}\n{}",
        "正規表現が正しくありません: {}\n{}",
    ),
    ("Invalid value for {}", "{} の値が不正です"),
    (
        "It needs indent rules for each language, which zz does not have. Without them, `=` could only copy the indent of the line above, which is of no use. `>` and `<` shift lines by hand",
        "言語ごとの字下げの決まりが要るが、zz にはない。決まりがなければ `=` は前の行の字下げを写すことしかできず、役に立たない。字下げは `>` `<` で手で変える",
    ),
    // いちばん長い行がとても長いファイルを開く前に尋ねる文（直すなら `HugeLine::detail` と一緒に）
    (
        "Its longest line is {} MB. Opening it, moving in it and typing will be slow.",
        "いちばん長い行が {} MB あります。開くのも、カーソルを動かすのも、打つのも遅くなります。",
    ),
    (
        "Its longest line is {} MB. Opening it, moving in it and typing will be slow. To avoid this, format it beforehand, for example: jq . in.json > out.json",
        "いちばん長い行が {} MB あります。開くのも、カーソルを動かすのも、打つのも遅くなります。避けるには、先に整形してください（例: jq . 元.json > 新.json）",
    ),
    (
        "Japanese has no clear word breaks, so searching inside longer words reaches what you look for. Taking only ASCII word characters for boundaries also finds an English word right before Japanese (zz in zzは), and makes letters such as é end a word",
        "日本語は語の切れ目がはっきりしないので、長い語の中まで探すほうが探しものに届く。語の境目を ASCII の語の文字だけで決めるので、日本語のすぐ前の英語の語も見つかり（zzは の中の zz）、é などの英字では語が切れる",
    ),
    (
        "Japanese puts no space between sentences",
        "日本語は文の間に空白を置かない",
    ),
    ("Join lines", "行をつなぐ"),
    (
        "Join lines with a space (the selected lines in Visual)",
        "空白 1 つで行をつなぐ（Visual では選んだ行）",
    ),
    ("Join lines without a space", "空白を入れずに行をつなぐ"),
    ("Jump back to where you were", "飛ぶ前の位置へ戻る"),
    (
        "Jump backward (the next key says to what)",
        "前へ飛ぶ（どこへかは次のキー）",
    ),
    (
        "Jump forward (the next key says to what)",
        "次へ飛ぶ（どこへかは次のキー）",
    ),
    ("Jump to a mark", "印へ飛ぶ"),
    ("Jump to a mark (after ' or `)", "印へ飛ぶ（' か ` のあと）"),
    (
        "Jump to a place on the screen: type its first characters, then its label",
        "画面の中の所へ跳ぶ（その所の頭の文字を打ち、出たラベルを打つ）",
    ),
    (
        "Jump to the exact position of a mark",
        "印の位置そのものへ飛ぶ",
    ),
    ("Jump to the line of a mark", "印の行へ飛ぶ"),
    (
        "Keeps 3 lines above and below the cursor, as with `scrolloff=3`: moving the cursor scrolls to show 3 lines past it, and at the end of the text `G` shows 3 empty rows below the last line (Neovim does not scroll past the last line). `H` and `L` go to the 4th line from the top and bottom (to the first or last line of the text when it is in view), `zt` shows 3 lines above the cursor line and `zb` 3 below, and with `Ctrl-E` and `Ctrl-Y` the cursor stays 3 lines inside the edges",
        "`scrolloff=3` のように、カーソルの上下に 3 行を残す: カーソルを動かすとその先の 3 行が見えるまでスクロールし、テキストの終わりでは `G` で最後の行の下に空の行を 3 つ見せる（Neovim は最後の行より下へはスクロールしない）。`H` `L` は上・下から 4 行目へ行き（テキストの最初・最後の行が見えていれば、その行へ）、`zt` はカーソルの上に 3 行、`zb` は下に 3 行を見せ、`Ctrl-E` `Ctrl-Y` でもカーソルは端から 3 行内側にとどまる",
    ),
    (
        "Keeps macros apart from registers (`\"ap` does not put a macro, and text in a register does not become one)",
        "マクロをレジスタと分けて持つ（`\"ap` でマクロは貼れず、レジスタの文字もマクロにならない）",
    ),
    (
        "Keeps the blanks after the cursor (the next line is 2 spaces and `bar`), except on Markdown list items",
        "カーソルの後ろの空白を残す（次の行は空白 2 つと `bar`）。Markdown の箇条書きの行は別",
    ),
    (
        "Keeps the selection and its text, reports E353 (E29 for `\".`) and fails (stopping a macro). With `\"_` it does nothing",
        "選択とその文字列を残し、E353（`\".` なら E29）を知らせて失敗する（マクロは止まる）。`\"_` なら何もしない",
    ),
    ("Key", "キー"),
    ("Key Guide", "キーガイド"),
    ("Key style", "キー"),
    ("Keys", "キーの一覧"),
    ("Keys after `<Leader>`", "`<Leader>` のあとのキー"),
    (
        "Keys are written as the app reads them (cmd = Command, alt = Option on macOS). The view toggles share one family: ctrl-cmd on macOS, ctrl-alt on Linux. Commands without keys are in the command palette.",
        "キーはアプリが読む書き方のまま（macOS の cmd は Command、alt は Option）。表示の切り替えは同じ組み合わせにそろえている: macOS は ctrl-cmd、Linux は ctrl-alt。キーのないコマンドはコマンドパレットから使う。",
    ),
    (
        "Keys outside the Vim table: {}",
        "Vim の割り当ての表の外のキー: {}",
    ),
    ("Keys outside the table", "割り当ての表の外のキー"),
    ("Language", "言語"),
    ("Language: {}", "言語: {}"),
    // 大きいテキストを開いたとき（直すなら `TurnedOff::message` と一緒に）
    (
        "Large text: invisibles and syntax highlighting are off. To turn on: \"Toggle Invisibles\", \"Toggle Syntax Highlighting\" in the command palette",
        "大きいテキストなので、不可視文字・色付けを切りました。入れるにはコマンドパレットの「不可視文字を切り替え」「色付けを切り替え」",
    ),
    (
        "Large text: invisibles and syntax highlighting are off. To turn on: :set list, :set syntax",
        "大きいテキストなので、不可視文字・色付けを切りました。入れるには :set list 、:set syntax",
    ),
    (
        "Large text: invisibles are off. To turn on: \"Toggle Invisibles\" in the command palette",
        "大きいテキストなので、不可視文字を切りました。入れるにはコマンドパレットの「不可視文字を切り替え」",
    ),
    (
        "Large text: invisibles are off. To turn on: :set list",
        "大きいテキストなので、不可視文字を切りました。入れるには :set list",
    ),
    (
        "Large text: soft wrap and invisibles are off. To turn on: \"Toggle Soft Wrap\", \"Toggle Invisibles\" in the command palette",
        "大きいテキストなので、折り返し・不可視文字を切りました。入れるにはコマンドパレットの「折り返しを切り替え」「不可視文字を切り替え」",
    ),
    (
        "Large text: soft wrap and invisibles are off. To turn on: :set wrap, :set list",
        "大きいテキストなので、折り返し・不可視文字を切りました。入れるには :set wrap 、:set list",
    ),
    (
        "Large text: soft wrap and syntax highlighting are off. To turn on: \"Toggle Soft Wrap\", \"Toggle Syntax Highlighting\" in the command palette",
        "大きいテキストなので、折り返し・色付けを切りました。入れるにはコマンドパレットの「折り返しを切り替え」「色付けを切り替え」",
    ),
    (
        "Large text: soft wrap and syntax highlighting are off. To turn on: :set wrap, :set syntax",
        "大きいテキストなので、折り返し・色付けを切りました。入れるには :set wrap 、:set syntax",
    ),
    (
        "Large text: soft wrap is off. To turn on: \"Toggle Soft Wrap\" in the command palette",
        "大きいテキストなので、折り返しを切りました。入れるにはコマンドパレットの「折り返しを切り替え」",
    ),
    (
        "Large text: soft wrap is off. To turn on: :set wrap",
        "大きいテキストなので、折り返しを切りました。入れるには :set wrap",
    ),
    (
        "Large text: soft wrap, invisibles and syntax highlighting are off. To turn on: \"Toggle Soft Wrap\", \"Toggle Invisibles\", \"Toggle Syntax Highlighting\" in the command palette",
        "大きいテキストなので、折り返し・不可視文字・色付けを切りました。入れるにはコマンドパレットの「折り返しを切り替え」「不可視文字を切り替え」「色付けを切り替え」",
    ),
    (
        "Large text: soft wrap, invisibles and syntax highlighting are off. To turn on: :set wrap, :set list, :set syntax",
        "大きいテキストなので、折り返し・不可視文字・色付けを切りました。入れるには :set wrap 、:set list 、:set syntax",
    ),
    (
        "Large text: syntax highlighting is off. To turn on: \"Toggle Syntax Highlighting\" in the command palette",
        "大きいテキストなので、色付けを切りました。入れるにはコマンドパレットの「色付けを切り替え」",
    ),
    (
        "Large text: syntax highlighting is off. To turn on: :set syntax",
        "大きいテキストなので、色付けを切りました。入れるには :set syntax",
    ),
    (
        "Large text: wrapping lines may take a while",
        "大きいテキストなので、折り返しに時間がかかります",
    ),
    ("Largest First", "大きい順"),
    ("Last cell of the row", "行の最後のセルへ"),
    ("Last commit: {} {}", "最後のコミット: {} {}"),
    (
        "Last non-blank character of the line",
        "行の最後の空白でない文字へ",
    ),
    (
        "Last row (with a count, that row)",
        "最後の行へ（回数でその行へ）",
    ),
    (
        "Last tab (with a count, the tab of that number)",
        "最後のタブ（回数でその番号のタブ）",
    ),
    ("Last yank", "最後にヤンクしたもの"),
    ("Left", "左へ"),
    ("Left / down / up / right", "左 / 下 / 上 / 右へ"),
    (
        "Left out for now to keep things simple. `:!` with a range does the same (`:1,5!sort`)",
        "今はシンプルさのために入れない。範囲を付けた `:!` で同じことができる（`:1,5!sort`）",
    ),
    (
        "Like `d`, a change with nothing to delete leaves the registers alone (`p` still puts what you copied before)",
        "`d` と同じく、消すものがない変更はレジスタに触らない（`p` は前にコピーしたものを貼る）",
    ),
    (
        "Line (il: without the blanks at the ends, al: all lines)",
        "行（il は前後の空白を除いた中身、al は全部の行）",
    ),
    (
        "Line comments cover code. Block comments can be added (wrap and unwrap each line)",
        "コードは行のコメントで足りる。囲むコメントは足せる（行ごとに囲み、外す）",
    ),
    ("Line ending for saving", "保存する改行コード"),
    (
        "Line too long to read as a record",
        "行が長すぎて、レコードとして読めない",
    ),
    (
        "Line width for gq and gw (0 means 79)",
        "gq と gw で整形する幅（0 なら 79）",
    ),
    ("Lines that are not {} long: {}", "長さが {} でない行: {}"),
    (
        "Lines with characters that are not in {}: {}",
        "{} にない字のある行: {}",
    ),
    ("Linux", "Linux"),
    (
        "List marks (m sets, ' jumps)",
        "印の一覧（m で付け、' で移る）",
    ),
    ("Lists", "一覧"),
    ("Loading", "読み込み中"),
    ("Logging is not available", "ログを書けない環境です"),
    // 長い行のあるテキストを開いたとき（直すなら `DocumentNotice::message` と一緒に）
    (
        "Long lines: soft wrap is off. To wrap: \"Toggle Soft Wrap\" in the command palette",
        "長い行があるので、折り返しを切りました。折り返すにはコマンドパレットの「折り返しを切り替え」",
    ),
    (
        "Long lines: soft wrap is off. To wrap: :set wrap",
        "長い行があるので、折り返しを切りました。折り返すには :set wrap",
    ),
    ("Longest First", "長い順"),
    (
        "Looked up per place (Ctrl-R does nothing in Visual)",
        "場所ごとに引く（Visual の Ctrl-R は何もしない）",
    ),
    (
        "Looks like a quirk of Neovim: when `g^` moves, Neovim also keeps the column it moved to",
        "Neovim の癖とみている: `g^` で動いたときは、Neovim も動いた先の列を保つ",
    ),
    (
        "Losing what you copied when nothing was deleted is a loss. One rule then covers d and c: nothing deleted, registers unchanged",
        "何も消していないのにコピーしたものを失うのは損。d と c を「消さなければレジスタは変わらない」の 1 つの規則にできる",
    ),
    (
        "Macros cannot be played in the table",
        "表ではマクロを再生できません",
    ),
    (
        "Macros cannot be recorded in the table",
        "表ではマクロを記録できません",
    ),
    ("Make Executable", "実行できるようにする"),
    ("Make Non-Executable", "実行できないようにする"),
    ("Make lowercase", "小文字にする"),
    (
        "Make the operator work by characters (a characterwise motion switches inclusive / exclusive)",
        "オペレータを文字単位で当てる（文字単位のモーションなら、包含と排他を入れ替える）",
    ),
    (
        "Make the operator work by lines",
        "オペレータを行単位で当てる",
    ),
    (
        "Make the operator work on a block",
        "オペレータを矩形に当てる",
    ),
    ("Make uppercase", "大文字にする"),
    (
        "Makes the change at the other cursors all the same (the same keys make `Bc`). A cursor placed where the main cursor is moves with it",
        "それでも、ほかのカーソルで変更を行う（同じキーで `Bc` になる）。主のカーソルの所に置いたカーソルは、主のカーソルと一緒に動く",
    ),
    (
        "Many matches in a large file must not freeze the screen",
        "大きなファイルの大量の一致で画面を止めない",
    ),
    ("Markdown preview", "Markdown のプレビュー"),
    (
        "Marks (`ma`), the place before a jump (`''`), the places in the jump list (`Ctrl-O`) and the selection that `gv` selects again move with lines added or deleted above them, so they keep pointing at the same text. `gc` forgets `''` when it is on a line that `gc` comments or uncomments",
        "印（`ma`）と、飛ぶ前の位置（`''`）、ジャンプリストの位置（`Ctrl-O`）、`gv` で選び直す選択は、上で行を足したり消したりするとそれに合わせて動き、同じ文字を指し続ける。`gc` でコメントにした・外した行にある `''` は消える",
    ),
    (
        "Marks are kept for each tab. They need a place shared by all tabs and a path to open a file and move to a position in it",
        "印はタブごとに持っている。すべてのタブで共有する置き場所と、ファイルを開いてその位置へ動く道が要る",
    ),
    (
        "Mask sensitive record fields (nomask to show them)",
        "レコードの伏せる項目を伏せる（nomask で見せる）",
    ),
    (
        "Masked field: character not shown",
        "伏せる項目なので、文字は出しません",
    ),
    ("Masked fields shown", "伏せる項目を表示中"),
    (
        "Masks the sensitive fields of fixed-width records in the tab (on when a tab opens)",
        "このタブの固定長のレコードの伏せる項目を伏せる（タブを開いたときは伏せている）",
    ),
    ("Match case", "大文字小文字を区別"),
    ("Menu", "メニュー"),
    (
        "Middle of the line (with a count, that percentage of its width)",
        "行の真ん中（回数があれば、幅のその割合の所）",
    ),
    ("Minimal", "もっと短く（minimal）"),
    (
        "Modal editing, for people who use Vim",
        "モードで操作する。Vim を使っている人に",
    ),
    ("Mode", "モード"),
    ("Modified", "変更あり"),
    ("More commands follow", "続くキーでコマンドを選ぶ"),
    ("Move", "移動"),
    ("Move Down", "下へ"),
    ("Move Left", "左へ"),
    ("Move Right", "右へ"),
    ("Move Up", "上へ"),
    (
        "Move by WORD, or to the end of a word",
        "WORD 単位で動く・単語の終わりへ動く",
    ),
    (
        "Move by the screen rows of zz (zz wraps at word breaks, so rows break in other places than in Neovim)",
        "zz の画面の行で動く（zz は語の切れ目で折り返すので、行の切れる所が Neovim と違う）",
    ),
    (
        "Move lines (:m0 to the top, :m$ to the end)",
        "行を移す（:m0 で先頭、:m$ で最後）",
    ),
    (
        "Move one cell (with Vim, a count repeats)",
        "1 セル動く（Vim なら回数分）",
    ),
    (
        "Move the cursor to the next placed cursor",
        "次の置いたカーソルへ移る",
    ),
    (
        "Move the cursor to the previous placed cursor",
        "前の置いたカーソルへ移る",
    ),
    (
        "Moves right (when Space is not `<Leader>`)",
        "右へ動く（Space が `<Leader>` でないとき）",
    ),
    (
        "Moving the cursor when nothing happened is a Vim quirk. Matching it gains nothing",
        "何も起きないのにカーソルが動くのは Vim の癖。まねても得がない",
    ),
    ("Name", "名前"),
    ("Named register", "名前付きのレジスタ"),
    (
        "Names a cell as a spreadsheet does. Lowercase is left to the Vim commands (:b2 goes to tab 2, :t1 copies a line), so only uppercase names a cell",
        "表計算ソフトと同じ名前でセルを指す。小文字は Vim のコマンドに残す（:b2 は 2 番目のタブへ、:t1 は行を写す）ので、セルを指すのは大文字だけ",
    ),
    (
        "Names in the file that this zz does not list (counted by another version of zz, with another `<Leader>`, or renamed since). They stay in the file.",
        "ファイルにあって、この zz の一覧にない名前（ほかの版の zz か、ほかの `<Leader>` で数えたものか、あとで名前が変わったもの）。ファイルには残す。",
    ),
    ("Names not in the lists", "一覧にない名前"),
    (
        "Natural word breaks for Japanese",
        "日本語として自然な語の切れ目",
    ),
    ("Neovim", "Neovim"),
    (
        "Neovim also jumps to the cursors removed last when none are placed, and works after an operator (d]C). Rarely used, so zz only moves between the placed cursors",
        "Neovim は、置いていないときは最後に消したカーソルへ跳び、オペレータのあとでも効く（d]C）。めったに使わないので、zz は置いたカーソルの間を移るだけ",
    ),
    (
        "Neovim also treats O as o outside blocks. Swapping only the left and right is rarely needed",
        "Neovim も矩形のほかでは O を o と同じに扱う。左右だけを入れ替えたいことはめったにない",
    ),
    (
        "Neovim cancels the operator and does nothing. Rarely typed, so zz keeps redoing as Ctrl-R alone does",
        "Neovim はオペレータごと捨てて何もしない。めったに打たないので、zz は Ctrl-R だけのときと同じくやり直す",
    ),
    (
        "Neovim expands its `*` mapping while `f` reads its character. A quirk of its mappings",
        "Neovim は `f` が文字を読むときに `*` の割り当てを展開する。割り当ての癖",
    ),
    (
        "Neovim moves between changes only in diff mode. zz moves between the changes marked beside the line numbers (against the git HEAD, or the saved file when the file is not in HEAD) in any tab",
        "Neovim は差分モードのときだけ変更の間を動く。zz はどのタブでも、行番号の横に印を付けた変更（git の HEAD との違い。HEAD に無いファイルは保存済みのファイルとの違い）の間を動く",
    ),
    (
        "Neovim sets them differently for each command (`yw`, `dw`, `cw`, `p`, `>>`), so operators, puts and Insert mode each need their own handling",
        "Neovim はコマンドごとに置く位置が違う（`yw` `dw` `cw` `p` `>>`）ので、オペレータ・貼り付け・Insert のそれぞれに処理が要る",
    ),
    (
        "Neovim takes any motion after zq (zqw places a cursor at every word) and also has Visual zq. zz takes only the searches n, N, gn, * and #, which place a cursor at every match, and the cursor stays where it is; Visual Q places one on each line",
        "Neovim は zq のあとにどのモーションも受け（zqw はすべての語に置く）、Visual の zq もある。zz が受けるのは一致すべてに置く検索の n・N・gn・*・# だけで、カーソルは動かない。行ごとに置くのは Visual の Q",
    ),
    (
        "Neovim uses Ctrl-click, which is a right click on macOS. zz uses Alt-click as VS Code does",
        "Neovim は Ctrl-クリックで、macOS では右クリックになる。zz は VS Code と同じく Alt-クリック",
    ),
    (
        "Neovim's :goto goes to a byte of the buffer. zz reads it only in the table view, as a cell",
        "Neovim の :goto はバッファの何バイト目かへ移る。zz は表表示でだけ、セルとして読む",
    ),
    (
        "Neovim: same = the key does the same as in Neovim. Partly differs = the same key, but zz differs in a detail (written in the chapter \"{}\"). Differs and zz only come with the reason.",
        "Neovim の欄: 「同じ」は Neovim と同じキーで同じことをする。「一部違う」はキーとすることは同じだが、細かい所が違う（「{}」の章に書いた）。「違う」と「zz 独自」には理由を添える。",
    ),
    (
        "Never silently change a distant line you may not see",
        "見えていないかもしれない遠くの行を、黙って変えない",
    ),
    ("New File", "新しいファイル"),
    ("New Tab", "新しいタブ"),
    ("New tab", "新しいタブ"),
    ("Newest First", "新しい順"),
    ("Next / previous cell", "次 / 前のセルへ"),
    ("Next / previous match", "次 / 前の一致へ"),
    ("Next Change", "次の変更へ"),
    ("Next Field of the Find Bar", "検索バーの次の欄へ"),
    ("Next Item in the List", "一覧の次の項目へ"),
    ("Next Tab", "次のタブ"),
    (
        "Next cell (on to the next row)",
        "次のセルへ（行の終わりからは次の行へ）",
    ),
    ("Next change", "次の変更へ"),
    ("Next search match", "次の一致へ"),
    ("Next tab", "次のタブ"),
    (
        "Next tab (a count moves that many tabs)",
        "次のタブ（回数でその数だけ進む）",
    ),
    ("Next word / back a word", "次の単語へ / 単語の先頭へ戻る"),
    ("No Header Row", "見出しの行なし"),
    (
        "No built-in way to jump to a place on the screen with a couple of keys. Plugins that add one also work after an operator (`d` and the jump deletes up to the place)",
        "画面の中の所へ数打で跳ぶ仕組みは、組み込みにはない。それを足すプラグインは、オペレータのあとでも効く（`d` のあとに跳ぶと、その所まで消す）",
    ),
    (
        "No change on the cursor line",
        "カーソルの行に変更はありません",
    ),
    ("No closed tab to reopen", "開き直すタブがありません"),
    ("No differences", "違いはありません"),
    ("No field here", "ここに項目はありません"),
    (
        "No masked fields in this file",
        "このファイルに、伏せる項目はありません",
    ),
    ("No newline at the end", "最後に改行がありません"),
    ("No other occurrences", "ほかに同じ文字列はありません"),
    (
        "No such cell: {} (the last cell is {})",
        "そのセルはありません: {}（いちばん右下のセルは {}）",
    ),
    ("No such column: {}", "その列はありません: {}"),
    (
        "No text on the clipboard",
        "クリップボードに文字がありません",
    ),
    ("No.", "番号"),
    ("Normal", "Normal"),
    ("Normal / Visual", "Normal / Visual"),
    (
        "Not a fixed-width records tab",
        "固定長のレコードのタブではありません",
    ),
    (
        "Not a problem when you set a mark and soon jump back. Moving them with edits needs a way to fix up the marks on every change",
        "印を付けてすぐ戻る使い方なら困らない。編集に合わせて動かすには、変更のたびに印を直す仕組みが要る",
    ),
    ("Not accepted", "受け付けない"),
    (
        "Not accepted (the digit drops the pending keys)",
        "受け付けない（数字で打ちかけを捨てる）",
    ),
    (
        "Not closed: the text changed while saving",
        "閉じませんでした: 保存している間に本文が変わりました",
    ),
    ("Not counted", "数えていないもの"),
    ("Not found", "見つかりません"),
    ("Not in zz", "zz にないもの"),
    (
        "Not kept in the session, recent files, or logs",
        "セッション・最近開いたファイル・ログに残しません",
    ),
    ("Not recording a scene", "記録していません"),
    (
        "Not saved: the text changed while asking",
        "尋ねている間に本文が変わったので、保存していません",
    ),
    (
        "Not two strokes like VS Code's Cmd-K Shift-Enter: every zz shortcut is one stroke, so no key waits for a next one",
        "VS Code の Cmd-K Shift-Enter のような 2 打鍵にはしない。zz のショートカットはどれも 1 打鍵で、次のキーを待つキーを作らない",
    ),
    ("Not valid TOML: {}", "TOML として読めません: {}"),
    (
        "Not wrapping (click to wrap at the window width)",
        "折り返さない（押すとウインドウの幅で折り返す）",
    ),
    (
        "Now `i\"` again keeps the selection, and `a\"` again moves to the next string. zz pairs quotes in its own way (see the `ci\"` row), so growing needs rules of its own",
        "今は、もう一度の `i\"` は選択をそのままにし、もう一度の `a\"` は次の文字列へ移る。zz は引用符の組を独自に決める（`ci\"` の行）ので、広げ方にも独自の決まりが要る",
    ),
    (
        "Numbered registers keep the last deletes of lines, newest first; \"- keeps the last delete within a line",
        "番号のレジスタは行を消したものを新しい順に覚える。\"- は行の中で最後に消したもの",
    ),
    (
        "Numbers shift when rows are added. When pointing to a row, give the key as well.",
        "番号は行を足すとずれる。指すときはキーも添える。",
    ),
    ("OS clipboard", "OS のクリップボード"),
    ("Oldest First", "古い順"),
    (
        "On Linux the editor binds only Ctrl-Y to redo in text fields. Ctrl-Shift-Z redoes there too, as it does in the text",
        "Linux ではエディタが入力欄のやり直すに Ctrl-Y しか割り当てない。文書の中と同じく、入力欄でも Ctrl-Shift-Z でやり直す",
    ),
    (
        "On Linux with Vim on, Vim takes these Ctrl keys in the text before the shortcuts: Ctrl-R V A X D U F B E Y ^ O I L in Normal and Visual, Ctrl-W U O R T D Y in Insert. Ctrl-6 is read as Ctrl-^. So Ctrl-F (find), Ctrl-O (open file), Ctrl-D, Ctrl-E, Ctrl-6 (tab 6) and, in Insert, Ctrl-W (close tab), Ctrl-T (new tab) and Ctrl-Y (redo; Ctrl-Shift-z works in the text too) work as shortcuts only elsewhere (the find bar and Open File are also in the command palette). In Normal and Visual, Ctrl-A adds to a number as in Neovim (Select All is in the right-click menu); in Insert it still selects all.",
        "Linux で Vim を入れていると、文書の中では Vim が次の Ctrl のキーをショートカットより先に取る: Normal と Visual の Ctrl-R V A X D U F B E Y ^ O I L、Insert の Ctrl-W U O R T D Y。Ctrl-6 は Ctrl-^ として読む。そのため Ctrl-F（検索）、Ctrl-O（ファイルを開く）、Ctrl-D、Ctrl-E、Ctrl-6（6 番目のタブ）と、Insert の Ctrl-W（タブを閉じる）・Ctrl-T（新しいタブ）・Ctrl-Y（やり直す。文書の中では Ctrl-Shift-z も効く）は、文書の外でだけショートカットとして効く（検索バーと「ファイルを開く」はコマンドパレットにもある）。Normal と Visual の Ctrl-A は Neovim と同じく数を足す（「すべて選択」は右クリックのメニューから）。Insert の Ctrl-A はすべて選択のまま。",
    ),
    (
        "On Linux, Ctrl-X / C / V are Vim keys, so the old Insert-key shortcuts take their place",
        "Linux では Ctrl-X / C / V が Vim のキーなので、昔からある Insert キーのショートカットを代わりにする",
    ),
    (
        "On a Markdown list item: Enter continues the item (on an empty item, moves it one level out, or ends the list at the top level); Tab / Shift-Tab move the item one level in / out",
        "Markdown のリストの項目では: Enter で項目を続ける（印だけの項目なら 1 段浅くし、いちばん外側なら項目を終える）。Tab / Shift-Tab で項目を 1 段深く / 浅くする",
    ),
    (
        "On a wrapped line, move by screen rows. Lines wrap where they reach the window width (`linebreak` is off by default, so even in the middle of a word)",
        "折り返した行で、画面の行ごとに動く。行はウィンドウの幅に届いた所で折り返す（`linebreak` は既定で切れているので、語の途中でも）",
    ),
    (
        "One rule is easier to follow: a failed motion does nothing",
        "「失敗したモーションは何もしない」の 1 つの規則のほうが分かりやすい",
    ),
    (
        "Only ASCII word characters count for boundaries, and there is no `iskeyword`. `*` on caf also stops in café, and a word with other characters is found even inside a longer one (`*` on café also stops in cafés, and `*` on 日本 in 日本語)",
        "語の境目に数えるのは ASCII の語の文字だけで、`iskeyword` はない。caf の上の `*` は café の中でも止まり、ほかの文字を含む語は長い語の中でも見つかる（café の上の `*` は cafés の中でも、日本 の上の `*` は 日本語 の中でも止まる）",
    ),
    (
        "Only CSV / TSV can be shown as a table",
        "表で表示できるのは CSV / TSV だけです",
    ),
    (
        "Only Markdown files can be previewed",
        "プレビューできるのは Markdown のファイルだけ",
    ),
    (
        "Only `Ctrl-I` goes forward. Tab in Normal mode does nothing",
        "進むのは `Ctrl-I` だけ。Normal モードの Tab は何もしない",
    ),
    (
        "Only available in the table view",
        "表表示のときだけ使えます",
    ),
    (
        "Only bracket pairs (`()` `[]` `{}`), as the built-in `%` of Neovim",
        "括弧の組（`()` `[]` `{}`）だけ。Neovim の組み込みの `%` と同じ",
    ),
    (
        "Only changes to the text make undo steps: `u` undoes the change before, and a step in Replace mode starts where the text first changes (the same keys go back to d, where x was typed). A change that changes nothing still drops the steps to redo, as in Neovim",
        "テキストを変えたものだけが元に戻す段になる: `u` はその前の変更を戻し、置換モードの段はテキストを初めて変えた所から始まる（同じキーは、x を打った d へ戻る）。何も変えない変更でも、Neovim と同じくやり直せる段は捨てる",
    ),
    (
        "Only line comments (`//`, `#`, `--`). In Markdown, HTML, XML, CSS, JSON and plain text, `gc` tells so and does nothing",
        "行のコメント（`//` `#` `--`）だけ。Markdown・HTML・XML・CSS・JSON・プレーンテキストでは、`gc` はそう知らせて何もしない",
    ),
    (
        "Only moves to the start of the line (an operator is dropped)",
        "行頭へ動くだけ（オペレータは捨てる）",
    ),
    (
        "Only one of \"grammar\", \"table\", \"rules\" and \"records\" can be used",
        "\"grammar\" \"table\" \"rules\" \"records\" は、どれか 1 つだけ書けます",
    ),
    (
        "Only typed by mistake. Matching it gains nothing",
        "打ち間違えでしか打たない。まねても得がない",
    ),
    (
        "Only when the language is Markdown. Neovim does not continue lists (its formatoptions have no r or o)",
        "言語が Markdown のときだけ。Neovim はリストを続けない（formatoptions に r も o もない）",
    ),
    ("Open", "開く"),
    ("Open \"{}\"?", "「{}」を開きますか？"),
    ("Open Diff Here", "ここの差分を開く"),
    ("Open File", "ファイルを開く"),
    ("Open Keys", "キーの一覧を開く"),
    ("Open Log", "ログを開く"),
    ("Open Menu", "メニューを開く"),
    ("Open Recent", "最近使ったファイル"),
    ("Open Settings File", "設定ファイルを開く"),
    ("Open Syntax Folder", "言語の定義のフォルダを開く"),
    ("Open Themes Folder", "テーマのフォルダを開く"),
    (
        "Open a file (:e ~/memo.txt)",
        "ファイルを開く（:e ~/memo.txt）",
    ),
    ("Open a line above and insert", "上に行を開いて入力する"),
    (
        "Open a line below / above and insert",
        "下 / 上に行を開いて入力する",
    ),
    ("Open a line below and insert", "下に行を開いて入力する"),
    ("Open the Find Bar", "検索バーを開く"),
    (
        "Opened read-only: the file is tracked by git",
        "git で管理されているファイルなので、読み取り専用で開きました",
    ),
    (
        "Opens the list of zz keys (which key does what, and how it differs from Neovim) instead of the Vim help",
        "Vim のヘルプの代わりに、zz のキーの一覧（どのキーが何をするか、Neovim とどう違うか）を開く",
    ),
    (
        "Opens the search for tabs and files instead of printing a list (pick one to go there)",
        "一覧を出す代わりに、タブとファイルの検索を開く（選ぶとそこへ移る）",
    ),
    ("Open…", "開く…"),
    ("Other Vim keys", "ほかの Vim のキー"),
    ("Other keys", "ほかのキー"),
    (
        "Other keys are left to the editor component",
        "ほかのキーはエディタコンポーネントに任せる",
    ),
    ("Outdent", "字下げを戻す"),
    (
        "Pads the other lines to the widest line of the block, the line of spaces included (line 3 becomes `efgh h`, and `0P` makes `c  abc`, `   d`, `gh efgh`). The cursor may also end up in another place than in Neovim",
        "ほかの行を、空白の行も含めた矩形のいちばん広い行まで埋める（3 行目は `efgh h`。`0P` は `c  abc` `   d` `gh efgh`）。カーソルの行き先も Neovim と違うことがある",
    ),
    (
        "Palette items made from values (languages, encodings, line endings and so on), the menus of the status bar, the command bar, the ≡ button, the × and + buttons of the tab bar, and the corner mark of a pinned tab",
        "値から作るパレットの項目（言語・文字コード・改行コードなど）、ステータスバーのメニュー、コマンドバー、≡ ボタン、タブバーの × と + のボタン、ピン留めしたタブの隅の印",
    ),
    ("Paragraph", "段落"),
    ("Parentheses", "丸括弧"),
    ("Partial highlights", "印は途中まで"),
    ("Paste", "ペースト"),
    ("Paste after / before", "後ろ / 前に貼る"),
    (
        "Paste after the cursor (rows go below)",
        "カーソルの後ろに貼る（行は下に）",
    ),
    (
        "Paste before the cursor (rows go above)",
        "カーソルの前に貼る（行は上に）",
    ),
    ("Paste over the selection", "選んだ範囲に貼る"),
    (
        "Path not shown for a text over 1 MiB",
        "1 MiB を超えるテキストでは経路を出しません",
    ),
    (
        "Patterns use the Rust regex syntax (as in the find bar), not the Vim one",
        "パターンは Vim の書き方でなく、Rust の regex の書き方（検索バーと同じ）",
    ),
    (
        "Permissions set to {} ({})",
        "アクセス権を {} にしました（{}）",
    ),
    ("Permissions: {}  {}", "アクセス権: {}  {}"),
    ("Pin", "ピン留め"),
    (
        "Place a cursor at every match of the search typed next: n N gn (the last search), * # (the word under the cursor)",
        "続けて打つ検索の一致すべてにカーソルを置く: n N gn（直前の検索）、* #（カーソルの語）",
    ),
    (
        "Place a cursor at the cursor, or remove the one there (1Q only places, 2Q only removes). A change made at the cursor is made at each placed cursor too",
        "カーソルの所にカーソルを置く。置いてあれば外す（1Q は置くだけ、2Q は外すだけ）。カーソルでした変更は、置いたカーソルのそれぞれでも起きる",
    ),
    (
        "Place a cursor on each selected line, at the cursor's column",
        "選んだ各行の、カーソルの列にカーソルを置く",
    ),
    (
        "Place a cursor where you click, or remove the one there (Option-click on macOS). The cursor stays where it is",
        "クリックした所にカーソルを置く。もう置いてあれば外す（macOS は Option-クリック）。主のカーソルは動かない",
    ),
    (
        "Place again the cursors removed last, and go back to where the cursor was then",
        "最後に消したカーソルを置き直し、そのときのカーソルの所へ戻る",
    ),
    (
        "Place cursors at every match (after zq)",
        "一致すべてにカーソルを置く（zq のあと）",
    ),
    ("Plain Text", "プレーンテキスト"),
    ("Play a macro", "マクロを再生する"),
    ("Play a macro (after @)", "マクロを再生する（@ のあと）"),
    (
        "Play a macro (in Visual Line, once on each selected line)",
        "マクロを再生する（Visual Line では選んだ行ごとに 1 回）",
    ),
    (
        "Play the last macro again",
        "最後のマクロをもう一度再生する",
    ),
    ("Previous Change", "前の変更へ"),
    ("Previous Field of the Find Bar", "検索バーの前の欄へ"),
    ("Previous Item in the List", "一覧の前の項目へ"),
    ("Previous Tab", "前のタブ"),
    (
        "Previous cell (back to the previous row)",
        "前のセルへ（行の始めからは前の行へ）",
    ),
    ("Previous change", "前の変更へ"),
    ("Previous search match", "前の一致へ"),
    ("Previous tab", "前のタブ"),
    (
        "Previous tab (a count moves that many tabs)",
        "前のタブ（回数でその数だけ戻る）",
    ),
    (
        "Put after the cursor (over the selection in Visual)",
        "カーソルの後ろに貼る（Visual では選択と置き換える）",
    ),
    (
        "Put after the cursor and move past it (over the selection in Visual)",
        "カーソルの後ろに貼り、貼ったものの後ろへ動く（Visual では選択と置き換える）",
    ),
    (
        "Put before the cursor (over the selection in Visual)",
        "カーソルの前に貼る（Visual では選択と置き換える）",
    ),
    (
        "Put before the cursor and move past it (over the selection in Visual)",
        "カーソルの前に貼り、貼ったものの後ろへ動く（Visual では選択と置き換える）",
    ),
    ("Quit", "終了する"),
    ("Quit zz", "zz を終了"),
    ("Quoted string", "引用符の中"),
    (
        "Rarely met. Gives the same result unless the text has no line or only one empty line",
        "めったに出会わない。テキストに行がないか、空の行が 1 つだけのときのほかは同じ結果になる",
    ),
    (
        "Rarely met. To go on, zz would have to bring its copy of the undo history up to the text after every key of the outer macro. Stopping never changes the wrong place",
        "めったにない。続けるには、外のマクロのキーごとに、zz が持つ元に戻す履歴の写しをテキストに追いつかせる必要がある。やめれば違う所を変えることはない",
    ),
    (
        "Rarely needed: `gg` goes to the top of the file",
        "使うことはまれ。ファイルの先頭へは `gg` で行ける",
    ),
    (
        "Rarely typed, and Neovim follows no clear rule here either. Matching it gains nothing",
        "めったに打たず、Neovim の動きにもはっきりした規則がない。まねても得がない",
    ),
    (
        "Rarely typed. Replace mode records `.` key by key, so coming back to it needs its own work (Insert mode has `Ctrl-O`)",
        "めったに打たない。Replace モードは `.` のためにキーを 1 つずつ記録しているので、戻ってくる処理を別に作る必要がある（Insert の `Ctrl-O` は入っている）",
    ),
    (
        "Rarely typed. `0 Ctrl-D` deletes all the indent",
        "めったに打たない。`0 Ctrl-D` で字下げをすべて消せる",
    ),
    (
        "Rarely typed. zz repeats the text that went in, not the keys",
        "めったに打たない。zz はキーではなく、入った文字列を繰り返す",
    ),
    (
        "Rarely typed: the keys take back what they typed, so the count has nothing to repeat. Matching it gains nothing",
        "めったに打たない。打ったものを取り消すキーなので、回数で繰り返すものがない。まねても得がない",
    ),
    ("Rarely used", "めったに使わない"),
    (
        "Rarely used, and matching it means keeping the block width in the register apart from its text. zz only makes sure it does not crash or break characters",
        "めったに使わず、まねるにはレジスタに文字列とは別に矩形の幅を持たせることになる。落ちないことと文字を壊さないことだけを守る",
    ),
    (
        "Rarely used. zz plays a macro or `.` back within the key that starts it, so there is no moment before the playback to compare with",
        "めったに使わない。zz はマクロと `.` を、それを始めたキーの中で再生し終えるので、再生の前と比べる時がない",
    ),
    (
        "Read-only (click to make editable)",
        "読み取り専用（押すと編集できるようにする）",
    ),
    (
        "Read-only registers: the last insert (\".p types it again), command line, search pattern and file name",
        "読むだけのレジスタ: 最後に入力したもの（\".p で入力し直す）・コマンドライン・検索のパターン・ファイルの名前",
    ),
    (
        "Read-only tabs were not saved: {}",
        "読み取り専用のタブは保存していません: {}",
    ),
    (
        "Read-only: last insert, command line, file name, search",
        "読むだけ: 最後の入力・コマンドライン・ファイルの名前・検索",
    ),
    ("Record a Scene", "場面を記録する"),
    ("Record a macro", "マクロを記録する"),
    ("Record a macro (after q)", "マクロを記録する（q のあと）"),
    (
        "Record a macro (again to stop recording)",
        "マクロを記録する（もう一度で記録をやめる）",
    ),
    ("Record field input", "レコードの項目の入力欄"),
    (
        "Record length in bytes ({})",
        "レコードの長さ（{} でのバイト数）",
    ),
    ("Record length in characters", "レコードの長さ（文字数）"),
    ("Recorded {} steps: {}", "{} 個の手順を記録しました: {}"),
    ("Recording @{}", "記録中 @{}"),
    (
        "Recording discarded because a sensitive tab was opened",
        "機微なタブが開いたので、記録を捨てました",
    ),
    (
        "Recording input. Everything you type until you stop is kept in a file",
        "入力を記録しています。止めるまでに打ったものは全部ファイルに残ります",
    ),
    (
        "Recording stopped at the limit ({} minutes or {} inputs). Recorded {} steps: {}",
        "上限（{} 分か入力 {} 個）に達したので記録を止めました。{} 個の手順を記録しました: {}",
    ),
    ("Redo", "やり直す"),
    ("Registers (after \")", "レジスタ（\" のあと）"),
    ("Regular expression", "正規表現"),
    ("Reload File", "ファイルを読み直す"),
    (
        "Reloaded: the file was changed elsewhere",
        "ほかで書き換えられたので、読み直しました",
    ),
    (
        "Remove the placed cursors and hide the search highlight",
        "置いたカーソルを消し、検索の強調も消す",
    ),
    ("Reopen", "開き直す"),
    ("Reopen Closed Tab", "閉じたタブを開き直す"),
    ("Reopen with Encoding", "指定して開き直す"),
    (
        "Reopen with Encoding: {}",
        "文字コードを指定して開き直す: {}",
    ),
    ("Reopen with {}?", "{} で開き直しますか？"),
    ("Reopened with {}", "{} で開き直しました"),
    ("Repeat the last Ex command", "直前の Ex コマンドを繰り返す"),
    ("Repeat the last change", "直前の変更を繰り返す"),
    (
        "Repeat the last character find",
        "直前の文字の検索を繰り返す",
    ),
    (
        "Repeat the last character find, the other way",
        "直前の文字の検索を、逆向きに繰り返す",
    ),
    (
        "Repeat the last replace (&& keeps the flags)",
        "前の置換を繰り返す（&& でフラグも）",
    ),
    (
        "Repeat the last replace on this line",
        "直前の置換をこの行に繰り返す",
    ),
    (
        "Repeats the text typed before `Ctrl-O` (zz records the typed text when `Ctrl-O` ends it, as with Esc)",
        "`Ctrl-O` の前に打った文字を繰り返す（zz は Esc のときと同じく、`Ctrl-O` で打った文字を記録する）",
    ),
    (
        "Repeats with `i` only what was typed after the last move, as Vim does (the same keys give `xzyabzc`). Undo steps and `\".` are cut at the move as in Neovim",
        "Vim と同じく、最後に動いたあとに打った分だけを `i` で繰り返す（同じキーは `xzyabzc`）。元に戻す段と `\".` は、Neovim と同じく動いた所で切る",
    ),
    ("Replace", "置換"),
    (
        "Replace (:s/old/new/g, :%s for the whole file)",
        "置換（:s/前/後/g、全体は :%s）",
    ),
    ("Replace All", "すべて置換"),
    (
        "Replace in the whole file (:%s/old/new/g)",
        "ファイル全体で置換（:%s/前/後/g）",
    ),
    (
        "Replace the character with the next one typed (every selected one in Visual)",
        "カーソルの文字を、次に打つ文字にする（Visual では選んだ文字すべて）",
    ),
    ("Repository: {}", "リポジトリ: {}"),
    ("Reselect the last selection", "直前の選択を選び直す"),
    ("Reveal in File Manager", "ファイルマネージャで表示"),
    (
        "Reveal in File Manager (Finder)",
        "ファイルマネージャ（Finder）で表示",
    ),
    ("Reveal in Finder", "Finder で表示"),
    ("Revert This Change", "この変更を戻す"),
    ("Rewrite the cell", "セルを書き直す"),
    ("Right", "右へ"),
    (
        "Right after `o` the unused indent goes away; in a counted insert they are put once; a block is as wide as its longest line; several lines go into a block change once",
        "`o` の直後は使わなかった字下げが消える。回数付きの入力でも 1 回だけ貼る。矩形の幅はいちばん長い行の幅。矩形の `c` の中では何行かを 1 回だけ入れる",
    ),
    (
        "Right after a file is opened, `''` and the jump list hold the start of line 1, so before any jump `''` and `Ctrl-O` go there",
        "ファイルを開いた直後から、`''` とジャンプリストは 1 行目の頭を覚えていて、飛ぶ前でも `''` と `Ctrl-O` でそこへ行く",
    ),
    ("Run / cancel", "実行する / やめる"),
    (
        "Run a command (with a range, filters the lines through it)",
        "コマンドを実行（範囲を付けると行を通して置き換え）",
    ),
    (
        "Run a command on matching lines (:g/word/d, :g/word/s/a/b/)",
        "一致する行ごとにコマンドを実行（:g/語/d、:g/語/s/a/b/）",
    ),
    (
        "Run a command on non-matching lines (:v/word/d)",
        "一致しない行ごとにコマンドを実行（:v/語/d）",
    ),
    ("Run an app command", "アプリのコマンドを呼ぶ"),
    (
        "Run an app command (the next key says which)",
        "アプリのコマンドを呼ぶ（どれかは次のキー）",
    ),
    (
        "Run one Normal command, then back to Insert",
        "Normal のコマンドを 1 つ打って Insert に戻る",
    ),
    ("Running: {}", "実行中: {}"),
    ("Same as Ctrl-F and Ctrl-B", "Ctrl-F Ctrl-B と同じ"),
    ("Same as above", "同上"),
    ("Same as h", "h と同じ"),
    (
        "Same as h j k l and + (after g too)",
        "h j k l・+ と同じ（g のあとも）",
    ),
    (
        "Same as o (goes to the opposite corner)",
        "o と同じ（反対の角へ）",
    ),
    ("Save", "保存"),
    (
        "Save (Overwrite Other Changes)",
        "保存（ほかの変更を上書き）",
    ),
    ("Save Anyway", "保存する"),
    ("Save As", "名前を付けて保存"),
    ("Save As…", "名前を付けて保存…"),
    ("Save all tabs", "すべてのタブを保存"),
    ("Save and close all tabs", "すべて保存して閉じる"),
    ("Save and close tab", "保存してタブを閉じる"),
    (
        "Save as (:sav ~/memo.txt)",
        "名前を付けて保存（:sav ~/memo.txt）",
    ),
    (
        "Save if changed and close tab",
        "変更があれば保存してタブを閉じる",
    ),
    ("Save with Encoding: {}", "保存する文字コード: {}"),
    ("Save with Line Ending: {}", "保存する改行コード: {}"),
    (
        "Save without matching the record layout?",
        "レコードの形に合わないまま保存しますか？",
    ),
    ("Saved {}", "{} を保存しました"),
    (
        "Saved {} ({} characters written in the standard code)",
        "{} を保存しました（{} 字を標準の符号で書きました）",
    ),
    ("Saving", "保存中"),
    ("Saving is not finished", "保存がまだ終わっていません"),
    (
        "Says nothing and keeps the tab as it is (saving creates the file again. `:x` and `ZZ` with no changes close the tab without creating it, and say so)",
        "何も言わず、タブはそのまま（保存すればファイルを作り直す。変更のない `:x` `ZZ` は、作り直さずにタブを閉じ、そのことを知らせる）",
    ),
    ("Scroll Tabs Left", "左のタブを見る"),
    ("Scroll Tabs Right", "右のタブを見る"),
    ("Scroll down / up a line", "1 行下 / 上へ"),
    ("Scroll down / up a screen", "1 画面下 / 上へ"),
    ("Scroll down / up half a screen", "半画面下 / 上へ"),
    ("Scroll down a screen", "1 画面下へスクロールする"),
    ("Scroll down half a screen", "半画面下へスクロールする"),
    (
        "Scroll the cursor line (the next key says where)",
        "カーソルの行が見える位置を変える（どこへかは次のキー）",
    ),
    (
        "Scroll the cursor line to the bottom",
        "カーソルの行を画面の下へ",
    ),
    (
        "Scroll the cursor line to the center",
        "カーソルの行を画面の真ん中へ",
    ),
    (
        "Scroll the cursor line to the top",
        "カーソルの行を画面の上へ",
    ),
    (
        "Scroll the view down a line",
        "表示を 1 行下へスクロールする",
    ),
    ("Scroll the view up a line", "表示を 1 行上へスクロールする"),
    ("Scroll up / down a screen", "1 画面上 / 下へスクロールする"),
    ("Scroll up a screen", "1 画面上へスクロールする"),
    ("Scroll up half a screen", "半画面上へスクロールする"),
    ("Search Everywhere", "すべてを検索"),
    (
        "Search and substitute patterns use the Vim regex syntax (groups are `\\(` `\\)`, word boundaries `\\<` `\\>`, and `\\c` ignores case)",
        "検索と置換のパターンは Vim の正規表現の書き方（まとまりは `\\(` `\\)`、語の境目は `\\<` `\\>`、`\\c` で大文字・小文字を区別しない）",
    ),
    ("Search backward", "前へ検索する"),
    (
        "Search backward for the selected text",
        "選んだ文字列を前へ検索する",
    ),
    (
        "Search backward for the word under the cursor",
        "カーソルの単語を前へ検索する",
    ),
    (
        "Search backward for the word under the cursor, also inside longer words",
        "カーソルの単語を、長い単語の一部も含めて前へ検索する",
    ),
    ("Search commands", "コマンドを検索"),
    (
        "Search files (open tabs, recent files, same folder)",
        "ファイルを検索（開いているタブ・最近使ったファイル・同じフォルダ）",
    ),
    (
        "Search files and commands (> for commands only)",
        "ファイルとコマンドを検索（> でコマンドだけ）",
    ),
    ("Search forward", "次へ検索する"),
    ("Search forward / backward", "次 / 前へ検索する"),
    (
        "Search forward for the selected text",
        "選んだ文字列を次へ検索する",
    ),
    (
        "Search forward for the word under the cursor",
        "カーソルの単語を次へ検索する",
    ),
    (
        "Search forward for the word under the cursor, also inside longer words",
        "カーソルの単語を、長い単語の一部も含めて次へ検索する",
    ),
    ("Search tabs and files", "タブとファイルを検索"),
    (
        "Search the selection after `f` moved, as at any other time",
        "ほかのときと同じく、`f` で動いたあとの選択を探す",
    ),
    ("Select All", "すべてを選択"),
    ("Select Last Tab", "最後のタブを選ぶ"),
    ("Select Next Occurrence", "次の同じ語を選ぶ"),
    (
        "Select Next Occurrence works only in Insert mode or with Vim off",
        "次の同じ語を選ぶのは、Insert モードか Vim OFF のときに使えます",
    ),
    ("Select Tab 1", "1 番目のタブを選ぶ"),
    ("Select Tab 2", "2 番目のタブを選ぶ"),
    ("Select Tab 3", "3 番目のタブを選ぶ"),
    ("Select Tab 4", "4 番目のタブを選ぶ"),
    ("Select Tab 5", "5 番目のタブを選ぶ"),
    ("Select Tab 6", "6 番目のタブを選ぶ"),
    ("Select Tab 7", "7 番目のタブを選ぶ"),
    ("Select Tab 8", "8 番目のタブを選ぶ"),
    ("Select Theme", "テーマを選ぶ"),
    ("Select Theme…", "テーマを選ぶ…"),
    (
        "Select a block (Visual Block)",
        "矩形で選ぶ（Visual Block）",
    ),
    ("Select and search", "選択と検索"),
    ("Select cells", "セルを選ぶ"),
    ("Select cells / rows", "セル / 行を選ぶ"),
    ("Select characters (Visual)", "文字単位で選ぶ（Visual）"),
    (
        "Select characters / lines / a block",
        "文字 / 行 / 矩形で選ぶ",
    ),
    ("Select lines (Visual Line)", "行単位で選ぶ（Visual Line）"),
    (
        "Select mode (`gh`): typing replaces the selection, as in other editors",
        "選択モード（`gh`）: ほかのエディタのように、打つと選択を置き換える",
    ),
    ("Select rows", "行を選ぶ"),
    (
        "Select the next match of the last search",
        "直前の検索の次の一致を選ぶ",
    ),
    (
        "Select the previous match of the last search",
        "直前の検索の前の一致を選ぶ",
    ),
    (
        "Selects like other apps (Neovim moves by word or screen)",
        "ほかのアプリと同じく選ぶ（Neovim は単語・画面単位で動く）",
    ),
    (
        "Selects only the empty line, as on any other empty line",
        "ほかの空の行と同じく、その空の行だけを選ぶ",
    ),
    (
        "Sensitive tabs are not kept for the next launch. Unsaved changes will be lost.",
        "機微なタブは次の起動に残しません。保存していない変更は失われます。",
    ),
    ("Sentence", "文"),
    ("Set a mark (after m)", "印を付ける（m のあと）"),
    ("Set a mark here", "ここに印を付ける"),
    ("Set the position to jump back to", "戻る先の位置にする"),
    (
        "Settings not reloaded (keeping the current ones): {}",
        "設定を読み直しませんでした（今の設定のままです）: {}",
    ),
    ("Settings reloaded", "設定を読み込みました"),
    ("Settings…", "設定…"),
    (
        "Settles `''` after the keys are played back, as if they had been typed (the same keys and `''` go to line 3, where `:g` started, as `:g/c/norm k` does in both)",
        "キーを再生し終えてから、打ったときと同じに `''` を決める（同じキーのあとの `''` は、`:g` を始めた 3 行目へ。どちらでも `:g/c/norm k` と同じ）",
    ),
    ("Setup", "初期設定"),
    (
        "Setup closed. To run it again: \"zz: setup\" in the command palette",
        "初期設定を閉じました。続きは、コマンドパレットで zz: setup",
    ),
    (
        "Setup finished. To run it again: \"zz: setup\" in the command palette",
        "初期設定を終えました。やり直すときは、コマンドパレットで zz: setup",
    ),
    ("Setup {}/{} · {}", "初期設定 {}/{} · {}"),
    (
        "Shift alone, twice within {} ms, with no other key, click or scroll between. Not counted while an input method is composing text. Turn off with double_shift = false under [palette] in the settings",
        "Shift だけを {} ms 以内に 2 回（間にほかのキー・クリック・スクロールを挟まない）。日本語入力の変換中は数えない。設定の [palette] に double_shift = false を書くと止まる",
    ),
    (
        "Shift letters by 13 (rot13)",
        "英字を 13 文字ずらす（rot13）",
    ),
    (
        "Shift the line once; the typed text is repeated or copied without the shift",
        "行を 1 回だけずらす。打った文字列は、ずらさずに繰り返す・写す",
    ),
    ("Shortest First", "短い順"),
    (
        "Show CSV / TSV as a table (notable for the text view)",
        "CSV / TSV を表で出す（notable でテキスト表示）",
    ),
    ("Show Changes Only", "変更箇所だけを出す"),
    (
        "Show Markdown as a preview (nopreview for the text)",
        "Markdown をプレビューで見せる（nopreview でテキストに戻す）",
    ),
    ("Show as Text View", "テキスト表示にする"),
    (
        "Show invisible characters (nolist to hide)",
        "不可視文字を出す（nolist で消す）",
    ),
    (
        "Show line numbers (nonumber to hide)",
        "行番号を出す（nonumber で消す）",
    ),
    ("Show registers", "レジスタの中身"),
    (
        "Show the UTF-8 bytes of the character under the cursor",
        "カーソルの文字の UTF-8 のバイトを出す",
    ),
    (
        "Show the code of the character under the cursor (decimal, hex, octal)",
        "カーソルの文字の番号を出す（10 進・16 進・8 進）",
    ),
    ("Smallest First", "小さい順"),
    (
        "Some lines are too long, or there are too many changes, to highlight what changed inside them. The lines themselves are compared in full",
        "長すぎる行があるか、変更が多すぎるので、行の中のどこが変わったかの印は途中までです。行の差分は最後まで比べています",
    ),
    (
        "Sort (e.g. B  -C  A:az  D:num)",
        "並べ替え（例: B  -C  A:az  D:num）",
    ),
    ("Sort Bar", "並べ替えバー"),
    ("Sort by This Column", "この列で並べ替え"),
    (
        "Sort lines (u removes duplicates, ! reverses)",
        "行を並べ替え（u で重複を除く、! で逆順）",
    ),
    ("Sorted by {}", "並べ替え: {}"),
    ("Sorting…", "並べ替えています…"),
    ("Sort…", "並べ替え…"),
    (
        "Space is `<Leader>` by default (the same in the text and the table). When it is not, l already moves right, so Space gets no meaning that would have to be taken back",
        "既定では Space は `<Leader>`（本文でも表でも同じ）。そうでないときも、右へは l で動けるので、あとで取り上げることになる意味は持たせない",
    ),
    ("Split View", "左右に並べる"),
    (
        "Splitting a character into a space breaks the text. zz keeps characters intact",
        "文字を空白に割ると、テキストが壊れる。zz は文字を壊さない",
    ),
    ("Square brackets", "角括弧"),
    ("Staged", "ステージ済み"),
    ("Standard keys", "ふつうのキー"),
    (
        "Start / end of the last selection",
        "直前の選択の始まり・終わり",
    ),
    ("Start / end of the line", "行頭 / 行末へ"),
    ("Start of the screen line", "段（折り返した見た目の行）の頭"),
    ("Start or extend a selection", "選択を始める・広げる"),
    ("Status", "状態"),
    (
        "Stays on the line (deletes only the trailing blanks: `ab`)",
        "その行の中にとどまる（行末の空白だけを消して `ab`）",
    ),
    ("Stop Recording", "記録を止める"),
    ("Stopped when closing", "閉じるときに止めました"),
    (
        "Stops at the end of the line (Neovim goes on to the next line). Rarely relied on",
        "行末で止まる（Neovim は次の行へ進む）。めったに頼らない",
    ),
    (
        "Stops at the start of the line (Neovim goes back to the end of the line above). Rarely relied on",
        "行頭で止まる（Neovim は上の行の終わりへ戻る）。めったに頼らない",
    ),
    (
        "Stops at the undo inside the inner macro: it undoes, but the keys after it are not played (the same `@a` only undoes). A `u` in the macro you play yourself goes on as in Neovim",
        "中のマクロの元に戻すでやめる: 戻すが、そのあとのキーは再生しない（同じ `@a` は戻すだけ）。自分で再生するマクロの中の `u` は、Neovim と同じく続ける",
    ),
    (
        "Subtract from the number under the cursor",
        "カーソルの数から引く",
    ),
    (
        "Subtract more on each selected line",
        "選んだ行ごとに 1 つずつ多く引く",
    ),
    ("Swap case", "大文字と小文字を入れ替える"),
    (
        "Swap the case of the character under the cursor",
        "カーソルの文字の大文字と小文字を入れ替える",
    ),
    (
        "Swaps and runs it without asking (`:3,1d` deletes lines 1 to 3). `:2,$>`, which still goes past the last line after the swap, is E16 (invalid range) at once and does nothing",
        "聞かずに入れ替えて実行する（`:3,1d` は 1〜3 行目を消す）。入れ替えても最後の行を越える `:2,$>` は、すぐに E16（範囲が正しくない）で、何もしない",
    ),
    ("Switched to editable", "編集できるようにしました"),
    ("Switched to read-only", "読み取り専用にしました"),
    (
        "Switches CSV / TSV to the table view of zz",
        "CSV / TSV を zz の表表示に切り替える",
    ),
    (
        "Switches Markdown to the preview of zz",
        "Markdown を zz のプレビューに切り替える",
    ),
    (
        "Syntax highlighting (nosyntax to turn off)",
        "色付け（nosyntax で切る）",
    ),
    ("Tab", "タブ"),
    ("Tab Bar Style", "タブバーのスタイル"),
    ("Tab bar style: {}", "タブバーのスタイル: {}"),
    (
        "Tab is the same key as `Ctrl-I`: in Normal mode it goes forward in the jump list",
        "Tab は `Ctrl-I` と同じキーで、Normal モードではジャンプリストを新しい位置へ進む",
    ),
    ("Tab width", "タブの幅"),
    (
        "Tab you came from (Ctrl-6 too. With a count, the tab of that number)",
        "前にいたタブ（Ctrl-6 でも。回数があれば、その番号のタブ）",
    ),
    ("Table", "表"),
    ("Table now", "表では今"),
    ("Table view", "表表示"),
    ("Table view (CSV / TSV)", "表表示（CSV / TSV）"),
    ("Table: Clear Filter", "表: 絞り込みを解除"),
    ("Table: Delete Columns", "表: 列を削除"),
    ("Table: Delete Rows", "表: 行を削除"),
    ("Table: Filter Rows", "表: 絞り込み"),
    ("Table: Filter by Cell Value", "表: このセルの値で絞り込み"),
    ("Table: Fit Column Widths", "表: 列の幅を中身に合わせる"),
    ("Table: Freeze Columns up to Here", "表: ここまでの列を固定"),
    ("Table: Insert Column Left", "表: 左に列を挿入"),
    ("Table: Insert Column Right", "表: 右に列を挿入"),
    ("Table: Insert Row Above", "表: 上に行を挿入"),
    ("Table: Insert Row Below", "表: 下に行を挿入"),
    ("Table: No Header Row", "表: 見出しの行なし"),
    ("Table: Reset Column Widths", "表: 列の幅を初めの幅に戻す"),
    (
        "Table: Sort by This Column ({})",
        "表: この列で並べ替え（{}）",
    ),
    ("Table: Sort…", "表: 並べ替え…"),
    ("Table: Unfreeze Columns", "表: 列の固定をやめる"),
    ("Table: Use This Row as Header", "表: この行を見出しにする"),
    (
        "Tabs still loading were not saved: {}",
        "読み込み中のタブは保存していません: {}",
    ),
    (
        "Tabs that do not match the record layout were not saved (:wa! to save anyway): {}",
        "レコードの形に合わないタブは保存していません（保存するには :wa!）: {}",
    ),
    (
        "Tabs you are not looking at are checked when you look at them, so coming back to the window does not read every open file. A notice does not stop your typing as a question does",
        "見ていないタブは見たときに確かめるので、ウインドウに戻っても開いているファイルを全部は読まない。知らせは、問いのように打つ手を止めない",
    ),
    ("Tag", "タグ"),
    ("Text", "テキスト"),
    ("Text fields", "入力欄"),
    (
        "Text objects (after i or a)",
        "テキストオブジェクト（i か a のあと）",
    ),
    (
        "That would be more than 10000 cursors, so none were placed",
        "カーソルが 10000 を超えるので、1 つも置きませんでした",
    ),
    (
        "The OS text input keys keep working (on macOS, the Emacs-like Ctrl-A / E / K and so on)",
        "OS の文字入力のキーがそのまま使える（macOS なら Emacs 風の Ctrl-A / E / K など）",
    ),
    (
        "The Vim keys of zz do not know how many tabs there are or which one is shown, so they cannot tell whether the tab will change",
        "zz の Vim のキーは、タブがいくつあり、どれを見せているかを知らないので、タブが変わるかを見分けられない",
    ),
    (
        "The Vim keys of zz do not know the screen width or the horizontal scroll",
        "zz の Vim のキーは、画面の幅と横のスクロールを知らない",
    ),
    (
        "The Vim keys of zz do not know the window width. Passing it in from the window is a small new path (`gM`, the middle of the line, is in)",
        "zz の Vim のキーはウィンドウの幅を知らない。ウィンドウから幅を渡す小さな道を足せば入る（行の真ん中へ動く `gM` は入っている）",
    ),
    (
        "The Vim keys, search and line numbers of zz would all have to know about hidden lines (`j` over a fold skips it), which touches the design of all of zz. The editor component (an upstream library) can fold, but zz does not use it",
        "zz の Vim のキー・検索・行番号のすべてが、隠れた行を知る必要がある（畳んだ所の上の `j` は、そこを飛び越える）ので、zz 全体の設計に関わる。エディタコンポーネント（上流のライブラリ）は行を畳めるが、zz は使っていない",
    ),
    (
        "The `!` operator sends lines through a shell command and puts its output in their place (`!ip` and then `sort` sorts the paragraph)",
        "`!` オペレータは、行をシェルのコマンドに通し、その出力で置き換える（`!ip` に続けて `sort` で段落を並べ替える）",
    ),
    (
        "The `.` of zz remembers the text that went in, not the keys (as with Tab). Repeating a line break that `Ctrl-R` typed is rare",
        "zz の `.` は打ったキーでなく、入った文字を覚える（Tab と同じ）。`Ctrl-R` で打った改行を繰り返すことはめったにない",
    ),
    (
        "The `.` of zz remembers the text that went in, not the keys, so a repeat always inserts the same thing (not lined up to indent stops)",
        "zz の `.` は打ったキーでなく、入った文字を覚えるので、繰り返すといつも同じものを入れる（字下げの位置にそろえない）",
    ),
    (
        "The `=` operator reindents lines by the indent rules of the file type (a script for each language). With none, it uses the rules for C: the inside of `{` `}` is indented, and a plain line of prose loses its indent",
        "`=` オペレータは、ファイルの種類の字下げの決まり（言語ごとのスクリプト）で行を字下げし直す。決まりがなければ C の決まりを使う: `{` `}` の内側を字下げし、ふつうの文の行は字下げがなくなる",
    ),
    (
        "The automatic comparison with Neovim (the diff test) also treats these differences as allowed.",
        "この章の違いは、Neovim との自動の比べ（差分テスト）でも「違ってよい」として扱っている。",
    ),
    ("The cell", "このセル"),
    (
        "The cell (with a count, more to the right)",
        "このセル（回数で右へ広げる）",
    ),
    (
        "The commented lines around the cursor",
        "カーソルのまわりのコメントの行",
    ),
    (
        "The contents of this untitled tab will be lost.",
        "この無題のタブの中身は失われます。",
    ),
    (
        "The cursors other than the main one are drawn by zz, not by the editor component (an upstream library), so typing goes to the main cursor only and the others get the same change as `.` repeats it",
        "主のカーソルのほかは、エディタコンポーネント（上流のライブラリ）でなく zz が描く。そのため打った文字は主のカーソルにだけ入り、ほかのカーソルには `.` が繰り返すのと同じ変更が入る",
    ),
    (
        "The digit used to add to the count (as in 3gt) by accident. As in Vim, a count goes before g",
        "前は意図せず数字を回数にしていた（3gt と同じ）。Vim と同じく、回数は g の前に打つ",
    ),
    (
        "The editor binds these only inside its text fields. In Vim's Normal mode no field has focus, so they are bound everywhere too",
        "エディタはこれらを入力欄の中でしか割り当てない。Vim の Normal モードではどの入力欄にもフォーカスがないので、どこでも効くように割り当てる",
    ),
    (
        "The editor component (an upstream library) does not let zz put committed text in by typing over",
        "エディタコンポーネント（上流のライブラリ）が、確定した文字を上書きで入れる操作を外から呼べる形で出していない",
    ),
    (
        "The editor component (an upstream library) draws that row, and zz does not change upstream libraries. In Insert and Replace mode the row may be one you have just added with Enter, so a click puts the cursor where you click",
        "その行を描くのはエディタコンポーネント（上流のライブラリ）で、zz は上流のライブラリを変えない。Insert モードと置換モードでは、その行は Enter で足したばかりの行かもしれないので、押した所にカーソルを置く",
    ),
    (
        "The editor component (an upstream library) moves the cursor in Insert mode, and the `.` of zz remembers the text that went in, not the keys",
        "Insert モードでカーソルを動かすのはエディタコンポーネント（上流のライブラリ）で、zz の `.` はキーでなく、入った文字を覚える",
    ),
    (
        "The editor component (an upstream library) types the text and moves the cursor, and a macro plays the typed text back in one piece. Keeping the moves would mean playing the arrow keys on zz's copy of the text",
        "文字を入れてカーソルを動かすのはエディタコンポーネント（上流のライブラリ）で、マクロは打った文字をひとまとめに入れ直す。動きも残すには、zz が持つテキストの写しの上で矢印キーを動かすことになる",
    ),
    (
        "The editor component also draws an empty row numbered 3 after the final line break. `j` and `G` stop on line 2 as in Neovim, and clicking that row in Normal or Visual mode puts the cursor at the start of line 2. In Insert and Replace mode, clicking that row puts the cursor on it, and what you type goes after the final line break (typing `c` there makes the lines `a`, `b` and `c`, with no final line break)",
        "エディタコンポーネントが、最後の改行の後ろにも 3 と番号を付けた空の行を描く。`j` `G` は Neovim と同じく 2 行目で止まり、Normal モードと Visual モードでその行を押すと、カーソルは 2 行目の行頭へ置き直る。Insert モードと置換モードでは、その行を押すとカーソルはその行に置かれ、打った文字は最後の改行の後ろに入る（そこで `c` を打つと `a` `b` `c` の 3 行になり、改行で終わらない）",
    ),
    (
        "The encoding is {}, but the layout expects {}",
        "文字コードが {} です（定義は {}）",
    ),
    ("The file has not been saved", "保存していないファイルです"),
    ("The file is still being saved", "ファイルを保存しています"),
    ("The file is still loading", "ファイルを読み込んでいます"),
    (
        "The find bar covers both: it shows every match, and replaces the current one or moves on to the next",
        "検索バーで足りる: 合う所をすべて見せ、今の 1 つを置き換えるか、次へ進むかを選べる",
    ),
    ("The first one is line {}", "最初は {} 行目"),
    (
        "The history of changes lives in the editor component, outside the Vim keys of zz. They need a new path that tells the Vim keys where each change was",
        "変更の履歴はエディタコンポーネントが持っていて、zz の Vim のキーからは見えない。変更した位置を Vim のキーへ伝える新しい道が要る",
    ),
    (
        "The input method and the keyboard settings of the OS already type such characters. A table of over 1,300 pairs is not worth learning",
        "こうした文字は、入力メソッドや OS のキーボードの設定で打てる。1,300 を超える組の表は、覚える手間に見合わない",
    ),
    (
        "The jump list also keeps places in other files: `Ctrl-O` goes back into the file you were in before",
        "ジャンプリストはほかのファイルの位置も覚えていて、`Ctrl-O` で前にいたファイルへ戻る",
    ),
    (
        "The key after a key that waits for one more (text objects after i or a, registers, marks, the character after f or r), and keys replayed by ., a macro, :g or :norm",
        "もう 1 つ待つキーのあとのキー（i・a のあとのテキストオブジェクト、レジスタ、マーク、f・r のあとの文字）と、.・マクロ・:g・:norm が打ち直すキー",
    ),
    (
        "The key is set with vim.leader. The keys after it are in the chapter \"{}\"",
        "キーは vim.leader で決める。あとのキーは「{}」の章",
    ),
    (
        "The labels are given to the places you see, so that a key or two pick a place. To jump to the same text every time, use `/` in the macro",
        "ラベルは見えている所に配るので、1 打か 2 打で所を選べる。毎回同じ文字列へ跳ぶなら、マクロでは `/` を使う",
    ),
    (
        "The left side is the original. Click to swap sides",
        "左が変更前。押すと向きを逆にする",
    ),
    (
        "The line endings are not all {}",
        "改行が {} にそろっていません",
    ),
    (
        "The matchit plugin, which Neovim loads by default, extends `%`: by file type it also jumps between word pairs such as `if` and `endif`, and between HTML tags",
        "Neovim が最初から読み込む matchit プラグインが `%` を広げる: ファイルの種類によって、`if` と `endif` のような語の組や、HTML のタグの間も行き来する",
    ),
    (
        "The next `j` or `k` goes on from the column the cursor moved to (the same keys land on the 5th character, the column of the cursor after the shift)",
        "次の `j` `k` は、カーソルが動いた先の列から続ける（同じキーで 5 文字目、字下げしたあとのカーソルの列へ）",
    ),
    (
        "The order of placing is not shown on the screen, so a result that depends on it cannot be foreseen. Cursors are always on a character, like the main cursor, and cursors that meet always become one",
        "置いた順は画面に見えないので、それで変わる結果は予想できない。置いたカーソルも主のカーソルと同じくいつも字の上にあり、寄ったカーソルはいつも 1 つにまとめる",
    ),
    (
        "The point of `gj` and `gk` is to move by the rows you see",
        "`gj` `gk` は、見えている行で動くためのキー",
    ),
    (
        "The preview does not change the text",
        "プレビューではテキストを変えない",
    ),
    (
        "The preview has no focused text field, so the editor's own shortcuts would not work there",
        "プレビューにはフォーカスのある入力欄がなく、エディタのショートカットがそのままでは効かない",
    ),
    (
        "The repeats for the count delete the indent before the cursor (the same keys leave `abc`)",
        "回数の分を打ち直すときに、カーソルの前の字下げを消す（同じキーで `abc` が残る）",
    ),
    (
        "The right side is the original. Click to swap sides",
        "右が変更前。押すと向きを逆にする",
    ),
    (
        "The same as `:q`: asks before closing a tab that has unsaved changes",
        "`:q` と同じ: 保存していない変更のあるタブは、閉じる前に尋ねる",
    ),
    (
        "The same syntax as the find bar, so there is one syntax to learn",
        "検索バーと同じ書き方なので、覚える書き方が 1 つで済む",
    ),
    (
        "The saved text of this untitled tab is damaged, so only what could be read is restored (the saved text is kept in {})",
        "この無題のタブの残した本文が壊れています。読めた所だけを戻しました（残した本文は {} にあります）",
    ),
    (
        "The screen is not drawn yet, so gs does nothing",
        "画面をまだ描いていないので、gs は何もしません",
    ),
    (
        "The tab bar of zz. An Ex command rather than a key: it is rarely changed, and : lists it as you type",
        "zz のタブバー。めったに変えないので、キーでなく Ex コマンドにした（: で打ち始めると候補に出る）",
    ),
    (
        "The table has few places, so it does no harm. Matching would only make some keys stop working",
        "表は場所が少ないので困らない。そろえると効かなくなるキーが出るだけ",
    ),
    (
        "The table has no leftward span other than | (to the column of the count). The rest to be added when asked for",
        "表には |（回数の列まで）のほかに左へ向けた範囲がない。ほかは要望が出たら足す",
    ),
    (
        "The table has no replay of typed keys (. and macros). Without this, the a of @a started editing the cell",
        "表にはキーを打ち直す再生（. とマクロ）がない。これがないと、@a の a でセルを書き始めていた",
    ),
    (
        "The table has no replay of typed keys (. and macros). Without this, the a of qa started editing the cell",
        "表にはキーを打ち直す再生（. とマクロ）がない。これがないと、qa の a でセルを書き始めていた",
    ),
    (
        "The table has nothing that rewrites whole rows",
        "表には行の全体を書き直す操作がない",
    ),
    (
        "The table has one register and no marks, and does not find or replace characters in a cell. Without this, the next key ran as a command (the a of ra started editing the cell)",
        "表にはレジスタが 1 つしかなく、印もない。セルの中の文字を探したり置き換えたりもしない。これがないと、次のキーがコマンドとして効いていた（ra の a でセルを書き始めた）",
    ),
    (
        "The table view has no focused text field, so the editor's own shortcuts would not work there",
        "表表示にはフォーカスのある入力欄がなく、エディタのショートカットがそのままでは効かない",
    ),
    (
        "The text always has a line, so `S` there puts the empty line into `\"1` (the same keys put an empty line). Deleting in an empty text leaves the registers alone, also when other keys emptied its one line (`xddp` on `a` puts `a` back). After `ddV\"_P` the text stays empty and saving writes nothing; after `ddvp` an empty last line stays after `ab`. `dd` on one empty line leaves an empty text (saving writes nothing), and the same `yyDVp` gives `ab` only. The same `ddpdd` leaves an empty text (saving writes nothing)",
        "テキストにはいつも行があるので、そこでの `S` は空の行を `\"1` に入れる（同じキーは空の行を入れる）。空のテキストで消してもレジスタは変わらず、ほかのキーで 1 行だけの行を空にしたあとも同じ（`a` で `xddp` は `a` を戻す）。`ddV\"_P` のあとはテキストが空のままで、保存しても何も書かない。`ddvp` のあとは `ab` の後ろに空の最後の行が残る。空の行 1 つだけの `dd` はテキストを空にし（保存しても何も書かない）、同じ `yyDVp` は `ab` だけになる。同じ `ddpdd` はテキストを空にする（保存しても何も書かない）",
    ),
    (
        "The text changed while waiting, so the result was not applied",
        "待っている間にテキストが変わったので、当てませんでした",
    ),
    (
        "The text is too large to record a scene (over {} MB)",
        "本文が大きすぎて記録できません（{} MB まで）",
    ),
    (
        "The undo history did not match the text, so it was cleared (nothing was undone)",
        "元に戻す履歴がテキストと合わなかったので、履歴を捨てました（何も戻していません）",
    ),
    (
        "The view moved, so gs stopped (type gs again)",
        "見えている所が変わったので、gs をやめました（もう一度 gs を打ってください）",
    ),
    ("The whole line", "行全体"),
    ("The whole row", "行全体"),
    (
        "The zz command is already installed: {}",
        "zz コマンドは入っています: {}",
    ),
    (
        "The zz command is installed by the package",
        "zz コマンドはパッケージが入れています",
    ),
    ("Theme", "テーマ"),
    ("Theme set to {}", "テーマを {} にしました"),
    (
        "There are no `\"#` and `\"=` registers. Putting from them (also with `Ctrl-R` in Insert mode) reports E354 (invalid register name) and puts nothing. A yank or delete into them reports E354 and goes on as without a register name (`\"#dd` deletes the line into the unnamed register)",
        "`\"#` と `\"=` のレジスタはない。そこから貼ると（Insert モードの `Ctrl-R` も）E354（正しくないレジスタの名前）を知らせて何も貼らない。そこへのヤンクと削除は E354 を知らせ、レジスタの名前を付けなかったときと同じに続ける（`\"#dd` は行を消して名前のないレジスタに入れる）",
    ),
    (
        "They count as kanji (人々 is one word; `w` goes to the next word)",
        "漢字として数える（人々 で 1 語。`w` は次の語へ）",
    ),
    (
        "They hold the command without `'<,'>` (`@:` then works on the cursor line)",
        "`'<,'>` の付かないコマンドを持つ（そのあとの `@:` はカーソルの行に当てる）",
    ),
    (
        "They stay put (the same line and column), so after `dd` above them they point elsewhere",
        "動かない（同じ行と列のまま）ので、上で `dd` をすると別の所を指す",
    ),
    // 外で書き換えられたファイルを保存しようとして止めたとき（直すなら `DocumentNotice::message` と一緒に）
    (
        "This file was changed elsewhere after it was opened. To overwrite: \"Save (Overwrite Other Changes)\", to reload: \"Reload File\" in the command palette",
        "このファイルは開いたあとにほかで書き換えられています。上書きするにはコマンドパレットの「保存（ほかの変更を上書き）」、読み直すには「ファイルを読み直す」",
    ),
    (
        "This file was changed elsewhere after it was opened. To overwrite: :w!, to reload: :e!",
        "このファイルは開いたあとにほかで書き換えられています。上書きするには :w! 、読み直すには :e!",
    ),
    ("This file: {}", "このファイル: {}"),
    (
        "This language has no line comment, so gc does nothing",
        "この言語には行のコメントがないので、gc は何もしません",
    ),
    ("This line and the next", "この行と次の行"),
    ("This line and the previous", "この行と前の行"),
    ("This row and the next", "この行と次の行"),
    ("This row and the previous", "この行と前の行"),
    ("To a character on the line", "行の中の、次に打つ文字まで"),
    ("To a search match", "検索で見つけた所まで"),
    ("To that percentage of the file", "ファイルのその割合の行へ"),
    ("To the bottom line of the screen", "画面のいちばん下の行へ"),
    ("To the column given by the count", "回数の桁へ"),
    (
        "To the column of the count (not the rightmost cell)",
        "回数の列まで（右の端のセルは含まない）",
    ),
    ("To the enclosing )", "カーソルを囲む ) へ"),
    ("To the enclosing }", "カーソルを囲む } へ"),
    ("To the end of the WORD", "WORD の終わりまで"),
    ("To the end of the line", "行末まで"),
    ("To the end of the paragraph", "段落の終わりまで"),
    ("To the end of the row", "行の終わりまで"),
    ("To the end of the word", "単語の終わりまで"),
    (
        "To the first non-blank character (a count goes down lines)",
        "最初の空白でない文字へ（回数で下の行へ）",
    ),
    (
        "To the first non-blank character of the line",
        "行の最初の空白でない文字へ",
    ),
    ("To the first row", "最初の行まで"),
    ("To the last line", "最後の行まで"),
    ("To the last row", "最後の行まで"),
    ("To the matching bracket", "対になる括弧へ"),
    ("To the middle line of the screen", "画面の真ん中の行へ"),
    ("To the next WORD", "次の WORD まで"),
    ("To the next sentence", "次の文へ"),
    ("To the next word", "次の単語まで"),
    ("To the start of the line", "行頭まで"),
    ("To the top line of the screen", "画面のいちばん上の行へ"),
    ("Toggle Executable", "実行できるかを切り替え"),
    ("Toggle Field Masking", "項目の伏せ字を切り替え"),
    ("Toggle Invisibles", "不可視文字を切り替え"),
    ("Toggle Line Numbers", "行番号を切り替え"),
    ("Toggle Markdown Preview", "Markdown のプレビューを切り替え"),
    ("Toggle Pin", "ピン留めを切り替え"),
    ("Toggle Read-Only", "読み取り専用を切り替え"),
    ("Toggle Soft Wrap", "折り返しを切り替え"),
    ("Toggle Syntax Highlighting", "色付けを切り替え"),
    ("Toggle Tab Pin", "タブのピン留めを切り替え"),
    (
        "Toggle Table View (CSV / TSV)",
        "表表示を切り替え（CSV / TSV）",
    ),
    ("Toggle Vim", "Vim を切り替え"),
    ("Toggle Vim on / off", "Vim の ON / OFF を切り替え"),
    (
        "Turns the highlighting of zz on and off for the tab (large text opens without it). In Neovim, syntax names the syntax file",
        "このタブの zz の色付けを入り切りする（大きいテキストは切って開く）。Neovim の syntax は色付けのファイルの名前",
    ),
    (
        "Type : and the command. The list that opens shows these commands as you type.",
        ": に続けてコマンドを打つ。開く一覧には、打つにつれてこれらのコマンドが出る。",
    ),
    ("Type an Ex command", "Ex コマンドを打つ"),
    (
        "Type keys on each line (:%norm A;)",
        "各行でキーを押す（:%norm A;）",
    ),
    (
        "Type over the text (Replace mode)",
        "上書きで入力する（Replace モード）",
    ),
    (
        "Type right away, like most editors",
        "すぐに打てる。ほかのエディタと同じ",
    ),
    (
        "Typed characters and Backspace in Insert mode are left to the editor component, so zz cannot type keys again. Rarely typed",
        "Insert モードで打った文字と Backspace はエディタコンポーネントに任せているので、zz はキーを打ち直せない。めったに打たない",
    ),
    (
        "Typed quickly, back to Normal",
        "続けて打つと Normal に戻る",
    ),
    (
        "Types `i` and then the last insert, and leaves Insert mode (the same keys make it `abxyc dixy`)",
        "`i` を打ってから最後の入力を打ち、Insert モードを抜ける（同じキーは `abxyc dixy` にする）",
    ),
    ("Undo", "取り消す"),
    ("Undo / redo", "取り消す / やり直す"),
    (
        "Undo all the changes on the last changed line",
        "最後に変えた行の変更をまとめて戻す",
    ),
    ("Unfreeze Columns", "列の固定をやめる"),
    ("Unified View", "上下に並べる"),
    (
        "Unknown comparison: {} (use az, num, date or len)",
        "知らない比べ方です: {}（az・num・date・len のどれか）",
    ),
    ("Unknown encoding", "文字コードが分かりません"),
    ("Unknown key \"{}\"", "知らないキー \"{}\""),
    ("Unknown record kind", "知らない種類の行"),
    ("Unmodified", "変更なし"),
    ("Unnamed register", "名前のないレジスタ"),
    (
        "Unsaved changes and the contents of untitled tabs will be lost.",
        "保存していない変更や無題のタブの中身は失われます。",
    ),
    (
        "Unsaved changes will be lost.",
        "保存していない変更は失われます。",
    ),
    ("Untitled", "無題"),
    ("Untracked", "追加前"),
    ("Up", "上へ"),
    (
        "Up and down in lists. Inside a list this wins over Ctrl-P (go to file) on Linux",
        "一覧の上下。一覧の中では、Linux の Ctrl-P（ファイルへ移動）より優先する",
    ),
    ("Up one display row", "表示の 1 段上へ"),
    (
        "Up to the first non-blank character of the line",
        "上の行の、最初の空白でない文字へ",
    ),
    ("Usage", "使用回数"),
    ("Use Selection for Find", "選んだテキストを検索の語にする"),
    ("Use This Row as Header", "この行を見出しにする"),
    (
        "Use the screen rows of zz like `gj` and `gk`. Without wrapping, the whole line is one row (the same as `0` `^` `$`)",
        "`gj` `gk` と同じく zz の段を使う。折り返さないときは行全体が 1 段（`0` `^` `$` と同じ）",
    ),
    (
        "Uses the Rust regex syntax (groups are `(` `)`, word boundaries `\\b`, and `(?i)` ignores case). No `\\<` `\\>` `\\c`",
        "Rust の正規表現の書き方（まとまりは `(` `)`、語の境目は `\\b`、`(?i)` で大文字・小文字を区別しない）。`\\<` `\\>` `\\c` はない",
    ),
    ("View", "表示"),
    (
        "Vim command (w  %s/old/new/g  ls)",
        "Vim のコマンド（w  %s/前/後/g  ls）",
    ),
    ("Vim command line", "Vim のコマンドライン"),
    (
        "Vim command line (with Vim on)",
        "Vim のコマンドライン（Vim を使うとき）",
    ),
    ("Vim is off (click to turn on)", "Vim はオフ（押すとオン）"),
    ("Vim keys", "Vim のキー"),
    ("Visual", "Visual"),
    ("Visual Block", "Visual Block"),
    (
        "Visual `p` `P` with an empty register (nothing put in it yet, or an empty yank such as `Y` on an empty line) deletes the selection and then fails with E353. With `\"_` it deletes the selection and puts nothing. `\".` with nothing typed yet deletes a linewise selection and then fails with E29",
        "空のレジスタ（まだ何も入れていない・空の行の `Y` のように何も取らなかったヤンクのあと）を Visual の `p` `P` で貼ると、選択を消してから E353 で失敗する。`\"_` なら選択を消して何も貼らない。まだ何も入力していない `\".` は、行単位の選択なら行を消してから E29 で失敗する",
    ),
    (
        "Visual mode ends whenever `gt` or `gT` is typed in it, even when the tab stays the same. When the tab changes, it is the same as in Neovim (Normal mode when you come back, and `gv` selects the same text again)",
        "Visual モードで `gt` `gT` を打つと、タブが変わらなくても Visual モードを終える。タブが変わるときは Neovim と同じ（戻ると Normal モードで、`gv` で同じ範囲を選び直す）",
    ),
    (
        "W as w, B as b, e and E as the next cell",
        "W は w、B は b、e と E は次のセルへ",
    ),
    ("WORD (up to whitespace)", "WORD（空白まで）"),
    ("Wait", "待つ"),
    (
        "Wait for the next key (a register, a mark or a character)",
        "次のキー（レジスタ・印・文字）を待つ",
    ),
    (
        "What you type in Insert mode goes to the other cursors when you leave Insert mode, as `.` would repeat it. The registers are shared, motions move only the main cursor, and `@`, `:s`, `:g` and undo change only at the main cursor",
        "Insert モードで打ったものは、Insert モードを抜けたときに、`.` が繰り返すのと同じくほかのカーソルにも入る。レジスタは共通で、モーションは主のカーソルだけを動かし、`@`・`:s`・`:g`・元に戻すは主のカーソルの所だけを変える",
    ),
    (
        "When `Ctrl-R` in Insert mode puts several lines or a block without typing them: right after `o` the automatic indent stays after the put lines; in a counted insert (`3i`, or a counted `.`) they are put again for the count; a block keeps the width it was selected with; and in a block change (`c` on a `Ctrl-V` selection) what went into the first line is copied to the lines below",
        "Insert モードの `Ctrl-R` で何行か・矩形を打たずに貼るとき: `o` の直後は自動の字下げが貼った行の後ろに残る。回数付きの入力（`3i`、回数付きの `.`）では回数の分だけ貼り直す。矩形は選んだときの幅を保つ。矩形の `c`（`Ctrl-V` の選択の `c`）では、最初の行に入れたものを下の行にも写す",
    ),
    (
        "When a block (`Ctrl-V`) covers full-width characters or tabs, columns are counted by display width (a full-width character is 2 columns, and a tab reaches the next tab stop), and a character half inside the block is split into spaces (from b of `abcde` down to ス of `テスト` below, `<C-v>jld` leaves `ae` and a space and ト)",
        "矩形（`Ctrl-V`）が全角の文字やタブ文字にかかると、列を見た目の幅で数え（全角は 2 列、タブ文字は次のタブの位置まで）、半分だけかかった文字は空白に割る（`abcde` の b から下の `テスト` の ス までを `<C-v>jld` で消すと、`ae` と、空白と ト が残る）",
    ),
    (
        "When every line is deleted, the text has no line, and `dd`, `cc` and `S` there leave the registers alone (on the one line `ab`: `ddS<C-r>1` puts `ab` back). Visual `p` `P` there drop the empty line left at the end: putting nothing or one empty line over a linewise selection leaves one empty line, and saving writes one line break (`ddV\"_P` on `ab`); putting lines over a characterwise selection leaves no empty line after them (`ddvp` on `ab`: an empty line and `ab`). When the text is one empty line, `dd` there puts the empty line into the registers and leaves it (saving writes one line break; `xddp` on `a` gives one empty line), and putting lines over it with Visual `p` keeps an empty line after them (`yyDVp` on `ab`: `ab` and an empty line). Putting lines with `p` into the text with no line leaves an empty line above them, and deleting the put lines again leaves that empty line (saving writes one line break; `ddpdd` on `ab`)",
        "すべての行を消すとテキストに行がなくなり、そこでの `dd` `cc` `S` はレジスタを変えない（1 行の `ab` で `ddS<C-r>1` は `ab` を戻す）。そこでの Visual の `p` `P` は、終わりに残る空の行を消す: 行単位の選択に何も貼らないか空の行を 1 つだけ貼ると空の行が 1 つ残り、保存すると改行を 1 つ書く（`ab` で `ddV\"_P`）。文字単位の選択に行を貼ると、貼った行の後ろに空の行が残らない（`ab` で `ddvp` は、空の行と `ab`）。テキストが空の行 1 つだけなら、そこでの `dd` は空の行をレジスタに入れてその行を残し（保存すると改行を 1 つ書く。`a` で `xddp` は空の行 1 つ）、Visual の `p` で行を貼ると、貼った行の後ろに空の行が残る（`ab` で `yyDVp` は、`ab` と空の行）。行のないテキストに `p` で行を貼ると、貼った行の上に空の行が残り、貼った行をまた消すとその空の行が残る（保存すると改行を 1 つ書く。`ab` で `ddpdd`）",
    ),
    (
        "When the change at one cursor reaches another cursor, cursors that meet keep the one before, so the change is made again where a cursor before the main cursor met it (on the lines `  foo bar` and a space, from a of bar: `0QwQdd` deletes both lines). `r` also moves the cursor just after it (on `abcd`: `lQ0QrZ` gives `Zbcd`). The change is made at the cursors in the order they were placed (on the lines `'s'` and `\"q r\"`: `2lQ0Qj2lde` leaves `\"`), and a cursor left past the end of its line by another cursor's change stays there",
        "あるカーソルの変更がほかのカーソルに届くと、寄ったカーソルは前にあったほうを残すので、主のカーソルより前にあったカーソルが寄った所では、もう一度変更を行う（`  foo bar` と空白 1 つの 2 行で、bar の a から `0QwQdd` は 2 行とも消す）。`r` も、すぐ後ろのカーソルを寄せる（`abcd` で `lQ0QrZ` は `Zbcd`）。変更は置いた順にカーソルで行い（`'s'` と `\"q r\"` の 2 行で `2lQ0Qj2lde` は `\"` を残す）、ほかのカーソルの変更で行末より後ろに残ったカーソルは、そこに残る",
    ),
    (
        "When the file was changed elsewhere (by another app) after it was read, `:w` and `:wa` warn that it has changed and ask whether to write anyway (y/n). `:wq` always writes, so it asks even when there are no changes to save",
        "読んだあとにほかで（ほかのアプリが）書き換えたファイルに `:w` `:wa` を打つと、書き換えられたと知らせ、それでも書くかを聞く（y/n）。`:wq` はいつも書くので、保存する変更がなくても聞く",
    ),
    (
        "When the file was deleted outside, says E211 (the file is no longer available) and keeps the buffer",
        "ほかでファイルが消されたら、E211（ファイルがもうない）と言い、バッファはそのまま",
    ),
    (
        "When there is nothing to put, deleting the selection only loses text. Without a register name the register shares the OS clipboard, so it is rarely empty",
        "貼るものがないのに選択を消すと、文字列を失うだけになる。名前を付けないレジスタは OS のクリップボードとつながっているので、空になることはまずない",
    ),
    (
        "When you only want to delete trailing blanks, losing a word of the next line gets in the way",
        "行末の空白だけを消したいときに、次の行の語まで消えると困る",
    ),
    ("Where", "場所"),
    (
        "Where the table differs from the text",
        "表がテキストと違う所",
    ),
    (
        "Where: N = Normal, V = Visual, O = after an operator (d, c, y and so on).",
        "場所の N は Normal、V は Visual、O はオペレータ（d・c・y など）のあと。",
    ),
    (
        "Whether to add it needs discussion: the list of candidates needs a design of its own on the screen",
        "入れるかは相談が要る。候補の一覧を出す画面の設計が要る",
    ),
    (
        "Which key does what in zz, whether it works as in Neovim, and why where it does not. Made from the key tables of zz and the settings: in the app, the keys of your settings (rows changed from the defaults are marked); zz --keys prints the default keys.",
        "zz のどのキーが何をするか、Neovim と同じに動くか、違うならなぜか。zz のキーの表と設定から作っている（アプリの中では今の設定のキーで、既定から変えた行に印を付ける。zz --keys は既定のキーを出す）。",
    ),
    ("Why", "理由"),
    ("With Clipboard", "クリップボードと"),
    ("With File…", "ファイルを選んで…"),
    ("With Last Commit (HEAD)", "最後のコミット（HEAD）と"),
    ("With Saved File", "保存されているファイルと"),
    (
        "With Tab typed as spaces (`expandtab`, as zz does), repeating with `.` typed text that had a Tab retypes the Tab, so the spaces reach the next tab stop from where it is repeated (`i<Tab><Esc>` at a line start puts 4 spaces; then `j0l.` puts 3 after the 1st character of the line below)",
        "Tab を空白で入れる設定（`expandtab`。zz と同じ）で、Tab を含めて打ったものを `.` で繰り返すと Tab を打ち直すので、空白は繰り返した所から次のタブの位置まで届く（行頭の `i<Tab><Esc>` で空白 4 つ。続く `j0l.` は下の行の 1 文字目の後ろに空白 3 つ）",
    ),
    (
        "With Vim on, the table view reads the same Vim keys in terms of cells and rows. A key gets one row for each set of places where it does the same. — means the key does nothing there, and keys missing here do nothing in the table.",
        "Vim を使うとき、表表示は同じ Vim のキーをセルと行に読み替える。キーは、同じことをする場所ごとに 1 行にする。— はそこでは何もしないこと。ここにないキーも、表では何もしない。",
    ),
    (
        "With `autoread` on (the default), a file changed outside is noticed when Neovim gets the focus back (for every buffer), when you enter its buffer and on `:checktime`. A buffer without changes is read again quietly, keeping the cursor line and column. A buffer with changes gets the W12 warning, which asks whether to load the file",
        "`autoread` が ON（既定）なら、ほかで書き換えられたファイルに、Neovim にフォーカスが戻ったとき（すべてのバッファ）・そのバッファに入ったとき・`:checktime` で気づく。変更のないバッファは、カーソルの行と列を保って黙って読み直す。変更のあるバッファには W12 の警告を出し、ファイルを読むかを尋ねる",
    ),
    (
        "With a language server (LSP) for the file, keys rename a name (`grn`), list references (`grr`) and implementations (`gri`), offer fixes (`gra`), show documentation (`K`), list symbols (`gO`) and go to the next or previous problem (`]d` `[d`)",
        "ファイルに言語サーバー（LSP）がつながっていれば、名前を変える（`grn`）、使われている所（`grr`）や実装（`gri`）を並べる、直し方を出す（`gra`）、説明を見せる（`K`）、名前の一覧を出す（`gO`）、次・前の問題へ行く（`]d` `[d`）キーがある",
    ),
    (
        "With cursors placed (Neovim 0.13), what you type in Insert mode shows at every cursor as you type, each cursor has its own registers, Visual `Q` also makes motions move every cursor, and a macro played with `@` runs at every cursor",
        "カーソルを置くと（Neovim 0.13）、Insert モードで打つそばから各カーソルに出て、レジスタはカーソルごとで、Visual の `Q` はモーションも各カーソルを動かすようにし、`@` で再生したマクロも各カーソルで動く",
    ),
    (
        "With cursors placed, a change that changes nothing at the main cursor (`~` on `!`) is not made at the other cursors (on `!` of the lines `!a` and `bc`: `jQk~` leaves `bc`)",
        "カーソルを置いているとき、主のカーソルで何も変えなかった変更（`!` の上の `~`）は、ほかのカーソルでは行わない（`!a` と `bc` の 2 行の `!` で `jQk~` は `bc` のまま）",
    ),
    (
        "With the cursor at the line start, a case operator (`gu` `gU` `g~` `g?`) with a motion that goes nowhere (`gu0`, `g~h`, `gU^`, or `g~{` at the start of the text), with a range made empty by `v` (`g~v~`), or with `gc` on a line that is not a comment (`gUgc`) changes the character under the cursor on line 1 and the whole line on later lines",
        "カーソルが行頭にあるときに、大文字・小文字のオペレータ（`gu` `gU` `g~` `g?`）に、動く先のないモーション（`gu0` `g~h` `gU^`、テキストの先頭なら `g~{`）・`v` で空にした範囲（`g~v~`）・コメントでない行の `gc`（`gUgc`）を付けると、1 行目ではカーソルの 1 文字を、2 行目からは行全体を変える",
    ),
    (
        "With the cursor outside any brackets and no brackets later on its line, `ci(`, `da[` and the like look for a pair on later lines and act on it, however far away",
        "カーソルが括弧の外にあり、同じ行の後ろにも括弧がないとき、`ci(` `da[` などは後ろの行から組を探し、どれだけ離れていてもそれに当てる",
    ),
    (
        "Without Vim, typing a character starts editing the cell (like a spreadsheet)",
        "Vim を使わないときは、文字を打つとセルを書き始める（表計算ソフトと同じ）",
    ),
    ("Word", "単語"),
    (
        "Word pairs depend on the file type, and zz does not change Vim keys by language",
        "語の組はファイルの種類で決まるが、zz は言語によって Vim のキーを変えない",
    ),
    (
        "Works as if the Ctrl key were typed alone (`]` `Ctrl-A` on a number adds 1; `g` `Ctrl-D` scrolls half a screen)",
        "Ctrl のキーだけを打ったように動く（数の上の `]` `Ctrl-A` は 1 を足し、`g` `Ctrl-D` は半画面スクロールする）",
    ),
    (
        "Works in the text too: zz takes this key there in every Vim mode and with Vim off. The table view has no focused text field, so the key is bound there as well",
        "文書の中でも効く（Vim のどのモードでも、Vim を使わないときも、zz がこのキーを受ける）。表表示にはフォーカスのある入力欄がないので、表表示にも割り当てる",
    ),
    (
        "Wrap Lines (Unified Only)",
        "折り返す（上下に並べているとき）",
    ),
    (
        "Wrap lines (nowrap to turn off)",
        "折り返す（nowrap でやめる）",
    ),
    (
        "Wrapping at the window width (click to turn off)",
        "ウインドウの幅で折り返す（押すとやめる）",
    ),
    (
        "Write a column before ':' (e.g. B:num)",
        "「:」の前に列を書く（例: B:num）",
    ),
    (
        "Written as read: {} lines, {} characters",
        "読んだときの符号のまま書く: {} 行・{} 字",
    ),
    (
        "Y in Normal copies the row in the table too, so they match. It destroys nothing",
        "表の Normal の Y も行をコピーするので、そろう。何も壊さない",
    ),
    (
        "Yanks and deletes without a register name also go to the OS clipboard (like `clipboard=unnamedplus` in Neovim; the `[vim] clipboard` setting changes this). With a named register, `\"0` or `\"_`, the OS clipboard is left alone",
        "レジスタを名指ししないコピーと削除は、OS のクリップボードにも入る（Neovim の `clipboard=unnamedplus` と同じ。設定の `[vim] clipboard` で変えられる）。名前付きのレジスタ・`\"0`・`\"_` を使えば、OS のクリップボードに触らない",
    ),
    ("Yanks the selected lines", "選んだ行をヤンクする"),
    (
        "Yanks to the end of the line (y$)",
        "行末までヤンクする（y$）",
    ),
    (
        "You see the lines before and after the cursor as you move, also at the end of the text",
        "カーソルを動かしているあいだも、その前後の行が見えている。テキストの終わりでも同じ",
    ),
    (
        "Your own keys and scripts would let you shape zz, but the key guide and this ledger could no longer say what a key does, which touches the design of all of zz. zz stays a light editor",
        "自分のキーやスクリプトで zz を好みに変えられるが、キーガイドやこの台帳がキーの働きを言えなくなるので、zz 全体の設計に関わる。zz は軽いエディタのままでいる",
    ),
    ("Z to A", "Z から A"),
    (
        "[{}] must be a table",
        "[{}] はテーブルである必要があります",
    ),
    (
        "`\"#` holds the name of the alternate file, the one edited before in the window (E23 when there is none), and `\"=` asks for an expression and puts its value (`\"=5*5<CR>p` puts 25; `Ctrl-R =` in Insert mode too). A yank or delete into `\"#` does nothing (`\"#dd` keeps the line)",
        "`\"#` はオルタネートファイル（そのウインドウで前に開いていたファイル）の名前を持ち（なければ E23）、`\"=` は式を聞いてその値を貼る（`\"=5*5<CR>p` は 25 を貼る。Insert モードの `Ctrl-R =` も）。`\"#` へのヤンクと削除は何もしない（`\"#dd` は行を残す）",
    ),
    (
        "`\"%` holds the name of the file as it was opened, often relative to the current folder (after `nvim notes/a.md`, `\"%p` puts `notes/a.md`)",
        "`\"%` は開いたときのファイルの名前（カレントフォルダからの相対のことが多い）を持つ（`nvim notes/a.md` のあとの `\"%p` は `notes/a.md` を貼る）",
    ),
    (
        "`\".` keeps the keys typed in Replace mode, and `\".p` (or `Ctrl-R .` in Insert mode) types them again in Insert mode, where Backspace erases and Tab fills up to the next tab stop from there (on a of `xab`: `R<Tab><Esc>` puts 3 spaces, and `\".p` then puts 4 more)",
        "`\".` は Replace モードで打ったキーを持ち、`\".p`（Insert モードの `Ctrl-R .`）はそれを Insert モードで打ち直す。Backspace は消し、Tab はそこから次のタブ位置まで埋める（`xab` の a の上で `R<Tab><Esc>` は 3 つの空白を入れ、そのあとの `\".p` は 4 つ入れる）",
    ),
    (
        "`'.` jumps to the line of the last change, and `g;` `g,` go back and forth through the places of earlier changes",
        "`'.` は最後に変更した行へ飛び、`g;` `g,` はそれまでに変更した位置を前後にたどる",
    ),
    (
        "`'[` and `']` jump to the first and last line of the text last changed or yanked (after `yip`, `'[` is the first line of the paragraph)",
        "`'[` `']` は、最後に変更かコピーをした文字の最初と最後の行へ飛ぶ（`yip` のあとの `'[` は段落の最初の行）",
    ),
    (
        "`*` and `#` find only matches with word boundaries on both sides. `iskeyword` (by default `@,48-57,_,192-255`) makes Latin-1 letters such as é word characters, so `*` on caf skips the caf inside café. Japanese counts a run of one kind of character (kanji, hiragana, katakana) as one word, so `*` on 日本 skips the 日本 inside 日本語",
        "`*` `#` は、前後が語の境目になっている所だけを探す。`iskeyword`（既定は `@,48-57,_,192-255`）は é などの Latin-1 の英字も語の文字にするので、caf の上の `*` は café の中の caf を飛ばす。日本語は同じ種類の文字（漢字・ひらがな・カタカナ）の続きを 1 語と数えるので、日本 の上の `*` は 日本語 の中の 日本 を飛ばす",
    ),
    (
        "`.` and `\".p` (or `Ctrl-R .` in Insert mode) type the last insert again, so a line break that `Ctrl-R` typed gets the indent of the line where it is repeated, and the blanks after the cursor go away (on c of `  ab` and `cd`: `kyyjI<C-r>\"<Esc>` puts `  ab` above `cd`, and `gg.` then indents the new second line by 4 spaces)",
        "`.` と `\".p`（Insert モードの `Ctrl-R .`）は最後の入力を打ち直すので、`Ctrl-R` で打った改行には繰り返した所の行の字下げが入り、カーソルの後ろの空白は消える（`  ab` と `cd` の 2 行の c の上で `kyyjI<C-r>\"<Esc>` は `cd` の上に `  ab` を入れ、そのあとの `gg.` は新しい 2 行目を空白 4 つで字下げする）",
    ),
    (
        "`3J` (joining three or more lines) on the last line joins nothing, as there is no line below, but moves the cursor to the line start (`J` and `2J` do not move it)",
        "最後の行で `3J`（3 行以上をつなぐ）を打つと、下に行がないのでつながないが、カーソルを行頭へ動かす（`J` `2J` は動かさない）",
    ),
    (
        "`:>` and `:<` move the cursor to the first non-blank of the shifted line, but the next `j` or `k` goes to the column from before (on d of `abcdef` with a longer line below: `:>` then `j` lands on the 4th character of the line below, the column where d was)",
        "`:>` `:<` はカーソルを字下げした行の最初の空白でない文字へ動かすが、次の `j` `k` は打つ前の列へ行く（下に長い行がある `abcdef` の d の上で `:>` のあと `j` を打つと、下の行の 4 文字目、d のあった列へ）",
    ),
    (
        "`:bd!` deletes the buffer and discards its changes. `:close!` and `:tabc!` close the window or tab page and keep the changed buffer hidden",
        "`:bd!` はバッファを消して変更を捨てる。`:close!` `:tabc!` はウインドウ・タブページを閉じ、変更のあるバッファは隠して残す",
    ),
    (
        "`:g/pattern/norm` settles the mark `''` right after the first command on the first line: if the cursor is still where `:g` put it, `''` goes back to the one before. When that command is `@q` or `.`, it ends before the keys are played back, so the cursor has not moved yet (on the lines `a`, `b`, `c` with `k` in register q, `3G:g/c/norm @q` and then `''` goes to line 1)",
        "`:g/pattern/norm` は、最初の行の最初のコマンドを打ち終えたところで印 `''` を決める: カーソルがまだ `:g` の置いた所なら、`''` は 1 つ前のものに戻る。そのコマンドが `@q` か `.` なら、キーを再生する前に終わるので、カーソルはまだ動いていない（`a` `b` `c` の 3 行で、レジスタ q が `k` なら、`3G:g/c/norm @q` のあとの `''` は 1 行目へ）",
    ),
    (
        "`:map` and its kin change what keys do, and a config file (`init.vim`, `init.lua`) and plugins in Vim script or Lua add commands and keys",
        "`:map` などでキーの働きを変え、設定ファイル（`init.vim` `init.lua`）や Vim script・Lua のプラグインでコマンドやキーを足せる",
    ),
    (
        "`:s///c` asks at each match whether to replace it, and `:g//p` prints the matching lines",
        "`:s///c` は合う所ごとに置き換えるかを聞き、`:g//p` は合う行を並べて見せる",
    ),
    (
        "`:set noet` makes the Tab key put in a tab character, and `:set sts=4` sets how far Tab and Backspace move apart from the indent width",
        "`:set noet` は Tab キーでタブ文字を入れるようにし、`:set sts=4` は Tab と Backspace で動く幅を字下げの幅と別に決める",
    ),
    (
        "`<Leader>` ({0}) and the key after it, which count as the app command they run. The Vim keys do not count {0} in Normal and Visual",
        "`<Leader>`（{0}）とそのあとのキー（呼んだアプリのコマンドとして数える）。Vim のキーの表は、{0} を Normal と Visual で数えない",
    ),
    (
        "`<Leader>` ({0}) and the key after it, which count as the app command they run. The Vim keys do not count {0} in Normal and Visual, and leave out the row of {0}, which has no other place to type it",
        "`<Leader>`（{0}）とそのあとのキー（呼んだアプリのコマンドとして数える）。Vim のキーの表は、{0} を Normal と Visual で数えず、ほかに打てる場所のない {0} の行を出さない",
    ),
    (
        "`<Leader>` is not used (`leader` is `\"none\"` under `[vim]` in the settings). Set a key there to run app commands with it and the key after it ([keys.leader]).",
        "`<Leader>` は使わない設定（設定の `[vim]` の `leader` が `\"none\"`）。キーを決めると、そのキーと次のキーでアプリのコマンドを呼べる（[keys.leader]）。",
    ),
    (
        "`<Leader>` is {}, set with vim.leader. In Normal and Visual mode, in the text and in the table, the key after it runs an app command. After an operator or another prefix, the key keeps the meaning it has in the chapter \"{}\". The keys after it are set in [keys.leader].",
        "`<Leader>` は {}（vim.leader で決める）。Normal・Visual モードでは、本文でも表でも、そのあとのキーでアプリのコマンドを呼ぶ。オペレータやほかの前置きのあとでは、「{}」の章の意味のまま。あとのキーは [keys.leader] で決める。",
    ),
    (
        "`C` or `ciw` on an empty line (nothing to delete) empties the unnamed register, so a later `p` puts nothing. `D` and `diw` leave it alone",
        "空の行（消すものがない）で `C` か `ciw` を打つと、無名レジスタを空にするので、あとの `p` は何も貼らない。`D` `diw` は触らない",
    ),
    (
        "`Ctrl-T` and `Ctrl-D` in a counted insert (`3A<C-t>x<Esc>`, `2o`, or a counted `.`) shift the line again each time the typed keys are repeated, and in a block insert (`<C-v>jI`) part of the indent is copied into the other lines",
        "回数付きの入力（`3A<C-t>x<Esc>`、`2o`、回数付きの `.`）の中の `Ctrl-T` `Ctrl-D` は、打ったキーを繰り返すたびに行をずらし直す。矩形の挿入（`<C-v>jI`）では字下げの一部をほかの行に写す",
    ),
    (
        "`Delete` in a counted insert (`3ix<Del><Esc>`), and Backspace, `Ctrl-W` or `Ctrl-U` there before where typing started (`3A<BS>x<Esc>`, `3A<C-w>x<Esc>`), delete again each time the typed keys are repeated",
        "回数付きの入力（`3ix<Del><Esc>`）の中の `Delete` と、入力の始まりより前を消す Backspace・`Ctrl-W`・`Ctrl-U`（`3A<BS>x<Esc>`、`3A<C-w>x<Esc>`）は、打ったキーを繰り返すたびにまた消す",
    ),
    (
        "`]a` `[a` go to the next or previous file, and `]A` `[A` to the last or first, of the argument list (the files given on the command line) (defaults of Neovim only)",
        "`]a` `[a` は引数のリスト（コマンドラインで渡したファイル）の次・前のファイルへ、`]A` `[A` は最後・最初へ（Neovim だけの既定）",
    ),
    (
        "`]q` `[q` go to the next or previous place, and `]Q` `[Q` to the last or first, in the quickfix list (places such as the results of `:grep` or the errors of `:make`); `]l` `[l` `]L` `[L` do the same in the location list of the window (defaults of Neovim only)",
        "`]q` `[q` は quickfix リスト（`:grep` の結果や `:make` のエラーなど、場所の一覧）の次・前の場所へ、`]Q` `[Q` は最後・最初へ。`]l` `[l` `]L` `[L` はウィンドウのロケーションリストで同じことをする（Neovim だけの既定）",
    ),
    (
        "`]t` `[t` go to the next or previous match, and `]T` `[T` to the last or first, of a jump to a name (`:tag`, `Ctrl-]`) that looks the name up in a tags file made by a tool such as ctags (defaults of Neovim only)",
        "`]t` `[t` は、名前へ飛ぶ（`:tag` `Ctrl-]`。ctags などで作った tags ファイルで名前を引く）ときの次・前の候補へ、`]T` `[T` は最後・最初へ（Neovim だけの既定）",
    ),
    (
        "`daw` on blanks at the end of a line deletes them, the line break and the first word of the next line, joining the lines (`ab` and 2 spaces, then `foo bar`: gives `ab bar`)",
        "行末の空白の上の `daw` は、空白と改行と次の行の最初の語を消して行をつなぐ（`ab` と空白 2 つ、次の行が `foo bar` なら `ab bar`）",
    ),
    (
        "`g0` `g^` `g$` go to the start, the first non-blank and the end of the screen row. Without wrapping, they use the columns shown on the screen (after scrolling sideways)",
        "`g0` `g^` `g$` は、段の先頭・最初の空白でない文字・最後へ動く。折り返さないときは、画面に見えている列を使う（横にスクロールしたあとの列）",
    ),
    (
        "`g^` keeps the column of the cursor whether it moves or not (the same keys land on the 5th character of the line below)",
        "`g^` は、動いても動かなくてもカーソルの列を保つ（同じキーは下の行の 5 文字目へ）",
    ),
    (
        "`gc` and `gcc` use the `commentstring` of the file type, which may be a block comment: each line is wrapped in `<!-- -->` in Markdown and HTML, and in `/* */` in CSS. With no `commentstring`, `gc` warns",
        "`gc` `gcc` はファイルの種類の `commentstring` を使い、囲むコメントのこともある: Markdown と HTML では行ごとに `<!-- -->` で、CSS では `/* */` で囲む。`commentstring` がなければ `gc` は警告する",
    ),
    (
        "`gc` right after a command that fails does nothing: `gc` is a mapping, and a failed command (`t(` on a line without `(`) throws away the keys it has already read ahead (`t(gcc` leaves the line as it is)",
        "失敗したコマンドのすぐあとの `gc` は何もしない: `gc` は割り当てで、失敗したコマンド（`(` のない行の `t(`）は先読みしたキーを捨てる（`t(gcc` は行をそのままにする）",
    ),
    (
        "`gc` works as usual (`t(gcc` comments the line)",
        "`gc` はふだんどおり効く（`t(gcc` は行をコメントにする）",
    ),
    (
        "`gm` goes half a window width to the right of the start of the screen row",
        "`gm` は、段の先頭からウィンドウの幅の半分だけ右へ動く",
    ),
    (
        "`gs` jumps to a place on the screen. A macro keeps the typed keys, so when played it may jump to another place: the labels depend on the screen and the cursor at that time",
        "`gs` は画面の中の所へ跳ぶ。マクロは打ったキーをそのまま覚えるので、再生すると別の所へ跳ぶことがある（ラベルはそのときの画面とカーソルで決まる）",
    ),
    (
        "`gs` sleeps for the count in seconds, in a macro too",
        "`gs` は数の秒だけ待つ（マクロの中でも）",
    ),
    (
        "`gs` works in Normal and Visual mode only (after an operator, it drops the operator). After an operator, `.` must find the same place again although the labels may have changed",
        "`gs` が効くのは Normal と Visual モードだけ（オペレータのあとでは、オペレータを捨てる）。オペレータのあとに効かせるなら、ラベルが変わっていても `.` が同じ所を探し直せないといけない",
    ),
    (
        "`gx` opens the URL or file path under the cursor with the app the OS uses for it (a default of Neovim only)",
        "`gx` は、カーソルの上の URL やファイルのパスを、OS がそれに使うアプリで開く（Neovim だけの既定）",
    ),
    (
        "`iw` on an empty line that is the last line of the text reaches back to the last character of the line above (`ab` and an empty line: `diw` gives `a`)",
        "テキストの最後の行が空のとき、その行の `iw` は上の行の最後の文字まで戻って選ぶ（`ab` と空の行で `diw` が `a` にする）",
    ),
    (
        "`j` and `k` are easier to follow when they move from where you see the cursor",
        "`j` `k` は、カーソルが見えている所から動くほうが分かりやすい",
    ),
    (
        "`o` and `O` open a line with the indent only, also on a Markdown list item (formatoptions has no o): `ob` on `- a` makes the new line `b`",
        "`o` `O` は、Markdown のリストの項目の上でも字下げだけの行を開く（formatoptions に o がない）: `- a` の上の `ob` は、新しい行を `b` にする",
    ),
    (
        "`scrolloff` is 0 by default, so the cursor can be on the top or bottom row: `j` on the bottom row scrolls one line and the cursor stays there, and `G` puts the last line on the bottom row. `H` and `L` go to the top and bottom rows, `zt` puts the cursor line at the very top of the screen and `zb` at the very bottom, and with `Ctrl-E` and `Ctrl-Y` the cursor can reach the edge rows",
        "`scrolloff` は既定で 0 なので、カーソルは画面のいちばん上・いちばん下の行にも来る: いちばん下の行で `j` を打つと 1 行スクロールしてカーソルはその行にとどまり、`G` は最後の行をいちばん下の行に置く。`H` `L` はいちばん上・いちばん下の行へ行き、`zt` はカーソルの行を画面のいちばん上に、`zb` はいちばん下に置き、`Ctrl-E` `Ctrl-Y` でもカーソルは端の行まで行ける",
    ),
    (
        "`zf` folds lines into one line on the screen, and `zo` `zc` open and close folds (also `za`, `zR`, `zM` and the like)",
        "`zf` で行を畳んで画面の 1 行にし、`zo` `zc` で開く・閉じる（ほかに `za` `zR` `zM` など）",
    ),
    ("aligned with Vim", "Vim に寄せた"),
    ("col {} · length {} / {}", "{} 桁目・長さ {} / {}"),
    (
        "config.toml: {} (line {}, column {})",
        "config.toml: {} (line {}, column {})",
    ),
    ("config.toml: {}: {}", "config.toml の {}: {}"),
    ("differs", "違う"),
    ("expects {}", "{} のはず"),
    (
        "gc is the commented lines around the cursor (gcgc uncomments them; nothing if the line is not a comment)",
        "gc はカーソルのまわりのコメントの行（gcgc はそのコメントを外す。コメントの行でなければ空）",
    ),
    (
        "gn: every match of the last search",
        "gn: 直前の検索の一致すべて",
    ),
    ("keep", "今のまま"),
    ("lines off: {}", "合わない行: {}"),
    ("macOS", "macOS"),
    ("on request", "要望が出たら"),
    ("open", "開いている"),
    ("partly differs ({})", "一部違う（{}）"),
    ("planned", "入れるつもり"),
    ("recently used", "最近使用"),
    ("rejected", "入れない"),
    ("same", "同じ"),
    (
        "zq places cursors at search matches: type n, N, gn, * or # after it",
        "zq は検索の一致にカーソルを置きます。続けて n・N・gn・*・# を打ってください",
    ),
    (
        "zz always turns Tab into spaces and moves by the indent width. They need new settings (`:set ts`, `:set sw` and the settings file cover the widths)",
        "zz は Tab をいつも空白にし、字下げの幅だけ動く。新しい設定の項目が要る（幅は `:set ts` `:set sw` と設定ファイルで変えられる）",
    ),
    (
        "zz applies the selected lines without writing `'<,'>` into the command line, and `'<,'>` needs the selection marks",
        "zz は選んだ行に当てるが、コマンドラインに `'<,'>` を書かない。`'<,'>` を付けるには選択の印が要る",
    ),
    (
        "zz decided it does not need splits. They would change how tabs, focus and reopening the last files work, which touches the design of all of zz",
        "分割は要らないと決めた。入れると、タブ・フォーカス・前に開いていたファイルの開き直しの仕組みが変わるので、zz 全体の設計に関わる",
    ),
    (
        "zz does not read tags files. Jumping to where a name is defined needs them or a language server, and zz uses neither",
        "zz は tags ファイルを読まない。名前の定義へ飛ぶには tags ファイルか言語サーバーが要るが、zz はどちらも使わない",
    ),
    (
        "zz has a tab for each buffer, so the buffer commands and the tab commands do the same",
        "zz はバッファごとにタブを持つので、バッファのコマンドとタブのコマンドは同じことをする",
    ),
    (
        "zz has no digraphs, so it never adds one (for a character with a digraph, Neovim writes Oct and adds Digr)",
        "zz はダイグラフを持たないので出さない（ダイグラフのある文字では、Neovim は Oct と書いて Digr を足す）",
    ),
    (
        "zz has no hidden buffers, so closing the tab loses the changes. Only `:q!` and `:qa!` discard without asking",
        "zz には隠したバッファがないので、タブを閉じると変更を失う。尋ねずに捨てるのは `:q!` と `:qa!` だけ",
    ),
    (
        "zz has no list of places such as search results across files or build errors, so these keys would have nothing to go through",
        "zz には、ファイルをまたぐ検索の結果やビルドのエラーのような場所の一覧がないので、このキーでたどるものがない",
    ),
    (
        "zz has no working directory, so it shows the folder of the current file",
        "zz には作業フォルダがないので、今のファイルのフォルダを出す",
    ),
    (
        "zz has one width for indenting and tabs, so this also changes the tab width (:set ts)",
        "zz の字下げの幅はタブの幅と同じ 1 つなので、タブの幅（:set ts）も変わる",
    ),
    (
        "zz is not an IDE. Running a language server for each language touches the design of all of zz (programs to start, settings, places to show results)",
        "zz は IDE ではない。言語ごとに言語サーバーを動かすのは、zz 全体の設計に関わる（起動するプログラム・設定・結果を出す場所）",
    ),
    (
        "zz keeps a macro as the keys typed and handles recording and playback within key handling. In exchange, you cannot put, edit and take back a macro",
        "zz はマクロを打ったキーのまま持ち、記録と再生をキーの処理の中で済ませる。その代わり、マクロを貼って直して取り込み直すことはできない",
    ),
    (
        "zz keeps the text as it is saved: a final line break ends the last line, as when Neovim opens a file. The undo history keeps only the changes to the text, so an empty last line it brings back cannot be told apart from that",
        "zz はテキストを保存する形のまま持つ: 終わりの改行は最後の行の終わりで、Neovim がファイルを開いたときと同じ。元に戻す履歴はテキストの変更だけを持つので、戻した空の最後の行をこれと見分けられない",
    ),
    ("zz only", "zz 独自"),
    (
        "zz opens each file given on the command line in a tab, so `gt` and `gT` go through them",
        "zz はコマンドラインで渡したファイルをそれぞれタブで開くので、`gt` `gT` でたどれる",
    ),
    (
        "zz opens files by their full path and has no current folder for each tab",
        "zz はファイルを絶対パスで開き、タブごとのカレントフォルダを持たない",
    ),
    (
        "zz tells Tab and `Ctrl-I` apart, as other apps do. Tab in Normal mode stays free, so pressing it by habit does not move the cursor",
        "zz はほかのアプリと同じく Tab と `Ctrl-I` を見分ける。Normal モードの Tab は空けておき、癖で押してもカーソルは動かない",
    ),
    ("{}", "{}"),
    ("{} (leap years only)", "{}（うるう年だけ）"),
    ("{} (mixed)", "{}（混在）"),
    ("{} ({} in a leap year)", "{}（うるう年は {}）"),
    ("{} ({})", "{}（{}）"),
    ("{} / {} rows", "{} / {} 行"),
    ("{} cells", "{} セル"),
    ("{} characters", "{} 文字"),
    ("{} cursors", "カーソル {}"),
    (
        "{} in the settings file takes precedence",
        "設定ファイルの {} が効いています",
    ),
    ("{} is not in {}", "{} は {} にない"),
    ("{} left", "残り {}"),
    (
        "{} left, but the pad takes {}",
        "残り {}（埋める字は {} 桁）",
    ),
    ("{} lines, 1 character", "{} 行、1 文字"),
    ("{} lines, {} characters", "{} 行、{} 文字"),
    ("{} matches", "{} 件"),
    ("{} more", "ほか {} 件"),
    (
        "{} must be an array of strings",
        "{} は文字列の配列を指定してください",
    ),
    (
        "{} must be one of {}",
        "{} は {} のいずれかを指定してください",
    ),
    (
        "{} must be true or false",
        "{} は true / false を指定してください",
    ),
    ("{} over", "{} 桁はみ出す"),
    ("{} replaced", "{} 件置換しました"),
    ("{} rows", "{} 行"),
    (
        "{} tabs have unsaved changes. Close them?",
        "保存していない変更のあるタブが {} 個あります。閉じますか？",
    ),
    ("{} · {}", "{}・{}"),
    (
        "{} › (unnamed) · col {} (1)",
        "{} › （名前のない所）・{} 桁（1）",
    ),
    (
        "{} › (unnamed) · cols {}–{} ({})",
        "{} › （名前のない所）・{}–{} 桁（{}）",
    ),
    ("{} › End of record", "{} › 行の終わり"),
    ("{} › {} · col {} (1)", "{} › {}・{} 桁（1）"),
    ("{} › {} · cols {}–{} ({})", "{} › {}・{}–{} 桁（{}）"),
    ("{}+ matches", "{} 件以上"),
    ("{}: {}", "{}: {}"),
    ("{}: {} listed, {} not used", "{}: 一覧 {}、うち 0 回 {}"),
    (
        "{}: {} listed, {} not used, {} not counted",
        "{}: 一覧 {}、うち 0 回 {}。ほかに数えないもの {}",
    ),
    ("⋯ {} lines", "⋯ {} 行"),
    (
        "。！？ also end a sentence, even with no space after them (closing 」』） may follow)",
        "`。！？` でも文が終わる。後ろに空白がなくてもよい（閉じの `」』）` が続いてもよい）",
    ),
    (
        "々 〆 〇 count as symbols, so `w` on 人々 stops at 々 (人々 splits into two words)",
        "々 〆 〇 を記号として数えるので、人々 の上の `w` は 々 で止まる（人々 が 2 語に分かれる）",
    ),
];

/// 英語の文に当たる日本語の文。
///
/// 画面を描くたびに何度も引くので、最初に引いたときに表を作っておく（中身は定数なので、結果は変わらない）
pub(super) fn lookup(english: &str) -> Option<&'static str> {
    static INDEX: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    INDEX
        .get_or_init(|| TABLE.iter().copied().collect())
        .get(english)
        .copied()
}
