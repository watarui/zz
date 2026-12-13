use super::*;
use crate::encoding::DetectedLineEndings;
use crate::text::StringText;
use crate::text::history::{CursorBefore, EditHistory, TextPatch};
use crate::vim::VimEffect;

/// 頼まれて読み直した（`:e!`。カーソルは先頭にあった）
const ASKED: Reading = Reading::Asked {
    cursor: KeptCursor {
        line: 0,
        byte: 0,
        keeping: CursorKeeping::VimOnChar,
    },
};

fn config() -> AppConfig {
    AppConfig::default()
}

/// `edits` 回編集したテキストの版（空の履歴から。回数が違えば違う版）
fn revision(edits: usize) -> Revision {
    let mut history = EditHistory::new();
    for _ in 0..edits {
        history.record(
            TextPatch::new(&StringText::new(""), 0..0, "x").unwrap(),
            CursorBefore::default(),
        );
        history.seal();
    }
    history.revision()
}

/// 編集して、テキストが版 `revision(edits)` になった
fn edited(edits: usize) -> DocumentEvent {
    DocumentEvent::TextChanged(revision(edits))
}

/// 組み込みの言語を名前で引く
fn language(name: &str) -> Language {
    Languages::builtin().by_name(name).unwrap()
}

/// Shell がする判定（パスから、分からなければ中身から）と同じ形で、ファイルの付帯情報を作る
fn from_file(path: &str, document: &DecodedFile) -> Document {
    let language = Languages::builtin().detect(path, &document.text);
    Document::from_file(PathBuf::from(path), document, language, KnownDisk::Unknown)
}

/// 読んだ結果（改行コードは `line_ending` の 1 種類）
fn loaded(text: &str, encoding: TextEncoding, line_ending: LineEnding) -> DecodedFile {
    DecodedFile {
        text: text.into(),
        encoding,
        line_endings: DetectedLineEndings::Uniform(line_ending),
        original_bytes: None,
    }
}

/// バイト列から読んだ結果
fn decoded(raw: &str) -> DecodedFile {
    crate::encoding::decode(raw.as_bytes()).unwrap()
}

/// 混在したファイルは記録を持ち、メニューで 1 つにそろえると記録を捨てる。そろったあとに同じものを選んでも何もしない
#[test]
fn choosing_a_line_ending_drops_the_mixed_record() {
    let mut file = from_file("/tmp/a.txt", &decoded("a\r\nb\nc\r\n"));
    assert_eq!(
        file.line_ending_status(),
        LineEndingStatus::Mixed(LineEnding::Crlf)
    );
    assert!(file.snapshot().mixed_line_endings);
    assert_eq!(
        file.handle(DocumentEvent::SetLineEnding(LineEnding::Crlf), &config()),
        [DocumentEffect::Persist]
    );
    assert_eq!(
        file.line_ending_status(),
        LineEndingStatus::Uniform(LineEnding::Crlf)
    );
    assert!(!file.snapshot().mixed_line_endings);
    assert_eq!(file.changes(), Changes::Unsaved);
    assert_eq!(
        file.save_line_endings("a\nb\nc\n"),
        SaveLineEndings::Uniform(LineEnding::Crlf)
    );
    assert_eq!(
        file.handle(DocumentEvent::SetLineEnding(LineEnding::Crlf), &config()),
        []
    );
}

/// Excel 型の CSV は行とセルの中で別の既定を持つ。読み込んだあとに言語を変えても判定し直さない
#[test]
fn excel_style_csv_keeps_its_line_endings_when_the_language_changes() {
    let mut file = from_file("/tmp/a.csv", &decoded("a,\"x\ny\"\r\nb,c\r\n"));
    let split = DefaultLineEndings {
        line: LineEnding::Crlf,
        in_cell: LineEnding::Lf,
    };
    assert_eq!(file.line_ending_status(), LineEndingStatus::Split(split));
    file.handle(DocumentEvent::SetLanguage(Language::default()), &config());
    assert_eq!(file.line_ending_status(), LineEndingStatus::Split(split));
    assert_eq!(
        file.save_line_endings("a,\"x\ny\"\nb,c\n"),
        SaveLineEndings::PerLine(vec![LineEnding::Lf, LineEnding::Crlf, LineEnding::Crlf])
    );
    // 付帯情報を残して戻しても同じ既定（記録はない）で、セルの中の改行も読み込んだときの区切り文字で見分ける
    let restored = Document::restore(file.snapshot(), "");
    assert_eq!(restored.line_endings(), split);
    assert_eq!(
        restored.save_line_endings("a,\"x\ny\"\nb,c\n"),
        SaveLineEndings::PerLine(vec![LineEnding::Lf, LineEnding::Crlf, LineEnding::Crlf])
    );
}

/// セッションから戻した CSV / TSV も、セルの中の改行を読み込んだときの区切り文字で見分けて、行の区切りと
/// セルの中の改行をそれぞれの既定で保存する（区切り文字は付帯情報に残す）
#[test]
fn restored_csv_and_tsv_save_line_breaks_in_cells_by_their_own_default() {
    let split = DefaultLineEndings {
        line: LineEnding::Crlf,
        in_cell: LineEnding::Lf,
    };
    for (path, saved, text) in [
        ("/tmp/a.csv", "a,\"x\ny\"\r\nb,c\r\n", "a,\"x\ny\"\nb,c\n"),
        (
            "/tmp/a.tsv",
            "a\t\"x\ny\"\r\nb\tc\r\n",
            "a\t\"x\ny\"\nb\tc\n",
        ),
    ] {
        let file = from_file(path, &decoded(saved));
        assert_eq!(file.line_endings(), split, "{path}");
        let restored = Document::restore(file.snapshot(), "");
        let save = restored.save_line_endings(text);
        assert_eq!(save.apply(text), saved, "{path}");
        // 既定だけで書けたので、混在の記録は持たない
        assert_eq!(restored.after_save(text, &save), None, "{path}");
        // すべて CRLF で書いたなら、セルの中の改行が既定と違うので記録を持つ
        let all_crlf = SaveLineEndings::Uniform(LineEnding::Crlf);
        assert!(restored.after_save(text, &all_crlf).is_some(), "{path}");
    }
}

/// 保存したあとの記録を受け取る（既定だけで書けるようになったら記録はなくなる）
#[test]
fn saving_replaces_the_mixed_record() {
    let mut file = from_file("/tmp/a.txt", &decoded("a\r\nb\n"));
    let save = file.save_line_endings("a\nb\n");
    assert_eq!(
        save,
        SaveLineEndings::PerLine(vec![LineEnding::Crlf, LineEnding::Lf])
    );
    let original = file.after_save("a\nb\n", &save);
    assert!(original.is_some());
    file.handle(
        DocumentEvent::Saved {
            path: PathBuf::from("/tmp/a.txt").into(),
            revision: Revision::default(),
            encoding: TextEncoding::Utf8,
            original_line_endings: original,
            original_bytes: None,
            detected: Language::default(),
            disk: None,
        },
        &config(),
    );
    assert_eq!(
        file.line_ending_status(),
        LineEndingStatus::Mixed(LineEnding::Crlf)
    );
    let uniform = SaveLineEndings::Uniform(LineEnding::Crlf);
    assert_eq!(file.after_save("a\nb\n", &uniform), None);
}

/// 文字コードを指定してバイト列から読んだ結果
fn decoded_as(bytes: &[u8], encoding: TextEncoding) -> DecodedFile {
    crate::encoding::decode_as(bytes, encoding).unwrap()
}

/// 付帯情報の改行の計画と符号の計画を通して書いたバイト列
fn written_by(file: &Document, text: &str) -> Vec<u8> {
    let line_endings = file.save_line_endings(text);
    let bytes = file.save_bytes(text);
    crate::encoding::encode_with(text, file.encoding(), &line_endings, &bytes)
        .unwrap()
        .into_owned()
}

/// Shift_JIS で、`≒` を 13 区の符号（8790）、`髙` を NEC 選定 IBM 拡張の符号（EEE0）で書き、改行が混在したファイル
fn kept_codes_file() -> Vec<u8> {
    [&[0x87, 0x90][..], b"\r\nabc\n", &[0xEE, 0xE0], b"\r\n"].concat()
}

/// 読んだときの符号の記録を持ち、保存の計画に使う: 何も変えなければ、改行の計画（混在）と符号の計画を通して、
/// 読んだバイト列に戻る。変えていない行は、ほかの行を書き換えても読んだときの符号のまま
#[test]
fn saving_writes_unchanged_lines_with_the_codes_they_were_read_with() {
    let bytes = kept_codes_file();
    let file = from_file("/tmp/a.txt", &decoded_as(&bytes, TextEncoding::ShiftJis));
    // どちらの字も 1 つの符号でしか出ていないので、符号の表だけで元どおりに書ける（持つ行はない）
    assert_eq!(
        file.kept_bytes(),
        Some(KeptCounts {
            lines: 0,
            bytes: 0,
            codes: 2
        })
    );
    assert_eq!(written_by(&file, "≒\nabc\n髙\n"), bytes);
    assert_eq!(
        written_by(&file, "≒\nabcd\n髙\n"),
        [&[0x87, 0x90][..], b"\r\nabcd\n", &[0xEE, 0xE0], b"\r\n"].concat()
    );
}

/// 符号の記録は、読み直すと読んだものに、保存すると保存したもの（`after_save_bytes`）に入れ替わる
#[test]
fn the_record_of_codes_follows_reading_and_saving() {
    let config = config();
    let bytes = kept_codes_file();
    let mut file = from_file("/tmp/a.txt", &decoded_as(&bytes, TextEncoding::ShiftJis));
    let reload = |document: DecodedFile| DocumentEvent::Loaded {
        path: PathBuf::from("/tmp/a.txt").into(),
        document,
        language: Language::default(),
        detected_before: Language::default(),
        disk: None,
        reading: ASKED,
    };
    // ほかで標準の符号に書き直されたものを読み直すと、記録はなくなる
    file.handle(
        reload(decoded_as(b"\x81\xE0\r\nabc\n", TextEncoding::ShiftJis)),
        &config,
    );
    assert_eq!(file.kept_bytes(), None);
    assert_eq!(file.save_bytes("≒\nabc\n"), SaveBytes::default());
    file.handle(reload(decoded_as(&bytes, TextEncoding::ShiftJis)), &config);
    assert_eq!(
        file.kept_bytes(),
        Some(KeptCounts {
            lines: 0,
            bytes: 0,
            codes: 2
        })
    );
    // 髙の行を書き換えて保存した: 書いたものも符号の表で元どおりに書けるので、表はそのまま
    let text = "≒\nabc\n髙 2\n";
    let plan = file.save_bytes(text);
    // 記録は、書いたバイト列そのままから作る（保存と同じ順）
    let written = crate::encoding::encode_with(
        text,
        TextEncoding::ShiftJis,
        &crate::encoding::SaveLineEndings::Uniform(crate::encoding::LineEnding::Lf),
        &plan,
    )
    .unwrap();
    let after = file.after_save_bytes(&written, text, &plan);
    let saved = |original_bytes| DocumentEvent::Saved {
        path: PathBuf::from("/tmp/a.txt").into(),
        revision: revision(1),
        encoding: TextEncoding::ShiftJis,
        original_line_endings: None,
        original_bytes,
        detected: Language::default(),
        disk: None,
    };
    file.handle(saved(after), &config);
    assert_eq!(
        file.kept_bytes(),
        Some(KeptCounts {
            lines: 0,
            bytes: 0,
            codes: 2
        })
    );
    // 標準の書き方だけで書いた
    file.handle(saved(None), &config);
    assert_eq!(file.kept_bytes(), None);
}

/// 保存の文字コードを変えても記録は捨てず、記録の文字コードで書くときだけ使う（選び間違えて戻しても失わない）
#[test]
fn changing_the_encoding_keeps_the_record_of_codes_for_its_own_encoding() {
    let config = config();
    let bytes = kept_codes_file();
    let mut file = from_file("/tmp/a.txt", &decoded_as(&bytes, TextEncoding::ShiftJis));
    let text = "≒\nabc\n髙\n";
    file.handle(DocumentEvent::SetEncoding(TextEncoding::Utf8), &config);
    assert_eq!(file.save_bytes(text), SaveBytes::default());
    assert!(file.kept_bytes().is_some());
    file.handle(DocumentEvent::SetEncoding(TextEncoding::ShiftJis), &config);
    assert_eq!(written_by(&file, text), bytes);
}

/// 符号の記録はセッションに残さない: 戻したタブには記録がなく（Shell がファイルを読み直して渡す）、渡せば使う
#[test]
fn the_record_of_codes_is_not_kept_in_the_session() {
    let bytes = kept_codes_file();
    let decoded = decoded_as(&bytes, TextEncoding::ShiftJis);
    let file = from_file("/tmp/a.txt", &decoded);
    let text = "≒\nabc\n髙\n";
    let mut restored = Document::restore(file.snapshot(), text);
    assert_eq!(restored.kept_bytes(), None);
    assert_eq!(restored.save_bytes(text), SaveBytes::default());
    restored.set_original_bytes(decoded.original_bytes);
    assert_eq!(restored.save_bytes(text), file.save_bytes(text));
}

/// タブに戻って読み直したら、テキストは同じでも、同じ字の符号だけがほかで変わっていた: 記録を入れ替えて、読み直したと
/// 知らせる（次の保存はそれで書く）。符号も同じなら知らせない
#[test]
fn reading_the_same_text_with_other_codes_tells_that_it_was_read_again() {
    let config = config();
    let bytes = kept_codes_file();
    let mut file = from_file("/tmp/a.txt", &decoded_as(&bytes, TextEncoding::ShiftJis));
    let same_text = |document: DecodedFile| DocumentEvent::Loaded {
        path: PathBuf::from("/tmp/a.txt").into(),
        document,
        language: Language::default(),
        detected_before: Language::default(),
        disk: None,
        reading: Reading::Unchanged,
    };
    assert_eq!(
        file.handle(
            same_text(decoded_as(&bytes, TextEncoding::ShiftJis)),
            &config
        ),
        [DocumentEffect::Persist]
    );
    // 髙を標準の符号（FBFC）で書き直された
    let standard = [&[0x87, 0x90][..], b"\r\nabc\n", &[0xFB, 0xFC], b"\r\n"].concat();
    assert_eq!(
        file.handle(
            same_text(decoded_as(&standard, TextEncoding::ShiftJis)),
            &config
        ),
        [
            DocumentEffect::Persist,
            DocumentEffect::Notify(DocumentNotice::Reloaded)
        ]
    );
    // 髙は標準の符号になったので、表に残るのは ≒ の 1 字
    assert_eq!(
        file.kept_bytes(),
        Some(KeptCounts {
            lines: 0,
            bytes: 0,
            codes: 1
        })
    );
    assert_eq!(written_by(&file, "≒\nabc\n髙\n"), standard);
}

/// カーソルが動いただけでは書き出しを頼まない（未保存のタブの全文を写すことになる）
#[test]
fn moving_the_cursor_alone_does_not_ask_to_persist() {
    let mut document = Document::untitled();
    let effects = document.handle(DocumentEvent::CursorMoved(3), &AppConfig::default());
    assert_eq!(effects, []);
}

/// 保存していない変更があるかは、テキストの版で決める: 元に戻して保存した時の版に戻れば、変更はない
#[test]
fn going_back_to_the_saved_revision_has_no_changes() {
    let mut file = from_file(
        "/tmp/a.txt",
        &loaded("abc", TextEncoding::Utf8, LineEnding::Lf),
    );
    file.handle(edited(1), &config());
    assert_eq!(file.changes(), Changes::Unsaved);
    // 元に戻した（読み込んだときの版）
    file.handle(DocumentEvent::TextChanged(Revision::default()), &config());
    assert_eq!(file.changes(), Changes::Saved);
    // 保存したら、その版が変更なしの版
    file.handle(edited(2), &config());
    file.handle(
        DocumentEvent::Saved {
            path: PathBuf::from("/tmp/a.txt").into(),
            revision: revision(2),
            encoding: TextEncoding::Utf8,
            original_line_endings: None,
            original_bytes: None,
            detected: Language::default(),
            disk: None,
        },
        &config(),
    );
    assert_eq!(file.changes(), Changes::Saved);
    file.handle(DocumentEvent::TextChanged(Revision::default()), &config());
    assert_eq!(file.changes(), Changes::Unsaved);
    file.handle(edited(2), &config());
    assert_eq!(file.changes(), Changes::Saved);
}

/// 文字コード・改行コードを変えたら、テキストを元に戻しても保存するまで変更あり
#[test]
fn a_format_change_stays_unsaved_after_undoing_the_text() {
    let mut file = from_file(
        "/tmp/a.txt",
        &loaded("abc", TextEncoding::Utf8, LineEnding::Lf),
    );
    file.handle(edited(1), &config());
    file.handle(
        DocumentEvent::SetEncoding(TextEncoding::ShiftJis),
        &config(),
    );
    file.handle(DocumentEvent::TextChanged(Revision::default()), &config());
    assert_eq!(file.changes(), Changes::Unsaved);
}

/// 保存していない変更を残して戻したタブは、どの版がファイルと同じか分からないので、保存するまで変更あり
#[test]
fn a_tab_restored_with_unsaved_changes_stays_unsaved() {
    let mut file = from_file(
        "/tmp/a.txt",
        &loaded("abc", TextEncoding::Utf8, LineEnding::Lf),
    );
    file.handle(edited(1), &config());
    let mut restored = Document::restore(file.snapshot(), "");
    assert_eq!(restored.changes(), Changes::Unsaved);
    restored.handle(DocumentEvent::TextChanged(Revision::default()), &config());
    assert_eq!(restored.changes(), Changes::Unsaved);
    // 保存したまま戻したタブは、戻したときのテキストが変更なしの版
    let saved = Document::restore(
        from_file(
            "/tmp/b.txt",
            &loaded("x", TextEncoding::Utf8, LineEnding::Lf),
        )
        .snapshot(),
        "x",
    );
    assert_eq!(saved.changes(), Changes::Saved);
}

#[test]
fn text_change_marks_unsaved_and_bumps_generation() {
    let mut document = Document::untitled();
    let effects = document.handle(edited(1), &config());
    assert_eq!(
        effects,
        [DocumentEffect::Highlight, DocumentEffect::Persist]
    );
    assert_eq!(document.changes(), Changes::Unsaved);
    assert_eq!(document.generation(), 1);
}

#[test]
fn untitled_tab_encoding_change_stays_saved() {
    let mut document = Document::untitled();
    document.handle(
        DocumentEvent::SetEncoding(TextEncoding::ShiftJis),
        &config(),
    );
    assert_eq!(document.encoding(), TextEncoding::ShiftJis);
    assert_eq!(document.changes(), Changes::Saved);
    let mut file = from_file(
        "/tmp/a.csv",
        &loaded("", TextEncoding::Utf8, LineEnding::Lf),
    );
    file.handle(DocumentEvent::SetLineEnding(LineEnding::Crlf), &config());
    assert_eq!(file.changes(), Changes::Unsaved);
    // 同じ値なら何もしない
    assert_eq!(
        file.handle(DocumentEvent::SetLineEnding(LineEnding::Crlf), &config()),
        []
    );
}

#[test]
fn load_file() {
    let mut document = Document::untitled();
    document.handle(edited(1), &config());
    let effects = document.handle(
        DocumentEvent::Loaded {
            path: PathBuf::from("/tmp/x.csv").into(),
            document: loaded("a,b\n", TextEncoding::Utf8Bom, LineEnding::Crlf),
            language: language("CSV"),
            detected_before: Language::default(),
            disk: None,
            reading: ASKED,
        },
        &config(),
    );
    // 折り返す plain text から、既定で折り返さない CSV になるので、置き換える前に折り返しを切ってもらう
    assert_eq!(
        effects[..2],
        [
            DocumentEffect::TurnOffSoftWrap,
            DocumentEffect::Reload {
                text: "a,b\n".into()
            }
        ]
    );
    assert!(effects.contains(&DocumentEffect::Highlight));
    assert_eq!(document.path(), Some(Path::new("/tmp/x.csv")));
    assert_eq!(document.language(), &language("CSV"));
    assert_eq!(
        document.snapshot().cell_delimiter,
        language("CSV").delimiter()
    );
    assert_eq!(document.encoding(), TextEncoding::Utf8Bom);
    // CSV で行が CRLF、セルの中の改行がない: セルの中の既定は LF
    assert_eq!(
        document.line_endings(),
        DefaultLineEndings {
            line: LineEnding::Crlf,
            in_cell: LineEnding::Lf
        }
    );
    assert_eq!(document.changes(), Changes::Saved);
}

/// 読み直しで頼んだ置き換えのあとに届く最初の変化は、読み直しのもの（保存していない変更にしない）。
/// その次の変化からは、ふつうの編集
#[test]
fn text_change_from_reload_keeps_the_document_saved() {
    let mut document = from_file(
        "/tmp/a.txt",
        &loaded("abc", TextEncoding::Utf8, LineEnding::Lf),
    );
    document.handle(edited(1), &config());
    assert_eq!(document.changes(), Changes::Unsaved);
    document.handle(
        DocumentEvent::Loaded {
            path: PathBuf::from("/tmp/a.txt").into(),
            document: loaded("abc", TextEncoding::ShiftJis, LineEnding::Lf),
            language: language("Plain Text"),
            detected_before: Language::default(),
            disk: None,
            reading: ASKED,
        },
        &config(),
    );
    let version = document.generation();
    let effects = document.handle(edited(2), &config());
    assert_eq!(document.changes(), Changes::Saved);
    assert!(effects.contains(&DocumentEffect::Highlight));
    assert!(document.generation() > version, "テキストは変わった");
    document.handle(edited(3), &config());
    assert_eq!(document.changes(), Changes::Unsaved);
}

#[test]
fn detects_language_from_content_without_extension() {
    let document = from_file(
        "/tmp/run",
        &loaded("#!/bin/bash\necho", TextEncoding::Utf8, LineEnding::Lf),
    );
    assert_eq!(document.language(), &language("Shell"));
}

#[test]
fn save_as_detects_language() {
    let mut document = Document::untitled();
    document.handle(edited(1), &config());
    document.handle(
        DocumentEvent::Saved {
            path: PathBuf::from("/tmp/x.tsv").into(),
            revision: revision(1),
            encoding: TextEncoding::Utf8,
            original_line_endings: None,
            original_bytes: None,
            detected: language("TSV"),
            disk: None,
        },
        &config(),
    );
    assert_eq!(document.language(), &language("TSV"));
    assert_eq!(document.changes(), Changes::Saved);
    assert_eq!(
        document.title(&StringText::new("a\tb")).to_string(),
        "x.tsv"
    );
}

#[test]
fn view_options_are_per_tab_and_survive_config_reload() {
    let mut config = config();
    let mut document = Document::untitled();
    assert!(
        document.soft_wraps(&config),
        "既定は設定ファイルの soft_wrap"
    );
    assert_eq!(
        document.handle(
            DocumentEvent::SetOption(VimOption::Wrap, Toggle::Flip),
            &config
        ),
        [DocumentEffect::Persist]
    );
    assert!(!document.soft_wraps(&config));
    config.editor.soft_wrap = true;
    assert!(
        !document.soft_wraps(&config),
        "切り替えたタブは設定に従わない"
    );

    assert!(document.shows_line_numbers(&config));
    assert!(document.shows_invisibles(), "開いたタブではいつも見せる");
    document.handle(
        DocumentEvent::SetOption(VimOption::LineNumbers, Toggle::Off),
        &config,
    );
    document.handle(
        DocumentEvent::SetOption(VimOption::Invisibles, Toggle::Flip),
        &config,
    );
    assert!(!document.shows_line_numbers(&config));
    assert!(!document.shows_invisibles());
}

#[test]
fn tab_width_follows_the_config_until_set_for_the_tab() {
    let mut config = config();
    let mut document = Document::untitled();
    assert_eq!(document.tab_width(&config), TabWidth::DEFAULT);
    config.editor.tab_width = TabWidth::new(8).unwrap();
    assert_eq!(document.tab_width(&config), TabWidth::new(8).unwrap());
    let two = TabWidth::new(2).unwrap();
    assert_eq!(
        document.handle(DocumentEvent::SetTabWidth(two), &config),
        [DocumentEffect::Persist]
    );
    config.editor.tab_width = TabWidth::DEFAULT;
    assert_eq!(document.tab_width(&config), two, "設定を変えても保つ");
    // セッションから戻しても同じ
    let restored = Document::restore(document.snapshot(), "");
    assert_eq!(restored.tab_width(&config), two);
}

/// Vim の設定の字下げの幅は、このタブの幅（`:set ts` で決めたならその幅）
#[test]
fn vim_settings_take_the_tab_width_of_the_tab() {
    let config = config();
    let mut document = Document::untitled();
    assert_eq!(
        document
            .vim_settings(&config, Leader::default())
            .shift_width,
        TabWidth::DEFAULT
    );
    let two = TabWidth::new(2).unwrap();
    document.handle(DocumentEvent::SetTabWidth(two), &config);
    assert_eq!(
        document
            .vim_settings(&config, Leader::default())
            .shift_width,
        two
    );
}

/// 設定 `vim.label_jump` を切ったら、ラベルジャンプ（`gs`）の行を除いた表
#[test]
fn vim_settings_drop_label_jump_when_it_is_off() {
    let mut config = config();
    let document = Document::untitled();
    assert_eq!(
        document.vim_settings(&config, Leader::default()).bindings,
        keymap::VIM
    );
    config.vim.label_jump = false;
    assert_eq!(
        document.vim_settings(&config, Leader::default()).bindings,
        keymap::without_label_jump()
    );
}

/// Markdown のタブはリストを続ける。`o` `O` で続けるかは、設定 `vim.open_list_items` でも決まる
#[test]
fn vim_settings_open_list_items_follow_the_language_and_the_config() {
    let mut config = config();
    let mut document = Document::untitled();
    let settings = document.vim_settings(&config, Leader::default());
    assert_eq!(
        (settings.lists, settings.open_lists),
        (Lists::Off, Lists::Off)
    );
    document.handle(DocumentEvent::SetLanguage(language("Markdown")), &config);
    let settings = document.vim_settings(&config, Leader::default());
    assert_eq!(
        (settings.lists, settings.open_lists),
        (Lists::Markdown, Lists::Markdown)
    );
    config.vim.open_list_items = false;
    let settings = document.vim_settings(&config, Leader::default());
    assert_eq!(
        (settings.lists, settings.open_lists),
        (Lists::Markdown, Lists::Off)
    );
}

#[test]
fn language_menu_lists_csv_tsv_per_view_mode() {
    let languages = Languages::builtin();
    let labels: Vec<String> = LanguageChoice::all(&languages)
        .iter()
        .map(LanguageChoice::label)
        .collect();
    let at = labels.iter().position(|label| label == "CSV").unwrap();
    assert_eq!(
        labels[at..at + 4],
        ["CSV", "CSV (Text View)", "TSV", "TSV (Text View)"]
    );
    assert_eq!(labels.len(), languages.all().len() + 2);
    assert_eq!(LanguageChoice::of(&language("CSV"), true).label(), "CSV");
    assert_eq!(
        LanguageChoice::of(&language("CSV"), false).label(),
        "CSV (Text View)"
    );
    assert_eq!(LanguageChoice::of(&language("JSON"), true).label(), "JSON");
    for choice in LanguageChoice::all(&languages) {
        let table = choice.layout == BodyLayout::Table;
        assert_eq!(LanguageChoice::of(choice.language(), table), choice);
    }
}

#[test]
fn choose_language_and_view_from_menu() {
    let config = AppConfig::default();
    let mut document = Document::untitled();
    let choose = |document: &mut Document, name: &str, table| {
        document.handle(
            DocumentEvent::Choose(LanguageChoice::of(&language(name), table)),
            &config,
        )
    };
    let effects = choose(&mut document, "CSV", false);
    assert_eq!(document.language(), &language("CSV"));
    assert_eq!(
        document.table(&config),
        None,
        "CSV (Text View) はテキストで見せる"
    );
    assert!(effects.contains(&DocumentEffect::Highlight));
    let effects = choose(&mut document, "CSV", true);
    assert_eq!(document.table(&config), Some(Delimiter::Comma));
    assert!(!effects.contains(&DocumentEffect::Highlight), "言語は同じ");
    assert!(effects.contains(&DocumentEffect::Persist));
    assert_eq!(choose(&mut document, "CSV", true), []);
    // ほかの言語にしても、表にするかの切り替えは覚えておく
    choose(&mut document, "JSON", false);
    assert_eq!(document.table(&config), None);
    document.handle(DocumentEvent::SetLanguage(language("TSV")), &config);
    assert_eq!(document.table(&config), Some(Delimiter::Tab));
}

#[test]
fn reloaded_definition_replaces_the_language_and_highlights_again() {
    let config = AppConfig::default();
    let mut document = Document::untitled();
    document.handle(DocumentEvent::SetLanguage(language("Env")), &config);
    let reloaded = Languages::builtin().by_name("Env").unwrap();
    assert_eq!(
        document.handle(DocumentEvent::DefinitionReloaded(reloaded.clone()), &config),
        [DocumentEffect::Highlight]
    );
    assert!(document.language().same_definition(&reloaded));
    // 同じ定義をもう一度渡しても、何もしない
    assert_eq!(
        document.handle(DocumentEvent::DefinitionReloaded(reloaded), &config),
        []
    );
    // 別の言語の定義では、言語を変えない（言語を変えるのは SetLanguage）
    assert_eq!(
        document.handle(DocumentEvent::DefinitionReloaded(language("JSON")), &config),
        []
    );
    assert_eq!(document.language().name(), "Env");
}

/// CSV / TSV の折り返しの既定は `csv.soft_wrap`（既定は折り返さない）。タブで切り替えたものは設定に従わない
#[test]
fn csv_and_tsv_wrap_by_their_own_setting() {
    let mut config = AppConfig::default();
    assert!(config.editor.soft_wrap && !config.csv.soft_wrap);
    let mut document = Document::untitled();
    assert!(document.soft_wraps(&config));
    document.handle(DocumentEvent::SetLanguage(language("CSV")), &config);
    assert!(!document.soft_wraps(&config), "CSV は折り返さない");
    document.handle(DocumentEvent::SetLanguage(language("TSV")), &config);
    assert!(!document.soft_wraps(&config));
    config.csv.soft_wrap = true;
    assert!(document.soft_wraps(&config), "設定で折り返す");
    config.csv.soft_wrap = false;
    // 折り返しのボタン・`:set wrap` は、CSV の既定から切り替える
    document.handle(
        DocumentEvent::SetOption(VimOption::Wrap, Toggle::Flip),
        &config,
    );
    assert!(document.soft_wraps(&config));
    config.editor.soft_wrap = false;
    assert!(
        document.soft_wraps(&config),
        "切り替えたタブは設定に従わない"
    );
    document.handle(DocumentEvent::SetLanguage(language("JSON")), &config);
    assert!(document.soft_wraps(&config));
}

/// 差分の一覧は読み取り専用で、作るときに決めた折り返しを、設定を変えても保つ（`:set wrap` では変えられる）
#[test]
fn a_listing_is_read_only_and_keeps_the_wrap_it_was_made_with() {
    let mut config = AppConfig::default();
    for wrap in [true, false] {
        let mut document = Document::diff_listing(wrap, "a\n");
        assert_eq!(document.access(), Access::ReadOnly);
        assert_eq!(document.soft_wraps(&config), wrap);
        config.editor.soft_wrap = !config.editor.soft_wrap;
        assert_eq!(document.soft_wraps(&config), wrap, "設定には従わない");
        document.handle(
            DocumentEvent::SetOption(VimOption::Wrap, Toggle::Flip),
            &config,
        );
        assert_eq!(document.soft_wraps(&config), !wrap);
    }
}

// MARK: 大きいテキストは折り返さずに開く

/// ちょうど `bytes` バイトのテキスト（8 バイトの行の並び。端数は最後に足す）
fn text_of(bytes: usize) -> String {
    let mut text = "abcdefg\n".repeat(bytes / 8);
    text.push_str(&"x".repeat(bytes % 8));
    assert_eq!(text.len(), bytes);
    text
}

/// 設定が折り返すでも、開いたときのテキストが 1 MiB を超えるタブは折り返さない（1 MiB ちょうどは折り返す）。
/// CSV / TSV の設定（`csv.soft_wrap`）でも同じ
#[test]
fn a_text_over_the_limit_opens_without_wrapping() {
    let mut config = config();
    config.csv.soft_wrap = true;
    assert!(config.editor.soft_wrap);
    for path in ["/tmp/a.txt", "/tmp/a.csv"] {
        let at_the_limit = from_file(path, &decoded(&text_of(LARGE_TEXT_BYTES)));
        assert!(at_the_limit.soft_wraps(&config), "{path}");
        assert!(!at_the_limit.soft_wrap_off_for_size(&config), "{path}");
        let over_the_limit = from_file(path, &decoded(&text_of(LARGE_TEXT_BYTES + 1)));
        assert!(!over_the_limit.soft_wraps(&config), "{path}");
        assert!(over_the_limit.soft_wrap_off_for_size(&config), "{path}");
    }
    // 設定がもともと折り返さないなら、大きさのせいで折り返さないのではない
    config.editor.soft_wrap = false;
    let large = from_file("/tmp/a.txt", &decoded(&text_of(LARGE_TEXT_BYTES + 1)));
    assert!(!large.soft_wraps(&config));
    assert!(!large.soft_wrap_off_for_size(&config));
}

/// 開いたときのテキストが 1 MiB を超えるタブは、不可視文字を見せない（1 MiB ちょうどは見せる）。`:set list` で
/// 選べば見せ、セッションから戻しても残る
#[test]
fn a_text_over_the_limit_opens_without_invisibles() {
    let config = config();
    let at_the_limit = from_file("/tmp/a.txt", &decoded(&text_of(LARGE_TEXT_BYTES)));
    assert!(at_the_limit.shows_invisibles());
    let large = text_of(LARGE_TEXT_BYTES + 1);
    let mut document = from_file("/tmp/a.txt", &decoded(&large));
    assert!(!document.shows_invisibles());
    document.handle(
        DocumentEvent::SetOption(VimOption::Invisibles, Toggle::Flip),
        &config,
    );
    assert!(document.shows_invisibles());
    let restored = Document::restore(document.snapshot(), &large);
    assert!(restored.shows_invisibles());
}

/// このタブで選んだ折り返し（`:set wrap`・ボタン・メニュー・セッションに残ったもの）は、大きさより優先する
#[test]
fn wrapping_chosen_for_the_tab_wins_over_the_size() {
    let config = config();
    let large = text_of(LARGE_TEXT_BYTES + 1);
    for toggle in [Toggle::On, Toggle::Flip] {
        let mut document = from_file("/tmp/a.txt", &decoded(&large));
        document.handle(DocumentEvent::SetOption(VimOption::Wrap, toggle), &config);
        assert!(document.soft_wraps(&config), "{toggle:?}");
        assert!(!document.soft_wrap_off_for_size(&config));
        // セッションから戻しても、選んだものが残る
        let restored = Document::restore(document.snapshot(), &large);
        assert!(restored.soft_wraps(&config), "{toggle:?}");
        // 選び直せば切れる
        document.handle(
            DocumentEvent::SetOption(VimOption::Wrap, Toggle::Flip),
            &config,
        );
        assert!(!document.soft_wraps(&config));
    }
}

/// 編集や保存では、折り返しを決め直さない（決めるのは読んだときだけ。付帯情報は編集したテキストを受け取らないので、
/// 上限をまたいだかも知らない）
#[test]
fn editing_and_saving_keep_the_wrapping_decided_when_read() {
    let config = config();
    let saved = |document: &mut Document| {
        document.handle(
            DocumentEvent::Saved {
                path: PathBuf::from("/tmp/a.txt").into(),
                revision: revision(1),
                encoding: TextEncoding::Utf8,
                original_line_endings: None,
                original_bytes: None,
                detected: language("Plain Text"),
                disk: None,
            },
            &config,
        );
    };
    let mut small = from_file("/tmp/a.txt", &decoded("abc\n"));
    small.handle(edited(1), &config);
    saved(&mut small);
    assert!(
        small.soft_wraps(&config),
        "小さく開いたものは、編集して保存しても折り返す"
    );
    let mut large = from_file("/tmp/a.txt", &decoded(&text_of(LARGE_TEXT_BYTES + 1)));
    large.handle(edited(1), &config);
    saved(&mut large);
    assert!(
        !large.soft_wraps(&config),
        "大きく開いたものは、編集して保存しても折り返さない"
    );
}

/// 読み直す（文字コードを指定して開き直す・`:e!`）・セッションから戻すたびに、そのときのテキストで決め直す
#[test]
fn reading_again_decides_the_size_again() {
    let config = config();
    let reload = |document: &mut Document, text: &str| {
        document.handle(
            DocumentEvent::Loaded {
                path: PathBuf::from("/tmp/a.txt").into(),
                document: decoded(text),
                language: language("Plain Text"),
                detected_before: Language::default(),
                disk: None,
                reading: ASKED,
            },
            &config,
        );
    };
    let (small, large) = ("abc\n", text_of(LARGE_TEXT_BYTES + 1));
    let mut document = from_file("/tmp/a.txt", &decoded(&large));
    assert!(!document.soft_wraps(&config));
    reload(&mut document, small);
    assert!(document.soft_wraps(&config));
    reload(&mut document, &large);
    assert!(!document.soft_wraps(&config));
    // 戻すときは、戻したテキスト（読み直したもの・セッションに残したもの）の大きさ
    assert!(Document::restore(document.snapshot(), small).soft_wraps(&config));
    let untitled = Document::untitled().snapshot();
    assert!(!Document::restore(untitled, &large).soft_wraps(&config));
}

/// 読み直して折り返さなくなるときだけ、テキストを置き換える前に折り返しを切ってもらう（`TurnOffSoftWrap` を `Reload` の前に）。
/// 大きいテキストを読んだときのほか、言語が変わって従う設定が変わったときも。折り返したままのとき・折り返すように
/// なるとき（入れるのは置き換えたあとの Shell）・もともと折り返さないときは頼まない
#[test]
fn reading_again_turns_off_soft_wrap_before_the_text_is_replaced_only_when_the_wrapping_ends() {
    let config = config();
    let reload = |document: &mut Document, path: &str, text: &str| {
        let effects = document.handle(
            DocumentEvent::Loaded {
                path: PathBuf::from(path).into(),
                document: decoded(text),
                language: Languages::builtin().detect(path, text),
                detected_before: Language::default(),
                disk: None,
                reading: ASKED,
            },
            &config,
        );
        let reload = effects
            .iter()
            .position(|effect| matches!(effect, DocumentEffect::Reload { .. }))
            .expect("読み直しの置き換えがある");
        let turn_off = effects
            .iter()
            .position(|effect| *effect == DocumentEffect::TurnOffSoftWrap);
        if let Some(turn_off) = turn_off {
            assert!(turn_off < reload, "置き換える前に切る: {effects:?}");
        }
        turn_off.is_some()
    };
    let (small, large) = ("abc\n", text_of(LARGE_TEXT_BYTES + 1));
    let mut document = from_file("/tmp/a.txt", &decoded(small));
    assert!(
        !reload(&mut document, "/tmp/a.txt", small),
        "折り返したまま"
    );
    assert!(reload(&mut document, "/tmp/a.txt", &large), "大きくなった");
    assert!(
        !reload(&mut document, "/tmp/a.txt", &large),
        "もう切れている"
    );
    assert!(
        !reload(&mut document, "/tmp/a.txt", small),
        "折り返すようになる"
    );
    // 言語が変わって、CSV の設定（既定は折り返さない）に従うようになった
    assert!(!config.csv.soft_wrap);
    assert!(reload(&mut document, "/tmp/a.csv", small));
    // このタブで選んだ折り返しは、大きくなっても続く
    let mut chosen = from_file("/tmp/a.txt", &decoded(small));
    chosen.handle(
        DocumentEvent::SetOption(VimOption::Wrap, Toggle::On),
        &config,
    );
    assert!(!reload(&mut chosen, "/tmp/a.txt", &large));
}

/// 読み直して色付けをやめるとき（大きくなった）だけ、テキストを置き換える前に色付けを合わせてもらう（`Highlight` を
/// `Reload` の前に）。色を付けたまま置き換えると、エディタコンポーネントは新しい全文を解析する。色付けを続けるとき・
/// 始めるとき（小さくなった）・もともと付けないときは、今までどおり置き換えたあと（先に合わせると、色付けを始める
/// ときに今の全文を解析する）
#[test]
fn reading_again_turns_off_highlighting_before_the_text_is_replaced_only_when_it_ends() {
    let config = config();
    // 置き換えの前に色付けを合わせてもらうか（色付けは、置き換えの前か後のどちらか 1 回だけ頼む）
    let reload = |document: &mut Document, text: &str| {
        let path = "/tmp/a.rs";
        let effects = document.handle(
            DocumentEvent::Loaded {
                path: PathBuf::from(path).into(),
                document: decoded(text),
                language: Languages::builtin().detect(path, text),
                detected_before: document.language().clone(),
                disk: None,
                reading: ASKED,
            },
            &config,
        );
        let position = |wanted: fn(&DocumentEffect) -> bool| {
            let found: Vec<usize> = (0..effects.len())
                .filter(|&at| wanted(&effects[at]))
                .collect();
            assert_eq!(found.len(), 1, "{effects:?}");
            found[0]
        };
        let reload = position(|effect| matches!(effect, DocumentEffect::Reload { .. }));
        let highlight = position(|effect| *effect == DocumentEffect::Highlight);
        highlight < reload
    };
    let small = "fn f() {}\n";
    let large = format!("{small}{}", text_of(LARGE_TEXT_BYTES + 1));
    let mut document = from_file("/tmp/a.rs", &decoded(small));
    assert!(document.highlights());
    assert!(!reload(&mut document, small), "付けたまま");
    assert!(reload(&mut document, &large), "大きくなった");
    assert!(!document.highlights());
    assert!(!reload(&mut document, &large), "もう切れている");
    assert!(!reload(&mut document, small), "付けるようになる");
    assert!(document.highlights());
    // このタブで選んだ色付けは、大きくなっても続く
    document.handle(
        DocumentEvent::SetOption(VimOption::Highlight, Toggle::On),
        &config,
    );
    assert!(!reload(&mut document, &large));
    assert!(document.highlights());
}

/// 大きいテキストに、あとから折り返しを入れるときだけ先に知らせる（エディタコンポーネントがまだ折り返しておらず、
/// このタブは折り返す）。普通の大きさ・折り返しを切るとき・もう折り返しているときは知らせない
#[test]
fn wrapping_a_large_text_later_is_noticed_first() {
    let config = config();
    let wrap = |document: &mut Document, toggle: Toggle| {
        document.handle(DocumentEvent::SetOption(VimOption::Wrap, toggle), &config);
    };
    let large = text_of(LARGE_TEXT_BYTES + 1);
    let mut document = from_file("/tmp/a.txt", &decoded(&large));
    let size = TextSize::Large;
    // 開いたときは折り返さない（エディタコンポーネントも折り返していない）ので、知らせることはない
    assert_eq!(document.soft_wrap_notice(false, &config, size), None);
    wrap(&mut document, Toggle::On);
    assert_eq!(
        document.soft_wrap_notice(false, &config, size),
        Some(DocumentNotice::SlowSoftWrap)
    );
    assert_eq!(
        document.soft_wrap_notice(true, &config, size),
        None,
        "もう折り返している"
    );
    wrap(&mut document, Toggle::Off);
    assert_eq!(
        document.soft_wrap_notice(false, &config, size),
        None,
        "切るとき"
    );
    // 1 MiB ちょうどは普通の大きさ
    let ordinary_text = text_of(LARGE_TEXT_BYTES);
    let mut ordinary = from_file("/tmp/a.txt", &decoded(&ordinary_text));
    wrap(&mut ordinary, Toggle::Off);
    wrap(&mut ordinary, Toggle::On);
    assert_eq!(
        ordinary.soft_wrap_notice(false, &config, TextSize::of(&ordinary_text)),
        None
    );
    // 差分の一覧も同じ
    let listing = Document::diff_listing(true, &large);
    assert_eq!(
        listing.soft_wrap_notice(false, &config, size),
        Some(DocumentNotice::SlowSoftWrap)
    );
    // 大きさで折り返さないのではないので、差分の一覧はログに書かない
    assert!(!Document::diff_listing(false, &large).soft_wrap_off_for_size(&config));
}

/// 先に知らせるかは、開いたときの重さでなく今のテキストの大きさで決める: 小さく開いた無題のタブに大きいテキストを
/// 貼ってから折り返すときも知らせ、大きく開いたタブを小さくしてから折り返すときは知らせない
#[test]
fn wrapping_notice_follows_the_current_size() {
    let config = config();
    let wrap = |document: &mut Document, toggle: Toggle| {
        document.handle(DocumentEvent::SetOption(VimOption::Wrap, toggle), &config);
    };
    let mut untitled = Document::untitled();
    wrap(&mut untitled, Toggle::Off);
    wrap(&mut untitled, Toggle::On);
    assert_eq!(
        untitled.soft_wrap_notice(false, &config, TextSize::Large),
        Some(DocumentNotice::SlowSoftWrap)
    );
    let mut large = from_file("/tmp/a.txt", &decoded(&text_of(LARGE_TEXT_BYTES + 1)));
    wrap(&mut large, Toggle::On);
    assert_eq!(
        large.soft_wrap_notice(false, &config, TextSize::Ordinary),
        None
    );
}

// MARK: 大きいテキストは色を付けずに開く

/// 開いたときのテキストが 1 MiB を超えるタブは、色を付けない（1 MiB ちょうどは付ける）。`:set syntax` / `nosyntax` /
/// `syntax!` で、このタブだけ選び直せる
#[test]
fn a_large_text_opens_without_highlighting_until_set_syntax() {
    let config = config();
    let set = |document: &mut Document, toggle: Toggle| {
        document.handle(
            DocumentEvent::SetOption(VimOption::Highlight, toggle),
            &config,
        )
    };
    let at_the_limit = from_file("/tmp/a.rs", &decoded(&text_of(LARGE_TEXT_BYTES)));
    assert!(at_the_limit.highlights());
    let mut large = from_file("/tmp/a.rs", &decoded(&text_of(LARGE_TEXT_BYTES + 1)));
    assert!(!large.highlights());
    // 色付けをやり直してもらい、セッションに書き出してもらう
    assert_eq!(
        set(&mut large, Toggle::On),
        vec![DocumentEffect::Highlight, DocumentEffect::Persist]
    );
    assert!(large.highlights());
    set(&mut large, Toggle::Off);
    assert!(!large.highlights());
    set(&mut large, Toggle::Flip);
    assert!(large.highlights());
    set(&mut large, Toggle::Flip);
    assert!(!large.highlights());
    // 普通の大きさでも切れる
    let mut small = from_file("/tmp/a.rs", &decoded("fn f() {}\n"));
    assert!(small.highlights());
    set(&mut small, Toggle::Flip);
    assert!(!small.highlights());
}

/// 色付けの選び直しは付帯情報に入り（セッションに残す）、戻したタブにも当たる。選び直していなければ、戻した
/// テキストの重さで決める
#[test]
fn the_highlight_choice_is_kept_in_the_snapshot() {
    let config = config();
    let set = |document: &mut Document, toggle: Toggle| {
        document.handle(
            DocumentEvent::SetOption(VimOption::Highlight, toggle),
            &config,
        );
    };
    let large_text = text_of(LARGE_TEXT_BYTES + 1);
    let mut large = from_file("/tmp/a.rs", &decoded(&large_text));
    set(&mut large, Toggle::On);
    assert_eq!(large.snapshot().options.highlight, Override::On);
    assert!(Document::restore(large.snapshot(), &large_text).highlights());
    let small_text = "fn f() {}\n";
    let mut small = from_file("/tmp/a.rs", &decoded(small_text));
    set(&mut small, Toggle::Off);
    assert_eq!(small.snapshot().options.highlight, Override::Off);
    assert!(!Document::restore(small.snapshot(), small_text).highlights());
    let untouched = from_file("/tmp/a.rs", &decoded(&large_text));
    assert_eq!(
        untouched.snapshot().options.highlight,
        Override::FollowConfig
    );
    assert!(!Document::restore(untouched.snapshot(), &large_text).highlights());
    assert!(Document::restore(untouched.snapshot(), small_text).highlights());
}

/// CSV / TSV の列の色は、見えている行だけに付けるので、大きくても切らない。`:set nosyntax` で選べば切る
#[test]
fn columns_are_colored_even_in_a_large_csv() {
    let config = config();
    let mut csv = from_file("/tmp/a.csv", &decoded(&text_of(LARGE_TEXT_BYTES + 1)));
    assert!(csv.highlights());
    csv.handle(
        DocumentEvent::SetOption(VimOption::Highlight, Toggle::Off),
        &config,
    );
    assert!(!csv.highlights());
}

/// 固定長のレコードの項目の色も、見えている行だけに付けるので、大きくても切らない。`:set nosyntax` で選べば切る
#[test]
fn record_fields_are_colored_even_in_a_large_text() {
    let config = config();
    let mut languages = Languages::builtin();
    languages.add(
        crate::syntax::LanguageDefinition::parse(
            "name = \"Sample Records\"\nextensions = [\"rec\"]\n[records]\nwidth = 40\nencoding = \"Shift_JIS\"\n",
        )
        .unwrap(),
    );
    let large = decoded(&text_of(LARGE_TEXT_BYTES + 1));
    let mut records = Document::from_file(
        PathBuf::from("/tmp/a.rec"),
        &large,
        languages.detect("/tmp/a.rec", &large.text),
        KnownDisk::Unknown,
    );
    assert_eq!(records.language().name(), "Sample Records");
    assert!(records.highlights());
    records.handle(
        DocumentEvent::SetOption(VimOption::Highlight, Toggle::Off),
        &config,
    );
    assert!(!records.highlights());
}

// MARK: 項目の伏せ字

/// 作り話の固定長のレコードの言語。`masked` なら 1–4 桁目が伏せる項目（`name` を変えると別の言語）
fn sample_members(name: &str, masked: bool) -> Language {
    let (top, field) = if masked {
        ("sensitive = true\n", ", sensitive = true")
    } else {
        ("", "")
    };
    let mut languages = Languages::builtin();
    languages.add(
        crate::syntax::LanguageDefinition::parse(&format!(
            "name = \"{name}\"\n{top}[records]\nwidth = 8\nencoding = \"Shift_JIS\"\n\
             [[records.kind]]\nname = \"Member\"\n\
             fields = [{{ name = \"Pin\", at = 1, len = 4{field} }}]\n"
        ))
        .unwrap(),
    );
    languages.by_name(name).unwrap()
}

/// 項目の伏せ字はタブごとで、既定は伏せる。`:set mask` / `nomask` / `mask!` で切り替え、描き直しだけを頼む
/// （セッションに書き出さない。戻したタブ・新しいタブは伏せる）。同じ言語を選び直しても保つ（別の言語へ替えたときは
/// 下の `..._masks_fields_again`）。伏せる項目のない言語では、変えずに知らせるだけ
#[test]
fn masking_is_per_tab_and_not_persisted() {
    let config = config();
    let set = |document: &mut Document, toggle: Toggle| {
        document.handle(DocumentEvent::SetOption(VimOption::Mask, toggle), &config)
    };
    let choose = |document: &mut Document, language: &Language| {
        document.handle(
            DocumentEvent::Choose(LanguageChoice::of(language, false)),
            &config,
        );
    };
    let mut document = Document::untitled();
    choose(&mut document, &sample_members("Sample Members", true));
    assert_eq!(document.field_masking(), FieldMasking::Masked);
    assert!(document.masks_fields());
    // 3 通り。変わったときだけ描き直してもらい、書き出しは頼まない
    assert_eq!(
        set(&mut document, Toggle::Off),
        vec![DocumentEffect::Highlight]
    );
    assert_eq!(document.field_masking(), FieldMasking::Unmasked);
    assert!(!document.masks_fields());
    assert_eq!(set(&mut document, Toggle::Off), Vec::new());
    assert_eq!(
        set(&mut document, Toggle::On),
        vec![DocumentEffect::Highlight]
    );
    assert_eq!(document.field_masking(), FieldMasking::Masked);
    assert_eq!(set(&mut document, Toggle::On), Vec::new());
    assert_eq!(
        set(&mut document, Toggle::Flip),
        vec![DocumentEffect::Highlight]
    );
    assert_eq!(document.field_masking(), FieldMasking::Unmasked);
    assert_eq!(
        set(&mut document, Toggle::Flip),
        vec![DocumentEffect::Highlight]
    );
    assert_eq!(document.field_masking(), FieldMasking::Masked);
    set(&mut document, Toggle::Off);
    // 戻したタブは伏せる（付帯情報に欄がない）
    let restored = Document::restore(document.snapshot(), "");
    assert_eq!(restored.field_masking(), FieldMasking::Masked);
    assert!(restored.masks_fields());
    // 同じ言語を選び直しても保つ（読み直した同じ名前の定義でも）
    choose(&mut document, &sample_members("Sample Members", true));
    assert_eq!(document.field_masking(), FieldMasking::Unmasked);
    document.handle(
        DocumentEvent::DefinitionReloaded(sample_members("Sample Members", true)),
        &config,
    );
    assert_eq!(document.field_masking(), FieldMasking::Unmasked);
    // 伏せる項目のない言語では、変えずに知らせるだけ（レコードでない言語も、伏せる項目のないレコードも）
    for language in [Language::default(), sample_members("Plain Members", false)] {
        let mut plain = Document::untitled();
        choose(&mut plain, &language);
        for toggle in [Toggle::On, Toggle::Off, Toggle::Flip] {
            assert_eq!(
                set(&mut plain, toggle),
                vec![DocumentEffect::Notify(DocumentNotice::NoMaskedFields)]
            );
            assert_eq!(plain.field_masking(), FieldMasking::Masked);
            assert!(!plain.masks_fields());
        }
    }
    assert!(!DocumentNotice::NoMaskedFields.is_error());
}

/// 伏せる項目のある言語で、伏せ字を「見せる」にしたファイルのタブ（ファイルが機微な定義に当たったタブ）
fn unmasked_members_file() -> Document {
    let mut document = Document::from_file(
        PathBuf::from("/tmp/members.dat"),
        &loaded("12345678\n", TextEncoding::ShiftJis, LineEnding::Lf),
        sample_members("Sample Members", true),
        KnownDisk::Unknown,
    );
    document.handle(
        DocumentEvent::SetOption(VimOption::Mask, Toggle::Off),
        &config(),
    );
    assert_eq!(document.field_masking(), FieldMasking::Unmasked);
    document
}

/// 伏せる項目のある言語を手で選び、伏せ字を「見せる」にした無題のタブ（言語を選び直せば替わる）
fn unmasked_members_untitled() -> Document {
    let mut document = Document::untitled();
    let members = sample_members("Sample Members", true);
    document.handle(
        DocumentEvent::Choose(LanguageChoice::of(&members, false)),
        &config(),
    );
    document.handle(
        DocumentEvent::SetOption(VimOption::Mask, Toggle::Off),
        &config(),
    );
    assert_eq!(document.field_masking(), FieldMasking::Unmasked);
    document
}

/// 見せたまま、言語のメニューで伏せる項目のある別の言語を選ぶと、伏せに戻す（見せたのは前の定義の項目なので）
#[test]
fn choosing_another_language_masks_fields_again() {
    let mut document = unmasked_members_untitled();
    let other = sample_members("Other Members", true);
    document.handle(
        DocumentEvent::Choose(LanguageChoice::of(&other, false)),
        &config(),
    );
    assert_eq!(document.language(), &other);
    assert!(document.masks_fields());
}

/// 見せたまま、ほかの入口（`:set filetype` など）で伏せる項目のある別の言語にしても、伏せに戻す
#[test]
fn setting_another_language_masks_fields_again() {
    let mut document = unmasked_members_untitled();
    let other = sample_members("Other Members", true);
    document.handle(DocumentEvent::SetLanguage(other.clone()), &config());
    assert_eq!(document.language(), &other);
    assert!(document.masks_fields());
}

/// 見せたまま読み直して、中身が伏せる項目のある別の言語に当たったら、伏せに戻す
#[test]
fn reading_content_of_another_language_masks_fields_again() {
    let mut document = unmasked_members_file();
    let other = sample_members("Other Members", true);
    document.handle(
        DocumentEvent::Loaded {
            path: PathBuf::from("/tmp/members.dat").into(),
            document: loaded("12345678\n", TextEncoding::ShiftJis, LineEnding::Lf),
            language: other.clone(),
            detected_before: sample_members("Sample Members", true),
            disk: None,
            reading: ASKED,
        },
        &config(),
    );
    assert_eq!(document.language(), &other);
    assert!(document.masks_fields());
}

/// 見せたまま、Shell が引き直した言語が伏せる項目のある別の機微な言語なら、伏せに戻す
#[test]
fn a_redetected_language_masks_fields_again() {
    let mut document = unmasked_members_file();
    let other = sample_members("Other Members", true);
    document.handle(DocumentEvent::Redetected(other.clone()), &config());
    assert_eq!(document.language(), &other);
    assert!(document.masks_fields());
}

/// 見せたまま、伏せる項目のある別の機微な言語に当たる名前で保存したら、伏せに戻す
#[test]
fn saving_under_another_language_masks_fields_again() {
    let mut document = unmasked_members_file();
    let other = sample_members("Other Members", true);
    document.handle(saved_as("/tmp/members.other", other.clone()), &config());
    assert_eq!(document.language(), &other);
    assert!(document.masks_fields());
}

/// 色付けは、読み直す・セッションから戻すたびに、そのときのテキストの大きさで決め直す。このタブで選んだものは、
/// 読み直しても保ち、セッションにも残す（戻したタブにも当たる）
#[test]
fn highlighting_is_decided_again_when_read() {
    let config = config();
    let reload = |document: &mut Document, text: &str| {
        document.handle(
            DocumentEvent::Loaded {
                path: PathBuf::from("/tmp/a.rs").into(),
                document: decoded(text),
                language: language("Rust"),
                detected_before: language("Rust"),
                disk: None,
                reading: ASKED,
            },
            &config,
        )
    };
    let (small, large) = ("fn f() {}\n", text_of(LARGE_TEXT_BYTES + 1));
    let mut document = from_file("/tmp/a.rs", &decoded(small));
    reload(&mut document, &large);
    assert!(!document.highlights());
    reload(&mut document, small);
    assert!(document.highlights());
    document.handle(
        DocumentEvent::SetOption(VimOption::Highlight, Toggle::On),
        &config,
    );
    reload(&mut document, &large);
    assert!(document.highlights(), "このタブで選んだものは保つ");
    let restored = Document::restore(document.snapshot(), &large);
    assert!(restored.highlights(), "選んだものはセッションに残る");
    assert!(Document::restore(document.snapshot(), small).highlights());
}

// MARK: 重いテキストを開いたときの知らせ

/// 大きいテキストを開いたら、折り返し・不可視文字・色付けを切ったと知らせる（戻し方はキーの流儀で書き分ける）。
/// 普通の大きさ・このタブで全部を選び直したタブ・zz が作った読むだけのタブ（差分の一覧）には知らせない
#[test]
fn opening_a_large_text_tells_what_is_off() {
    let mut config = config();
    let large = text_of(LARGE_TEXT_BYTES + 1);
    let document = from_file("/tmp/a.rs", &decoded(&large));
    for keymap in [KeyStyle::Vim, KeyStyle::Plain] {
        config.keymap = keymap;
        assert_eq!(
            document.opening_notice(&config),
            Some(DocumentNotice::LargeText(ALL_OFF, keymap))
        );
    }
    let at_the_limit = from_file("/tmp/a.rs", &decoded(&text_of(LARGE_TEXT_BYTES)));
    assert_eq!(at_the_limit.opening_notice(&config), None);
    // 1 つでも大きさのせいで切っていれば知らせる
    let mut chosen = from_file("/tmp/a.rs", &decoded(&large));
    for option in [VimOption::Wrap, VimOption::Invisibles, VimOption::Highlight] {
        assert!(chosen.opening_notice(&config).is_some(), "{option:?}");
        chosen.handle(DocumentEvent::SetOption(option, Toggle::On), &config);
    }
    assert_eq!(chosen.opening_notice(&config), None);
    assert_eq!(
        Document::diff_listing(false, &large).opening_notice(&config),
        None
    );
}

/// 読み直して重くなったら、開いたときと同じ知らせを、ほかの知らせ（読み直した）より後に出す。重さが変わらない・
/// 軽くなったときは出さない
#[test]
fn reading_a_heavier_text_again_tells_what_is_off() {
    let config = config();
    let reload = |document: &mut Document, text: &str| {
        document.handle(
            DocumentEvent::Loaded {
                path: PathBuf::from("/tmp/a.txt").into(),
                document: decoded(text),
                language: language("Plain Text"),
                detected_before: language("Plain Text"),
                disk: None,
                reading: Reading::ChangedElsewhere {
                    cursor: KeptCursor {
                        line: 0,
                        byte: 0,
                        keeping: CursorKeeping::VimOnChar,
                    },
                },
            },
            &config,
        )
    };
    let notices = |effects: Vec<DocumentEffect>| {
        effects
            .into_iter()
            .filter_map(|effect| match effect {
                DocumentEffect::Notify(notice) => Some(notice),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let (small, large) = ("abc\n", text_of(LARGE_TEXT_BYTES + 1));
    let mut document = from_file("/tmp/a.txt", &decoded(small));
    assert_eq!(
        notices(reload(&mut document, &large)),
        [
            DocumentNotice::Reloaded,
            DocumentNotice::LargeText(
                TurnedOff {
                    highlight: false,
                    ..ALL_OFF
                },
                config.keymap
            )
        ]
    );
    assert_eq!(
        notices(reload(&mut document, &large)),
        [DocumentNotice::Reloaded]
    );
    assert_eq!(
        notices(reload(&mut document, small)),
        [DocumentNotice::Reloaded]
    );
    // 長い行ができたときも重くなった
    let long = format!("{}\n", "x".repeat(crate::layout::LONG_LINE_BYTES + 1));
    assert_eq!(
        notices(reload(&mut document, &long)),
        [
            DocumentNotice::Reloaded,
            DocumentNotice::LongLine(config.keymap)
        ]
    );
}

// MARK: 長い行のあるテキストは折り返さずに開く

/// `bytes` バイトの 1 行（改行は数えない）を、短い行で挟んだテキスト
/// 大きいので、折り返し・不可視文字・色付けのどれも切った
const ALL_OFF: TurnedOff = TurnedOff {
    soft_wrap: true,
    invisibles: true,
    highlight: true,
};

fn with_a_line_of(bytes: usize) -> String {
    format!("[\n{}\n]\n", "x".repeat(bytes))
}

/// いちばん長い行が 64 KiB を超えるテキストは、1 MiB 未満でも、設定が折り返すでも折り返さない（64 KiB ちょうどは
/// 折り返す）。CSV / TSV の設定（`csv.soft_wrap`）でも同じ。不可視文字と色付けは大きさだけで決める（切らない）
#[test]
fn a_text_with_a_long_line_opens_without_wrapping() {
    use crate::layout::LONG_LINE_BYTES;

    let mut config = config();
    config.csv.soft_wrap = true;
    for path in ["/tmp/a.json", "/tmp/a.csv"] {
        let at_the_limit = from_file(path, &decoded(&with_a_line_of(LONG_LINE_BYTES)));
        assert!(at_the_limit.soft_wraps(&config), "{path}");
        assert!(!at_the_limit.soft_wrap_off_for_size(&config), "{path}");
        let long = from_file(path, &decoded(&with_a_line_of(LONG_LINE_BYTES + 1)));
        assert!(!long.soft_wraps(&config), "{path}");
        assert!(long.soft_wrap_off_for_size(&config), "{path}");
        assert!(long.shows_invisibles(), "{path}");
        assert!(long.highlights(), "{path}");
    }
    // `:set wrap` で選べば折り返し、セッションから戻しても残る
    let text = with_a_line_of(LONG_LINE_BYTES + 1);
    let mut document = from_file("/tmp/a.json", &decoded(&text));
    document.handle(
        DocumentEvent::SetOption(VimOption::Wrap, Toggle::Flip),
        &config,
    );
    assert!(document.soft_wraps(&config));
    assert!(!document.soft_wrap_off_for_size(&config));
    assert!(Document::restore(document.snapshot(), &text).soft_wraps(&config));
    // 戻したタブも、戻したテキストの行の長さで決める
    let untitled = Document::untitled().snapshot();
    assert!(!Document::restore(untitled, &text).soft_wraps(&config));
}

/// 長い行のあるテキストを開いたら、折り返しを切ったことと戻し方を知らせる。JSON の言語でも同じ（整形は勧めない）。
/// 大きくもあれば、長い行の知らせだけを出す（大きいほうはログに書く）。折り返しているなら（このタブで選んだ）
/// 長い行の知らせは出さない
#[test]
fn opening_a_text_with_a_long_line_tells_how_to_wrap() {
    use crate::layout::LONG_LINE_BYTES;

    let mut config = config();
    let long = with_a_line_of(LONG_LINE_BYTES + 1);
    for keymap in [KeyStyle::Vim, KeyStyle::Plain] {
        config.keymap = keymap;
        let text = from_file("/tmp/a.txt", &decoded(&long));
        assert_eq!(
            text.opening_notice(&config),
            Some(DocumentNotice::LongLine(keymap))
        );
        let json = from_file("/tmp/a.json", &decoded(&long));
        assert_eq!(
            json.opening_notice(&config),
            Some(DocumentNotice::LongLine(keymap))
        );
    }
    let large_and_long = format!("{long}{}", text_of(LARGE_TEXT_BYTES));
    let document = from_file("/tmp/a.txt", &decoded(&large_and_long));
    assert_eq!(
        document.opening_notice(&config),
        Some(DocumentNotice::LongLine(config.keymap))
    );
    let mut wrapped = from_file("/tmp/a.txt", &decoded(&long));
    wrapped.handle(
        DocumentEvent::SetOption(VimOption::Wrap, Toggle::On),
        &config,
    );
    assert_eq!(wrapped.opening_notice(&config), None);
    let mut wrapped_large = from_file("/tmp/a.rs", &decoded(&large_and_long));
    wrapped_large.handle(
        DocumentEvent::SetOption(VimOption::Wrap, Toggle::On),
        &config,
    );
    assert_eq!(
        wrapped_large.opening_notice(&config),
        Some(DocumentNotice::LargeText(
            TurnedOff {
                soft_wrap: false,
                ..ALL_OFF
            },
            config.keymap
        )),
        "大きいので切ったもの（不可視文字・色付け）を知らせる"
    );
    // 設定でもともと折り返さないなら、長い行があっても切ったものはない
    let mut unwrapped = config.clone();
    unwrapped.editor.soft_wrap = false;
    assert_eq!(
        from_file("/tmp/a.txt", &decoded(&long)).opening_notice(&unwrapped),
        None
    );
}

/// 大きいテキストの知らせは、大きいので切ったものだけを挙げる（CSV / TSV の列の色は切らず、プレーンテキストには
/// 色がないので色付けを挙げない・設定でもともと折り返さないなら折り返しを挙げない・このタブで選び直したものは
/// 挙げない）。文もそれに合わせる
#[test]
fn the_large_text_notice_names_only_what_was_turned_off() {
    let large = text_of(LARGE_TEXT_BYTES + 1);
    let mut config = config();
    config.csv.soft_wrap = true;
    let off = |path: &str, config: &AppConfig| {
        let notice = from_file(path, &decoded(&large)).opening_notice(config);
        let Some(DocumentNotice::LargeText(off, _)) = notice else {
            unreachable!("{path}: {notice:?}");
        };
        off
    };
    assert_eq!(off("/tmp/a.rs", &config), ALL_OFF);
    let nothing_to_color = TurnedOff {
        highlight: false,
        ..ALL_OFF
    };
    assert_eq!(
        off("/tmp/a.txt", &config),
        nothing_to_color,
        "プレーンテキストに色はない"
    );
    let csv = TurnedOff {
        highlight: false,
        ..ALL_OFF
    };
    assert_eq!(off("/tmp/a.csv", &config), csv);
    let message = DocumentNotice::LargeText(csv, KeyStyle::Vim)
        .message()
        .to_string();
    assert!(!message.contains("syntax"), "{message}");
    let mut unwrapped = config.clone();
    unwrapped.editor.soft_wrap = false;
    unwrapped.csv.soft_wrap = false;
    assert_eq!(
        off("/tmp/a.rs", &unwrapped),
        TurnedOff {
            soft_wrap: false,
            ..ALL_OFF
        }
    );
    assert_eq!(
        off("/tmp/a.csv", &unwrapped),
        TurnedOff {
            invisibles: true,
            ..TurnedOff::default()
        }
    );
    // 選び直して読み直した（重さは変わらない）なら、選び直したものは挙げない
    let mut chosen = from_file("/tmp/a.rs", &decoded(&large));
    chosen.handle(
        DocumentEvent::SetOption(VimOption::Wrap, Toggle::On),
        &config,
    );
    assert_eq!(
        chosen.opening_notice(&config),
        Some(DocumentNotice::LargeText(
            TurnedOff {
                soft_wrap: false,
                ..ALL_OFF
            },
            config.keymap
        ))
    );
}

/// 文はどの組み合わせでも、挙げたものと戻し方だけを書く（Vim なら `:set`、使わないならパレットの項目）
#[test]
fn the_large_text_notice_says_what_it_names() {
    let parts = [
        ("soft wrap", ":set wrap", "Toggle Soft Wrap"),
        ("invisibles", ":set list", "Toggle Invisibles"),
        (
            "syntax highlighting",
            ":set syntax",
            "Toggle Syntax Highlighting",
        ),
    ];
    for bits in 1..8_u8 {
        let off = TurnedOff {
            soft_wrap: bits & 1 != 0,
            invisibles: bits & 2 != 0,
            highlight: bits & 4 != 0,
        };
        let named = [off.soft_wrap, off.invisibles, off.highlight];
        let vim = DocumentNotice::LargeText(off, KeyStyle::Vim)
            .message()
            .to_string();
        let plain = DocumentNotice::LargeText(off, KeyStyle::Plain)
            .message()
            .to_string();
        for ((name, set, item), named) in parts.iter().zip(named) {
            assert_eq!(vim.contains(name), named, "{vim}");
            assert_eq!(vim.contains(set), named, "{vim}");
            assert_eq!(plain.contains(name), named, "{plain}");
            assert_eq!(plain.contains(item), named, "{plain}");
        }
    }
}

#[test]
fn table_view_only_for_csv_and_tsv() {
    let mut config = AppConfig::default();
    config.csv.table = false;
    let mut document = Document::untitled();
    let flip = DocumentEvent::SetOption(VimOption::Table, Toggle::Flip);
    assert_eq!(document.table(&config), None);
    document.handle(DocumentEvent::SetLanguage(language("CSV")), &config);
    assert_eq!(
        document.table(&config),
        None,
        "既定は設定ファイルの csv.table"
    );
    document.handle(flip.clone(), &config);
    assert_eq!(document.table(&config), Some(Delimiter::Comma));
    document.handle(DocumentEvent::SetLanguage(language("TSV")), &config);
    assert_eq!(document.table(&config), Some(Delimiter::Tab));
    // CSV / TSV でなければ、表にする設定でもテキストで見せる
    document.handle(DocumentEvent::SetLanguage(language("JSON")), &config);
    assert_eq!(document.table(&config), None);
    // 設定ファイルで表にしていても、このタブで切り替えたものを保つ
    config.csv.table = true;
    let mut other = Document::untitled();
    other.handle(DocumentEvent::SetLanguage(language("CSV")), &config);
    assert_eq!(other.table(&config), Some(Delimiter::Comma));
    other.handle(flip, &config);
    assert_eq!(other.table(&config), None);
}

#[test]
fn toggle_laws() {
    for state in [Override::FollowConfig, Override::On, Override::Off] {
        for config in [true, false] {
            let flipped = state.apply(Toggle::Flip, config);
            assert_eq!(flipped.resolve(config), !state.resolve(config));
            assert_eq!(
                flipped.apply(Toggle::Flip, config).resolve(config),
                state.resolve(config)
            );
            assert!(state.apply(Toggle::On, config).resolve(!config));
            assert!(!state.apply(Toggle::Off, config).resolve(!config));
        }
    }
}

#[test]
fn untitled_tab_title_is_first_line() {
    let document = Document::untitled();
    let title = |text: &str| document.title(&StringText::new(text));
    assert_eq!(title(""), TabName::Untitled);
    assert_eq!(
        title("\n  \n  hello world \nnext"),
        TabName::Line("hello world".to_string())
    );
    // 行は切り詰めずに持ち、タブバーの外に出す文は 40 文字で切る
    assert_eq!(title(&"あ".repeat(50)), TabName::Line("あ".repeat(50)));
    assert_eq!(
        title(&"あ".repeat(50)).render(crate::i18n::UiLanguage::En),
        format!("{}…", "あ".repeat(40))
    );
    assert_eq!(
        title(&"あ".repeat(40)).render(crate::i18n::UiLanguage::En),
        "あ".repeat(40)
    );
}

/// 無題のタブの行は、タブバーには切らずに渡す（タブバーが幅で末尾を 1 度だけ切る）。ファイル名は真ん中を切る
/// 名前として、空の無題のタブは訳した「Untitled」として渡す
#[test]
fn tab_titles_tell_lines_from_file_names() {
    use crate::config::TabTitle;
    use crate::i18n::UiLanguage;
    let line = TabName::Line("あ".repeat(50));
    assert_eq!(
        line.tab_title(UiLanguage::En),
        TabTitle::Line(&"あ".repeat(50))
    );
    assert_eq!(line.to_string(), format!("{}…", "あ".repeat(40)));
    let file = TabName::File("a.txt".to_string());
    assert_eq!(file.tab_title(UiLanguage::En), TabTitle::Name("a.txt"));
    assert_eq!(
        TabName::Untitled.tab_title(UiLanguage::En),
        TabTitle::Name("Untitled")
    );
    assert_eq!(
        TabName::Untitled.tab_title(UiLanguage::Ja),
        TabTitle::Name("無題")
    );
}

/// 項目を伏せている無題のタブは、本文からタイトルを作らない（保存先の名前の候補も）。見せると本文の行に戻る
#[test]
fn a_masked_untitled_tab_is_not_named_after_its_text() {
    let config = config();
    let text = StringText::new("ZZMASKED7\n");
    let mut document = Document::untitled();
    document.handle(
        DocumentEvent::Choose(LanguageChoice::of(
            &sample_members("Sample Members", true),
            false,
        )),
        &config,
    );
    assert_eq!(document.title(&text), TabName::Untitled);
    assert_eq!(
        document.suggested_name(&text, crate::i18n::UiLanguage::En),
        "Untitled.txt"
    );
    document.handle(
        DocumentEvent::SetOption(VimOption::Mask, Toggle::Off),
        &config,
    );
    assert_eq!(
        document.title(&text),
        TabName::Line("ZZMASKED7".to_string())
    );
}

/// 保存先の名前の候補に、パスの区切りを残さない（残すと Linux の保存のダイアログが無いフォルダの下のパスを
/// 返し、書けない）。ファイルがあればその名前のまま
#[test]
fn suggested_name_has_no_path_separator() {
    use crate::i18n::UiLanguage as Ui;
    let untitled = Document::untitled();
    let suggest = |text: &str| untitled.suggested_name(&StringText::new(text), Ui::En);
    assert_eq!(suggest("2026/12/09 memo"), "2026-12-09 memo.txt");
    assert_eq!(suggest("/"), "-.txt");
    assert_eq!(suggest("hello"), "hello.txt");
    assert_eq!(suggest(""), "Untitled.txt");
    let named = from_file("/tmp/a b.md", &decoded("x/y"));
    assert_eq!(
        named.suggested_name(&StringText::new("x/y"), Ui::En),
        "a b.md"
    );
}

/// 無題のタブの保存先の名前の候補は、選んだ言語の拡張子を付ける（Markdown なら `.md`）。拡張子のない言語と
/// プレーンテキストは `.txt`
#[test]
fn suggested_name_takes_the_extension_of_the_language() {
    use crate::i18n::UiLanguage as Ui;
    let languages = Languages::builtin();
    let suggest = |name: &str| {
        let mut untitled = Document::untitled();
        untitled.language = languages.by_name(name).unwrap();
        untitled.suggested_name(&StringText::new("notes"), Ui::En)
    };
    assert_eq!(suggest("Markdown"), "notes.md");
    assert_eq!(suggest("JSON"), "notes.json");
    assert_eq!(suggest("Plain Text"), "notes.txt");
}

/// 機微なタブの保存先の名前の候補は、本文の 1 行目もファイルの名前も使わず、決まった名前に言語の拡張子（訳す）
#[test]
fn a_sensitive_tab_suggests_a_fixed_name() {
    use crate::i18n::UiLanguage as Ui;
    let mut untitled = Document::untitled();
    untitled.language = sample_secret(true);
    let text = StringText::new("ZZSECRET first line");
    assert_eq!(untitled.suggested_name(&text, Ui::En), "Untitled.zzsecret");
    assert_eq!(
        untitled.suggested_name(&text, Ui::Ja),
        format!("{}.zzsecret", crate::i18n::translate(Ui::Ja, "Untitled"))
    );
    let file = sensitive_file();
    assert_eq!(file.suggested_name(&text, Ui::En), "Untitled.zzsecret");
    untitled.language = sample_secret(false);
    assert_eq!(
        untitled.suggested_name(&text, Ui::En),
        "ZZSECRET first line.zzsecret"
    );
}

/// 空の無題のタブのタイトルだけを訳す。本文の行は同じ文字列でも訳さない
#[test]
fn only_the_untitled_title_is_translated() {
    use crate::i18n::UiLanguage as Ui;
    let document = Document::untitled();
    assert_eq!(document.title(&StringText::new("")).to_string(), "Untitled");
    assert_eq!(
        document.title(&StringText::new("")).render(Ui::Ja),
        crate::i18n::translate(Ui::Ja, "Untitled")
    );
    assert_eq!(
        document.title(&StringText::new("Untitled")).render(Ui::Ja),
        "Untitled"
    );
}

#[test]
fn toggle_read_only() {
    let mut document = Document::untitled();
    assert_eq!(
        document.handle(DocumentEvent::ToggleReadOnly, &config()),
        [
            DocumentEffect::Notify(DocumentNotice::ReadOnly),
            DocumentEffect::Persist
        ]
    );
    assert_eq!(document.access(), Access::ReadOnly);
    assert_eq!(document.judge_edit(), Verdict::Block);
    document.handle(DocumentEvent::ToggleReadOnly, &config());
    assert_eq!(document.access(), Access::Editable);
    assert_eq!(document.judge_edit(), Verdict::Allow);
}

/// git で管理されているファイルを読み取り専用で開く設定（`files.read_only_tracked`）を ON にした設定
fn read_only_tracked() -> AppConfig {
    let mut config = config();
    config.files.read_only_tracked = true;
    config
}

/// 開いたファイル
fn opened() -> Document {
    from_file("/repo/a.txt", &decoded("a\n"))
}

/// git の状態が届いた: 管理されていて、変更はない
fn tracked() -> DocumentEvent {
    DocumentEvent::GitRead(Some(FileStatus::Unmodified))
}

/// 設定が ON なら、開いたファイルが git で管理されていれば（index にあれば）、届いた状態で読み取り専用にする。
/// 追加前・無視されている・リポジトリの外のファイルと、設定が OFF（既定）なら編集できるまま
#[test]
fn tracked_files_become_read_only_when_configured() {
    use FileStatus::{Added, Conflicted, Ignored, Modified, Staged, Unmodified, Untracked};
    for status in [Unmodified, Modified, Staged, Added, Conflicted] {
        let mut document = opened();
        assert_eq!(
            document.handle(DocumentEvent::GitRead(Some(status)), &read_only_tracked()),
            [
                DocumentEffect::Notify(DocumentNotice::TrackedReadOnly),
                DocumentEffect::Persist
            ],
            "{status:?}"
        );
        assert_eq!(document.access(), Access::ReadOnly, "{status:?}");
    }
    for status in [Some(Untracked), Some(Ignored), None] {
        let mut document = opened();
        let event = DocumentEvent::GitRead(status);
        assert_eq!(
            document.handle(event, &read_only_tracked()),
            [],
            "{status:?}"
        );
        assert_eq!(document.access(), Access::Editable, "{status:?}");
    }
    let mut document = opened();
    assert_eq!(document.handle(tracked(), &config()), []);
    assert_eq!(document.access(), Access::Editable);
}

/// 決めるのは、開いてから初めて届いた状態だけ。保存やタブを選び直すたびに読み直して届くが、もう変えない
#[test]
fn only_the_first_git_read_after_opening_decides() {
    let on = read_only_tracked();
    // 読み取り専用を解いたら、次に届いてもそのまま
    let mut document = opened();
    document.handle(tracked(), &on);
    document.handle(DocumentEvent::ToggleReadOnly, &on);
    assert_eq!(document.handle(tracked(), &on), []);
    assert_eq!(document.access(), Access::Editable);
    // 初めは管理の外だったファイルを、あとで git に追加しても
    let mut document = opened();
    document.handle(DocumentEvent::GitRead(Some(FileStatus::Untracked)), &on);
    assert_eq!(document.handle(tracked(), &on), []);
    // 設定が OFF のうちに届いたら、あとで ON にしても（ON にしたあとで開いたファイルから効く）
    let mut document = opened();
    document.handle(tracked(), &config());
    assert_eq!(document.handle(tracked(), &on), []);
    // 開き直しても（文字コードを指定して開き直す・読み直す）、もう 1 度は決めない
    let mut document = opened();
    document.handle(tracked(), &on);
    document.handle(DocumentEvent::ToggleReadOnly, &on);
    let reloaded = DocumentEvent::Loaded {
        path: PathBuf::from("/repo/a.txt").into(),
        document: loaded("b\n", TextEncoding::ShiftJis, LineEnding::Lf),
        language: language("Plain Text"),
        detected_before: Language::default(),
        disk: None,
        reading: ASKED,
    };
    document.handle(reloaded, &on);
    assert_eq!(document.handle(tracked(), &on), []);
    assert_eq!(document.access(), Access::Editable);
}

/// 届く前に利用者が読み取り専用を切り替えたら、それに従う
#[test]
fn toggling_before_the_git_read_wins() {
    let on = read_only_tracked();
    let mut document = opened();
    document.handle(DocumentEvent::ToggleReadOnly, &on);
    document.handle(DocumentEvent::ToggleReadOnly, &on);
    assert_eq!(document.handle(tracked(), &on), []);
    assert_eq!(document.access(), Access::Editable);
}

/// 上限を過ぎてから届くまでに打った文字は残し、それでも読み取り専用にする（保存していない変更は、解けば保存できる）
#[test]
fn edits_before_the_git_read_stay_unsaved_in_a_read_only_tab() {
    let on = read_only_tracked();
    let mut document = holding_for_git();
    document.handle(DocumentEvent::GitWaitOver, &on);
    document.handle(edited(1), &on);
    document.handle(tracked(), &on);
    assert_eq!(document.access(), Access::ReadOnly);
    assert_eq!(document.changes(), Changes::Unsaved);
    let save = || document.judge_write(WriteTarget::OwnFile, Overwrite::Unforced);
    assert_eq!(save(), Verdict::Block);
    document.handle(DocumentEvent::ToggleReadOnly, &on);
    assert_eq!(
        document.judge_write(WriteTarget::OwnFile, Overwrite::Unforced),
        Verdict::Allow
    );
}

/// ファイルを開いたのでないタブ（セッションから戻したタブ・無題のタブ）は、届いても変えない。
/// 戻したタブは、残しておいた読み取り専用かどうかのまま（前に解いたなら、解いたまま）
#[test]
fn tabs_not_opened_from_a_file_are_left_alone() {
    let on = read_only_tracked();
    let mut restored = Document::restore(opened().snapshot(), "");
    assert_eq!(restored.handle(tracked(), &on), []);
    assert_eq!(restored.access(), Access::Editable);
    let mut untitled = Document::untitled();
    assert_eq!(untitled.handle(tracked(), &on), []);
    assert_eq!(untitled.access(), Access::Editable);
}

/// 開いたファイルの git の状態を読み始めた（設定が ON）。届くまでテキストを変える編集を止めている
fn holding_for_git() -> Document {
    let mut document = opened();
    assert_eq!(
        document.handle(DocumentEvent::GitReading, &read_only_tracked()),
        [DocumentEffect::WaitForGit {
            wait: GIT_WAIT_LIMIT
        }]
    );
    document
}

/// テキストを変える Vim の操作
fn vim_edit() -> [VimEffect; 1] {
    [VimEffect::Replace {
        range: 0..1,
        text: String::new().into(),
        saved: crate::text::history::SavedLines::Changed,
    }]
}

/// 設定が ON なら、git の状態が届く前は、テキストを変える編集（Vim の操作・Vim 以外の編集・挿入モードに入る）を
/// 止めて「確かめている」と知らせる。カーソルの移動は通す。読み取り専用にはしていない
#[test]
fn edits_wait_for_the_git_read_when_configured() {
    let document = holding_for_git();
    let normal = ModeKind::Normal;
    assert!(document.blocks_edits());
    assert_eq!(document.judge_edit(), Verdict::Block);
    assert_eq!(
        document.judge_vim(&vim_edit(), normal, normal),
        Verdict::Block
    );
    assert_eq!(
        document.judge_vim(&[], normal, ModeKind::Insert),
        Verdict::Block
    );
    assert_eq!(
        document.judge_vim(&[VimEffect::MoveCursor(1)], normal, normal),
        Verdict::Allow
    );
    assert_eq!(document.blocked_edit_notice(), DocumentNotice::CheckingGit);
    assert!(document.editor_read_only());
    assert_eq!(document.access(), Access::Editable);
}

/// 届いたら止めるのをやめる。管理されていれば読み取り専用にし（止めるわけも読み取り専用のものになる）、
/// 管理の外なら編集できるようにする。あとで上限が来ても変えない
#[test]
fn the_git_read_ends_the_wait() {
    let on = read_only_tracked();
    let mut document = holding_for_git();
    assert_eq!(
        document.handle(tracked(), &on),
        [
            DocumentEffect::Notify(DocumentNotice::TrackedReadOnly),
            DocumentEffect::Persist
        ]
    );
    assert_eq!(document.access(), Access::ReadOnly);
    assert_eq!(document.blocked_edit_notice(), DocumentNotice::EditBlocked);
    let mut document = holding_for_git();
    let untracked = DocumentEvent::GitRead(Some(FileStatus::Untracked));
    assert_eq!(document.handle(untracked, &on), []);
    assert_eq!(document.judge_edit(), Verdict::Allow);
    assert_eq!(document.handle(DocumentEvent::GitWaitOver, &on), []);
    assert_eq!(document.judge_edit(), Verdict::Allow);
    assert_eq!(document.access(), Access::Editable);
}

/// git が失敗した・リポジトリの外（届いた状態が `None`）なら、すぐ編集できるようにする
#[test]
fn a_failed_git_read_ends_the_wait_at_once() {
    let mut document = holding_for_git();
    assert_eq!(
        document.handle(DocumentEvent::GitRead(None), &read_only_tracked()),
        []
    );
    assert!(!document.blocks_edits());
    assert!(!document.editor_read_only());
    assert_eq!(document.judge_edit(), Verdict::Allow);
    assert_eq!(document.access(), Access::Editable);
}

/// 上限を過ぎても届かなければ編集を通す。そのあとで管理されていると届いたら、打った変更は残したまま読み取り専用に
/// して知らせる
#[test]
fn the_wait_limit_lets_edits_through_before_the_git_read() {
    let on = read_only_tracked();
    let mut document = holding_for_git();
    assert_eq!(document.handle(DocumentEvent::GitWaitOver, &on), []);
    assert!(!document.blocks_edits());
    assert!(!document.editor_read_only());
    assert_eq!(document.judge_edit(), Verdict::Allow);
    document.handle(edited(1), &on);
    assert_eq!(
        document.handle(tracked(), &on),
        [
            DocumentEffect::Notify(DocumentNotice::TrackedReadOnly),
            DocumentEffect::Persist
        ]
    );
    assert_eq!(document.access(), Access::ReadOnly);
    assert_eq!(document.changes(), Changes::Unsaved);
}

/// 止めるのは設定が ON のときだけで、開いてから初めて読み始めたときだけ上限を頼む（保存・タブに戻るたびに読み直す）。
/// ファイルを開いたのでないタブは止めない
#[test]
fn only_the_first_git_reading_with_the_setting_holds_edits() {
    let mut document = opened();
    assert_eq!(document.handle(DocumentEvent::GitReading, &config()), []);
    assert!(!document.blocks_edits());
    let on = read_only_tracked();
    let mut document = holding_for_git();
    assert_eq!(document.handle(DocumentEvent::GitReading, &on), []);
    assert!(document.blocks_edits());
    let mut untitled = Document::untitled();
    assert_eq!(untitled.handle(DocumentEvent::GitReading, &on), []);
    assert!(!untitled.blocks_edits());
    let mut restored = Document::restore(opened().snapshot(), "");
    assert_eq!(restored.handle(DocumentEvent::GitReading, &on), []);
    assert!(!restored.blocks_edits());
}

/// 届く前に利用者が読み取り専用を切り替えたら、止めるのをやめてそれに従う
#[test]
fn toggling_while_waiting_for_git_ends_the_wait() {
    let on = read_only_tracked();
    let mut document = holding_for_git();
    document.handle(DocumentEvent::ToggleReadOnly, &on);
    assert_eq!(document.blocked_edit_notice(), DocumentNotice::EditBlocked);
    document.handle(DocumentEvent::ToggleReadOnly, &on);
    assert!(!document.blocks_edits());
    assert_eq!(document.handle(tracked(), &on), []);
    assert_eq!(document.access(), Access::Editable);
}

/// 読み取り専用で止めるのは、自分のファイルへの `!` のない書き込みだけ
#[test]
fn read_only_blocks_only_unforced_writes_to_its_own_file() {
    use Overwrite::{Forced, Unforced};
    use WriteTarget::{OtherFile, OwnFile};
    let mut document = Document::untitled();
    let cases = [
        (OwnFile, Unforced),
        (OwnFile, Forced),
        (OtherFile, Unforced),
        (OtherFile, Forced),
    ];
    for (target, overwrite) in cases {
        assert_eq!(document.judge_write(target, overwrite), Verdict::Allow);
    }
    document.handle(DocumentEvent::ToggleReadOnly, &config());
    let verdicts = cases.map(|(target, overwrite)| document.judge_write(target, overwrite));
    assert_eq!(
        verdicts,
        [
            Verdict::Block,
            Verdict::Allow,
            Verdict::Allow,
            Verdict::Allow
        ]
    );
}

/// プレビューで見せている間は、書き換えられるタブでも読み取り専用と同じく編集を止める（知らせはプレビューのもの。
/// 読み取り専用でもあればプレビューのものを先に）。Markdown でなければプレビューにならないので止めない
#[test]
fn previewing_blocks_edits_like_read_only() {
    let mut document = Document::untitled();
    let config = config();
    let replace = [VimEffect::Replace {
        range: 0..1,
        text: String::new().into(),
        saved: crate::text::history::SavedLines::Changed,
    }];
    let normal = ModeKind::Normal;
    let preview = |document: &mut Document, toggle| {
        document.handle(
            DocumentEvent::SetOption(crate::vim::VimOption::Preview, toggle),
            &config,
        );
    };
    preview(&mut document, crate::vim::Toggle::On);
    assert!(
        !document.blocks_edits(),
        "プレーンテキストはプレビューにならない"
    );
    document.handle(DocumentEvent::SetLanguage(language("Markdown")), &config);
    assert!(document.blocks_edits());
    assert_eq!(document.judge_edit(), Verdict::Block);
    assert_eq!(document.judge_vim(&replace, normal, normal), Verdict::Block);
    assert_eq!(
        document.judge_vim(&[VimEffect::MoveCursor(1)], normal, normal),
        Verdict::Allow
    );
    assert_eq!(
        document.blocked_edit_notice(),
        DocumentNotice::PreviewBlocksEdit
    );
    document.handle(DocumentEvent::ToggleReadOnly, &config);
    assert_eq!(
        document.blocked_edit_notice(),
        DocumentNotice::PreviewBlocksEdit
    );
    preview(&mut document, crate::vim::Toggle::Off);
    assert_eq!(document.blocked_edit_notice(), DocumentNotice::EditBlocked);
    document.handle(DocumentEvent::ToggleReadOnly, &config);
    assert!(!document.blocks_edits());
    assert_eq!(document.judge_edit(), Verdict::Allow);
}

#[test]
fn read_only_blocks_vim_edits_and_insert_mode() {
    let mut document = Document::untitled();
    let replace = [VimEffect::Replace {
        range: 0..1,
        text: String::new().into(),
        saved: crate::text::history::SavedLines::Changed,
    }];
    let normal = ModeKind::Normal;
    assert_eq!(document.judge_vim(&replace, normal, normal), Verdict::Allow);
    document.handle(DocumentEvent::ToggleReadOnly, &config());
    assert_eq!(document.judge_vim(&replace, normal, normal), Verdict::Block);
    assert_eq!(
        document.judge_vim(&[VimEffect::Undo], normal, normal),
        Verdict::Block
    );
    assert_eq!(
        document.judge_vim(&[], normal, ModeKind::Insert),
        Verdict::Block
    );
    assert_eq!(
        document.judge_vim(&[], normal, ModeKind::Replace),
        Verdict::Block
    );
    // `:r` と `:{範囲}!` は、外部コマンドを動かす前に止める
    let read = VimEffect::InsertLines {
        source: crate::vim::InsertSource::External("date".into()),
        at: 0,
        newline_before: false,
    };
    let filter = VimEffect::FilterThroughExternal {
        range: 0..1,
        command: "sort".into(),
    };
    for effect in [read, filter] {
        assert_eq!(
            document.judge_vim(&[effect], normal, normal),
            Verdict::Block
        );
    }
    // 移動と、出力を知らせるだけの `:!` は通す
    assert_eq!(
        document.judge_vim(&[VimEffect::MoveCursor(1)], normal, normal),
        Verdict::Allow
    );
    assert_eq!(
        document.judge_vim(&[VimEffect::RunExternal("date".into())], normal, normal),
        Verdict::Allow
    );
}

#[test]
fn restore_from_saved_metadata() {
    let mut document = from_file(
        "/tmp/a.csv",
        &loaded("a", TextEncoding::ShiftJis, LineEnding::Crlf),
    );
    document.handle(edited(1), &config());
    document.handle(DocumentEvent::ToggleReadOnly, &config());
    document.handle(
        DocumentEvent::SetOption(VimOption::Wrap, Toggle::Off),
        &config(),
    );
    document.handle(DocumentEvent::SetHeaderRow(Some(2)), &config());
    let restored = Document::restore(document.snapshot(), "");
    assert_eq!(restored.snapshot(), document.snapshot());
    assert_eq!(restored.changes(), Changes::Unsaved);
    assert_eq!(restored.access(), Access::ReadOnly);
    assert!(!restored.soft_wraps(&config()));
    assert_eq!(restored.header_row(), Some(2));
    assert_eq!(restored.language(), &language("CSV"));
    // 読み込んだときの文字コード・改行コードと、タブごとの表示の切り替えも残る
    assert_eq!(restored.encoding(), TextEncoding::ShiftJis);
    assert_eq!(restored.line_endings().line, LineEnding::Crlf);
    assert_ne!(document.options(), ViewOptions::default());
    assert_eq!(restored.options(), document.options());
}

/// 開いたファイルを保存しても、言語は選び直さない（判定し直すのは、無題のタブを初めて保存したときだけ）
#[test]
fn saving_a_file_keeps_its_language() {
    let mut document = from_file(
        "/tmp/notes",
        &loaded("plain", TextEncoding::Utf8, LineEnding::Lf),
    );
    assert!(document.language().is_plain());
    let effects = document.handle(
        DocumentEvent::Saved {
            path: PathBuf::from("/tmp/notes.tsv").into(),
            revision: Revision::default(),
            encoding: TextEncoding::Utf8,
            original_line_endings: None,
            original_bytes: None,
            detected: language("TSV"),
            disk: None,
        },
        &config(),
    );
    assert!(document.language().is_plain());
    assert_eq!(effects, [DocumentEffect::Persist]);
}

/// 読み直すたびに版が上がる（色分けなどの作り直しの合図）
#[test]
fn loading_bumps_the_generation() {
    let mut document = Document::untitled();
    let before = document.generation();
    document.handle(
        DocumentEvent::Loaded {
            path: PathBuf::from("/tmp/x.txt").into(),
            document: loaded("a", TextEncoding::Utf8, LineEnding::Lf),
            language: language("Plain Text"),
            detected_before: Language::default(),
            disk: None,
            reading: ASKED,
        },
        &config(),
    );
    assert_eq!(document.generation(), before + 1);
}

/// 無題のタブの題名は先頭の 400 バイトほどだけから探す
#[test]
fn untitled_tab_title_looks_only_near_the_top() {
    let document = Document::untitled();
    let late = format!("{}abc", "\n".repeat(400));
    assert_eq!(document.title(&StringText::new(late)), TabName::Untitled);
    let early = format!("{}abc", "\n".repeat(399));
    assert_eq!(
        document.title(&StringText::new(early)),
        TabName::Line("abc".into())
    );
}

/// タイトルに要る先頭は、タイトルが見る行をすべて含み、その行の終わりで切る（文字の途中では切らない）
#[test]
fn the_title_head_keeps_every_line_the_title_looks_at() {
    let long = format!("{}\nsecond", "あ".repeat(200));
    assert_eq!(Document::title_head(&long), "あ".repeat(200));
    assert_eq!(Document::title_head("short\nlines"), "short\nlines");
    let text = format!("{}x\nafter\nmore", " \n".repeat(200));
    assert_eq!(
        Document::title_head(&text),
        format!("{}x", " \n".repeat(200))
    );
}

mod title_head {
    use proptest::prelude::*;

    use super::*;

    proptest! {
        /// 先頭だけから決めたタイトルは、全文から決めたタイトルと同じ（最初の空でない行が、見る所の境の
        /// 前後に来るテキストで）
        #[test]
        fn the_title_of_the_head_is_the_title_of_the_whole_text(
            text in "[ \n]{0,450}[aあ]{1,3}[ \nあ]{0,40}"
        ) {
            let document = Document::untitled();
            let head = Document::title_head(&text);
            prop_assert_eq!(
                document.title(&StringText::new(head)),
                document.title(&StringText::new(text.as_str()))
            );
        }
    }
}

/// 読んだバイト数を数えるテキスト（行・範囲・全体で渡した文字列の長さを足す）
struct ReadCounter {
    text: StringText,
    read: std::cell::Cell<usize>,
}

impl ReadCounter {
    fn new(text: &str) -> Self {
        Self {
            text: StringText::new(text),
            read: std::cell::Cell::new(0),
        }
    }

    fn counted<S: AsRef<str>>(&self, read: S) -> S {
        self.read.set(self.read.get() + read.as_ref().len());
        read
    }
}

impl TextSource for ReadCounter {
    fn len(&self) -> usize {
        self.text.len()
    }

    fn line_count(&self) -> usize {
        self.text.line_count()
    }

    fn line_start(&self, line: usize) -> usize {
        self.text.line_start(line)
    }

    fn line_of(&self, offset: usize) -> usize {
        self.text.line_of(offset)
    }

    fn line(&self, line: usize) -> std::borrow::Cow<'_, str> {
        self.counted(self.text.line(line))
    }

    fn slice(&self, range: std::ops::Range<usize>) -> String {
        self.counted(self.text.slice(range))
    }

    fn whole(&self) -> std::borrow::Cow<'_, str> {
        self.counted(self.text.whole())
    }

    fn is_char_boundary(&self, offset: usize) -> bool {
        self.text.is_char_boundary(offset)
    }
}

/// 無題のタブのタイトルは、1 行がとても長くても（大きなテキストを 1 行で貼った）、行の頭の 4 KiB しか読まない
/// （描くたびに呼ぶ）
#[test]
fn the_title_of_a_long_single_line_reads_only_its_head() {
    let line = format!("  {}", "あいう😀".repeat(100_000));
    let text = ReadCounter::new(&line);
    let head: String = line.trim().chars().take(40).collect();
    assert_eq!(
        Document::untitled()
            .title(&text)
            .render(crate::i18n::UiLanguage::En),
        format!("{head}…")
    );
    assert!(
        text.read.get() <= 4 * 1024,
        "{} バイト読んだ",
        text.read.get()
    );
}

/// 4 KiB の先にしか字がない行は、空白だけの行とみなす（その次の行は、見る所の外）
#[test]
fn a_line_blank_for_its_first_4_kib_counts_as_blank() {
    let late = format!("{}x", " ".repeat(4 * 1024));
    assert_eq!(
        Document::untitled().title(&StringText::new(late)),
        TabName::Untitled
    );
    let early = format!("{}x", " ".repeat(4 * 1024 - 1));
    assert_eq!(
        Document::untitled().title(&StringText::new(early)),
        TabName::Line("x".into())
    );
}

mod title_reads_heads {
    use proptest::prelude::*;

    use super::*;

    /// 行を丸ごと読んで決める、前のタイトルの決め方
    fn whole_line_title(text: &StringText) -> TabName {
        let first = (0..text.line_count())
            .take_while(|&line| text.line_start(line) < TITLE_LOOKS_AT)
            .map(|line| text.line(line))
            .find(|line| !line.trim().is_empty());
        let Some(line) = first else {
            return TabName::Untitled;
        };
        TabName::Line(line.trim().to_string())
    }

    /// 行の頭の `bytes` バイトまで（文字の途中なら手前で切る）
    fn cut(line: &str, bytes: usize) -> &str {
        let end = (0..=bytes.min(line.len()))
            .rev()
            .find(|&at| line.is_char_boundary(at))
            .unwrap_or(0);
        &line[..end]
    }

    /// 頭の空白と、字の並びの繰り返し（4 KiB の前後の長さになる）
    fn line() -> impl Strategy<Value = String> {
        (0..4_200usize, "[aあ😀 ]{0,12}", 0..600usize).prop_map(|(spaces, body, times)| {
            format!("{}{}", " ".repeat(spaces), body.repeat(times))
        })
    }

    proptest! {
        /// タイトルは、どの行も頭の 4 KiB に切ったテキストから前の決め方で決めたものと同じ
        /// （4 KiB より短い行だけなら、前と同じ）
        #[test]
        fn the_title_is_the_title_of_the_lines_cut_to_4_kib(
            lines in proptest::collection::vec(line(), 0..4)
        ) {
            let text = lines.join("\n");
            let heads: Vec<&str> = lines.iter().map(|line| cut(line, 4 * 1024)).collect();
            prop_assert_eq!(
                Document::untitled().title(&StringText::new(text.as_str())),
                whole_line_title(&StringText::new(heads.join("\n")))
            );
        }
    }
}

#[test]
fn notices_read_in_english() {
    assert_eq!(
        DocumentNotice::ReadOnly.to_string(),
        "Switched to read-only"
    );
    assert_eq!(
        DocumentNotice::SaveBlocked.to_string(),
        "Cannot save: the tab is read-only"
    );
}

/// 止めた・断った知らせだけがエラー（赤く、長めに出す）
#[test]
fn only_blocked_and_refused_notices_are_errors() {
    for notice in [
        DocumentNotice::EditBlocked,
        DocumentNotice::PreviewBlocksEdit,
        DocumentNotice::SaveBlocked,
        DocumentNotice::ChangedOnDisk(KeyStyle::Vim),
        DocumentNotice::ChangedOnDisk(KeyStyle::Plain),
    ] {
        assert!(notice.is_error(), "{notice}");
    }
    for notice in [
        DocumentNotice::ReadOnly,
        DocumentNotice::Editable,
        DocumentNotice::TrackedReadOnly,
        DocumentNotice::SlowSoftWrap,
        DocumentNotice::Reloaded,
    ] {
        assert!(!notice.is_error(), "{notice}");
    }
}

#[test]
fn close_check_conditions() {
    let mut untitled = Document::untitled();
    assert_eq!(
        untitled.close_check(&StringText::new(" \n\t")),
        CloseCheck::Close
    );
    untitled.handle(edited(1), &config());
    assert_eq!(
        untitled.close_check(&StringText::new("\nmemo")),
        CloseCheck::Confirm(Loss::UntitledContent)
    );
    let mut file = from_file(
        "/tmp/a.txt",
        &loaded("x", TextEncoding::Utf8, LineEnding::Lf),
    );
    assert_eq!(file.close_check(&StringText::new("x")), CloseCheck::Close);
    file.handle(edited(1), &config());
    assert_eq!(
        file.close_check(&StringText::new("")),
        CloseCheck::Confirm(Loss::UnsavedChanges)
    );
}

/// zz が作った読むだけのタブ（キーの台帳）は使い捨て: 知らせなしに読み取り専用で、中身があっても確かめずに
/// 閉じる。編集できるようにしただけなら使い捨てのままではなく、書けばふつうの無題のタブとして確かめる
#[test]
fn a_tab_zz_made_is_disposable_until_written_in() {
    let text = StringText::new("# Keys\n\nmany lines\n");
    let mut disposable = Document::disposable(Language::default());
    assert_eq!(disposable.access(), Access::ReadOnly);
    assert!(disposable.is_disposable());
    assert_eq!(disposable.close_check(&text), CloseCheck::Close);
    // 読み取り専用を解くと、中身のある無題のタブとして確かめる。戻せば使い捨てに戻る
    disposable.handle(DocumentEvent::ToggleReadOnly, &config());
    assert!(!disposable.is_disposable());
    assert_eq!(
        disposable.close_check(&text),
        CloseCheck::Confirm(Loss::UntitledContent)
    );
    disposable.handle(DocumentEvent::ToggleReadOnly, &config());
    assert!(disposable.is_disposable());
    // 書いたら、読み取り専用に戻しても使い捨てではない
    disposable.handle(DocumentEvent::ToggleReadOnly, &config());
    disposable.handle(edited(1), &config());
    disposable.handle(DocumentEvent::ToggleReadOnly, &config());
    assert!(!disposable.is_disposable());
    assert_eq!(
        disposable.close_check(&text),
        CloseCheck::Confirm(Loss::UntitledContent)
    );
    // ふつうの無題のタブとファイルは使い捨てではない（読み取り専用にしても）
    let mut untitled = Document::untitled();
    assert!(!untitled.is_disposable());
    let mut file = from_file(
        "/tmp/a.md",
        &loaded("x", TextEncoding::Utf8, LineEnding::Lf),
    );
    file.handle(DocumentEvent::ToggleReadOnly, &config());
    assert!(!file.is_disposable());
    // 空の無題のタブを読み取り専用にしたものは使い捨て（失うものも、戻すものもない）
    untitled.handle(DocumentEvent::ToggleReadOnly, &config());
    assert!(untitled.is_disposable());
}

/// 作り話の言語（`sensitive` だけを変えられる。同じ名前なので、読み直した定義として渡せる）
fn sample_secret(sensitive: bool) -> Language {
    let mut languages = Languages::builtin();
    languages.add(
        crate::syntax::LanguageDefinition::parse(&format!(
            "name = \"Sample Secret\"\nextensions = [\"zzsecret\"]\nsensitive = {sensitive}\n"
        ))
        .unwrap(),
    );
    languages.by_name("Sample Secret").unwrap()
}

/// 機微な言語のファイルとして開いた文書
fn sensitive_file() -> Document {
    Document::from_file(
        PathBuf::from("/tmp/data.zzsecret"),
        &loaded("x", TextEncoding::Utf8, LineEnding::Lf),
        sample_secret(true),
        KnownDisk::Unknown,
    )
}

/// 付帯情報から答える「機微か」は、戻した文書の答えといつも同じ（まだ画面を作っていないタブは付帯情報で答える）
#[test]
fn a_snapshot_answers_sensitivity_like_the_document_it_restores() {
    let mut untitled = Document::untitled();
    untitled.handle(
        DocumentEvent::Choose(LanguageChoice::of(&sample_secret(true), false)),
        &config(),
    );
    let documents = [
        sensitive_file(),
        untitled,
        Document::untitled(),
        Document::disposable(sample_secret(true)),
        from_file(
            "/tmp/a.txt",
            &loaded("x", TextEncoding::Utf8, LineEnding::Lf),
        ),
    ];
    for document in documents {
        let snapshot = document.snapshot();
        assert_eq!(snapshot.is_sensitive(), document.is_sensitive());
        assert_eq!(
            snapshot.is_sensitive(),
            Document::restore(snapshot.clone(), "").is_sensitive()
        );
    }
    assert!(sensitive_file().snapshot().is_sensitive());
}

/// 機微なタブはセッションにも最近開いたファイルにも残さない。機微でない言語のタブは今までどおり残す
#[test]
fn a_sensitive_tab_is_not_kept_in_the_session() {
    let sensitive = sensitive_file();
    assert!(sensitive.is_sensitive());
    assert!(!sensitive.keeps_in_session());
    assert!(!sensitive.remembers_as_recent());
    let ordinary = Document::from_file(
        PathBuf::from("/tmp/data.zzsecret"),
        &loaded("x", TextEncoding::Utf8, LineEnding::Lf),
        sample_secret(false),
        KnownDisk::Unknown,
    );
    assert!(!ordinary.is_sensitive());
    assert!(ordinary.keeps_in_session());
    assert!(ordinary.remembers_as_recent());
    // 使い捨てのタブも残さない（作り直せるので）。最近開いたファイルとは関係ない
    let disposable = Document::disposable(Language::default());
    assert!(!disposable.is_sensitive());
    assert!(!disposable.keeps_in_session());
    let untitled = Document::untitled();
    assert!(untitled.keeps_in_session());
}

/// ウインドウを閉じる・終了する前に確かめるのは、セッションに残らないタブで、閉じると失うものがあるときだけ
#[test]
fn quit_asks_only_about_tabs_that_are_not_kept() {
    let content = StringText::new("memo\n");
    let blank = StringText::new(" \n");
    let sensitive_untitled = || {
        let mut document = Document::untitled();
        document.handle(
            DocumentEvent::Choose(LanguageChoice::of(&sample_secret(true), false)),
            &config(),
        );
        document
    };
    let mut edited_file = sensitive_file();
    edited_file.handle(edited(1), &config());
    let mut ordinary_file = from_file(
        "/tmp/a.txt",
        &loaded("x", TextEncoding::Utf8, LineEnding::Lf),
    );
    ordinary_file.handle(edited(1), &config());
    let mut ordinary_untitled = Document::untitled();
    ordinary_untitled.handle(edited(1), &config());
    let cases = [
        // 機微 × ファイル × 変更なし / あり
        (
            "sensitive saved file",
            sensitive_file(),
            &content,
            CloseCheck::Close,
        ),
        (
            "sensitive edited file",
            edited_file,
            &content,
            CloseCheck::Confirm(Loss::UnsavedChanges),
        ),
        // 機微 × 無題 × 空白だけ / 中身あり
        (
            "sensitive blank untitled",
            sensitive_untitled(),
            &blank,
            CloseCheck::Close,
        ),
        (
            "sensitive untitled",
            sensitive_untitled(),
            &content,
            CloseCheck::Confirm(Loss::UntitledContent),
        ),
        // 機微でないタブは、閉じると失うものがあってもセッションに残るので確かめない
        (
            "ordinary edited file",
            ordinary_file,
            &content,
            CloseCheck::Close,
        ),
        (
            "ordinary untitled",
            ordinary_untitled,
            &content,
            CloseCheck::Close,
        ),
        // 使い捨てのタブは、機微な言語でも失うものがない
        (
            "sensitive disposable",
            Document::disposable(sample_secret(true)),
            &content,
            CloseCheck::Close,
        ),
        (
            "disposable",
            Document::disposable(Language::default()),
            &content,
            CloseCheck::Close,
        ),
    ];
    for (name, document, text, expected) in cases {
        assert_eq!(document.quit_check(text), expected, "{name}");
        // 残らないタブは、タブを閉じるときと同じ答え
        if !document.keeps_in_session() {
            assert_eq!(
                document.quit_check(text),
                document.close_check(text),
                "{name}"
            );
        }
    }
}

/// 定義を読み直して機微かが変わったときだけ、書き出しを頼む（セッションに残すかが変わるので）
#[test]
fn reloading_a_definition_asks_to_persist_only_when_sensitivity_flips() {
    let config = config();
    let mut document = Document::untitled();
    document.handle(DocumentEvent::SetLanguage(sample_secret(false)), &config);
    assert!(!document.is_sensitive());
    // 機微になる
    assert_eq!(
        document.handle(
            DocumentEvent::DefinitionReloaded(sample_secret(true)),
            &config
        ),
        [DocumentEffect::Highlight, DocumentEffect::Persist]
    );
    assert!(document.is_sensitive());
    // 機微のまま（定義だけ差し替える）
    assert_eq!(
        document.handle(
            DocumentEvent::DefinitionReloaded(sample_secret(true)),
            &config
        ),
        [DocumentEffect::Highlight]
    );
    // 機微でなくなる
    assert_eq!(
        document.handle(
            DocumentEvent::DefinitionReloaded(sample_secret(false)),
            &config
        ),
        [DocumentEffect::Highlight, DocumentEffect::Persist]
    );
    assert!(!document.is_sensitive());
}

/// 機微かは、いつも今の言語に従う: 選び直す・無題を保存して言語が決まる・名前を付けて保存しても言語は変わらない
#[test]
fn choosing_a_language_follows_its_sensitivity() {
    let config = config();
    let choose = |document: &mut Document, language: &Language| {
        document.handle(
            DocumentEvent::Choose(LanguageChoice::of(language, false)),
            &config,
        )
    };
    // 選び直す: 機微な言語へ → 機微。機微でない言語へ → 外れる。どちらも書き出しを頼む
    let mut document = Document::untitled();
    let effects = choose(&mut document, &sample_secret(true));
    assert!(document.is_sensitive());
    assert!(effects.contains(&DocumentEffect::Persist));
    let effects = choose(&mut document, &Language::default());
    assert!(!document.is_sensitive());
    assert!(document.keeps_in_session());
    assert!(effects.contains(&DocumentEffect::Persist));
    // 無題でプレーンテキストのタブを、機微な定義に当たる名前で保存 → 機微
    let mut untitled = Document::untitled();
    untitled.handle(edited(1), &config);
    let effects = untitled.handle(
        DocumentEvent::Saved {
            path: PathBuf::from("/tmp/data.zzsecret").into(),
            revision: revision(1),
            encoding: TextEncoding::Utf8,
            original_line_endings: None,
            original_bytes: None,
            detected: sample_secret(true),
            disk: None,
        },
        &config,
    );
    assert!(untitled.is_sensitive());
    assert!(effects.contains(&DocumentEffect::Persist));
    // 機微なファイルを、定義に当たらない名前で保存しても、言語は変わらず機微のまま
    let mut file = sensitive_file();
    file.handle(edited(1), &config);
    file.handle(
        DocumentEvent::Saved {
            path: PathBuf::from("/tmp/data.txt").into(),
            revision: revision(1),
            encoding: TextEncoding::Utf8,
            original_line_endings: None,
            original_bytes: None,
            detected: Language::default(),
            disk: None,
        },
        &config,
    );
    assert!(file.is_sensitive());
}

/// 保存した（`detected` は保存先から引いた言語）
fn saved_as(path: &str, detected: Language) -> DocumentEvent {
    DocumentEvent::Saved {
        path: PathBuf::from(path).into(),
        revision: revision(1),
        encoding: TextEncoding::Utf8,
        original_line_endings: None,
        original_bytes: None,
        detected,
        disk: None,
    }
}

/// 機微が勝つ: 機微な定義に当たる名前で保存すると、言語のあるファイルのタブも、言語を選んだ無題のタブも、
/// プレーンテキストのファイルのタブも機微になる。機微でない言語に当たる名前では、今までどおり変えない
#[test]
fn saving_under_a_sensitive_name_makes_any_tab_sensitive() {
    let config = config();
    let markdown_file = || {
        let mut file = from_file(
            "/tmp/a.md",
            &loaded("# a\n", TextEncoding::Utf8, LineEnding::Lf),
        );
        file.handle(DocumentEvent::SetLanguage(language("Markdown")), &config);
        file.handle(edited(1), &config);
        file
    };
    let mut chosen_untitled = Document::untitled();
    chosen_untitled.handle(DocumentEvent::SetLanguage(language("Markdown")), &config);
    chosen_untitled.handle(edited(1), &config);
    let mut plain_file = from_file(
        "/tmp/a.txt",
        &loaded("a\n", TextEncoding::Utf8, LineEnding::Lf),
    );
    plain_file.handle(edited(1), &config);
    for (name, mut document) in [
        ("markdown file", markdown_file()),
        ("untitled with a chosen language", chosen_untitled),
        ("plain text file", plain_file),
    ] {
        assert!(!document.is_sensitive(), "{name}");
        let effects = document.handle(saved_as("/tmp/b.zzsecret", sample_secret(true)), &config);
        assert!(document.is_sensitive(), "{name}");
        assert!(!document.keeps_in_session(), "{name}");
        assert!(!document.remembers_as_recent(), "{name}");
        assert_eq!(
            effects,
            [DocumentEffect::Highlight, DocumentEffect::Persist],
            "{name}"
        );
    }
    // 機微でない言語に当たる名前では、言語のあるタブの言語を変えない
    let mut file = markdown_file();
    let effects = file.handle(saved_as("/tmp/b.csv", language("CSV")), &config);
    assert_eq!(file.language(), &language("Markdown"));
    assert_eq!(effects, [DocumentEffect::Persist]);
    // 機微なタブを同じ定義の名前で保存し直しても、言語はそのまま（色を付け直さない）
    let mut sensitive = sensitive_file();
    sensitive.handle(edited(1), &config);
    let secret = sensitive.language().clone();
    let effects = sensitive.handle(saved_as("/tmp/data.zzsecret", secret), &config);
    assert_eq!(effects, [DocumentEffect::Persist]);
}

/// 定義を読み直したあと、パスから引き直した言語が機微なら、今の言語によらず替えて書き出しを頼む（定義を読めない
/// 間にプレーンテキストで開いたタブ）。機微でない言語・同じ定義なら何もしない
#[test]
fn a_redetected_sensitive_language_replaces_the_current_one() {
    let config = config();
    let mut file = from_file(
        "/tmp/data.zzsecret",
        &loaded("x\n", TextEncoding::Utf8, LineEnding::Lf),
    );
    assert!(!file.is_sensitive());
    assert_eq!(
        file.handle(DocumentEvent::Redetected(language("Markdown")), &config),
        []
    );
    assert_eq!(
        file.handle(DocumentEvent::Redetected(sample_secret(false)), &config),
        []
    );
    assert!(!file.is_sensitive());
    let secret = sample_secret(true);
    assert_eq!(
        file.handle(DocumentEvent::Redetected(secret.clone()), &config),
        [DocumentEffect::Highlight, DocumentEffect::Persist]
    );
    assert!(file.is_sensitive());
    assert_eq!(file.handle(DocumentEvent::Redetected(secret), &config), []);
}

/// セッションから戻したタブに、ファイルを読み直して作った混在の記録を渡すと、元の改行のまま保存する
#[test]
fn a_restored_document_takes_the_mixed_record_made_from_the_file() {
    let file = from_file("/tmp/a.txt", &decoded("a\r\nb\n"));
    let per_line = SaveLineEndings::PerLine(vec![LineEnding::Crlf, LineEnding::Lf]);
    assert_eq!(file.save_line_endings("a\nb\n"), per_line);
    let original = file.after_save("a\nb\n", &per_line);
    assert!(original.is_some());
    // 戻しただけでは混在の記録がないので、多いほうにそろえて書く
    let mut restored = Document::restore(file.snapshot(), "");
    assert_ne!(restored.save_line_endings("a\nb\n"), per_line);
    restored.set_original_line_endings(original);
    assert_eq!(restored.save_line_endings("a\nb\n"), per_line);
    assert_eq!(
        restored.line_ending_status(),
        LineEndingStatus::Mixed(LineEnding::Crlf)
    );
}

/// 見出しの行はふつう 1 行目。変えたときだけ残してもらう（同じ値なら何も頼まない）。見出しなしにもできる
#[test]
fn header_row_starts_at_the_first_row_and_persists_only_when_changed() {
    let mut document = from_file(
        "/tmp/a.csv",
        &loaded("a", TextEncoding::Utf8, LineEnding::Lf),
    );
    assert_eq!(document.header_row(), Some(0));
    let same = document.handle(DocumentEvent::SetHeaderRow(Some(0)), &config());
    assert_eq!(same, []);
    let none = document.handle(DocumentEvent::SetHeaderRow(None), &config());
    assert_eq!(none, [DocumentEffect::Persist]);
    assert_eq!(document.header_row(), None);
    assert_eq!(
        Document::restore(document.snapshot(), "").header_row(),
        None
    );
    let third = document.handle(DocumentEvent::SetHeaderRow(Some(2)), &config());
    assert_eq!(third, [DocumentEffect::Persist]);
    assert_eq!(document.header_row(), Some(2));
}

/// 列はふつう固定しない。固定する列の数を変えたときだけ残してもらい（同じ値なら何も頼まない）、戻しても残る
#[test]
fn frozen_columns_start_at_none_and_persist_only_when_changed() {
    let mut document = from_file(
        "/tmp/a.csv",
        &loaded("a", TextEncoding::Utf8, LineEnding::Lf),
    );
    assert_eq!(document.frozen_columns(), 0);
    let same = document.handle(DocumentEvent::FreezeColumns(0), &config());
    assert_eq!(same, []);
    let two = document.handle(DocumentEvent::FreezeColumns(2), &config());
    assert_eq!(two, [DocumentEffect::Persist]);
    assert_eq!(document.frozen_columns(), 2);
    assert_eq!(
        Document::restore(document.snapshot(), "").frozen_columns(),
        2
    );
    let none = document.handle(DocumentEvent::FreezeColumns(0), &config());
    assert_eq!(none, [DocumentEffect::Persist]);
    assert_eq!(document.frozen_columns(), 0);
}

// MARK: ディスクの印（ほかで書き換えられたファイルを黙って上書きしない）

/// `tick` 秒・`len` バイトの印（ファイルの番号は取れない）
fn stamp(tick: u64, len: u64) -> DiskStamp {
    DiskStamp {
        modified: std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(tick),
        len,
        inode: None,
    }
}

/// 読む前に `disk` の印を取ったファイル（プレーンテキスト。組み込みの言語の一覧は引かない: 性質テストで何度も作る）
fn read_with(disk: Option<DiskStamp>) -> Document {
    Document::from_file(
        PathBuf::from("/tmp/a.txt"),
        &loaded("abc\n", TextEncoding::Utf8, LineEnding::Lf),
        Language::default(),
        KnownDisk::from(disk),
    )
}

/// 保存して、書いたあとに `disk` の印を取った
fn saved_with(disk: Option<DiskStamp>) -> DocumentEvent {
    DocumentEvent::Saved {
        path: PathBuf::from("/tmp/a.txt").into(),
        revision: Revision::default(),
        encoding: TextEncoding::Utf8,
        original_line_endings: None,
        original_bytes: None,
        detected: Language::default(),
        disk,
    }
}

/// 読み直して（`:e!`）、読む前に `disk` の印を取った（プレーンテキスト）
fn reloaded_with(disk: Option<DiskStamp>) -> DocumentEvent {
    DocumentEvent::Loaded {
        path: PathBuf::from("/tmp/a.txt").into(),
        document: loaded("xyz\n", TextEncoding::Utf8, LineEnding::Lf),
        language: Language::default(),
        detected_before: Language::default(),
        disk,
        reading: ASKED,
    }
}

/// 画面の側の判定（[`Document::judge_save`]）と、書く仕事が書く直前の印 `now` で確かめる条件
/// （[`Document::write_if`]）を合わせた、保存の結末
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Saving {
    Write,
    /// 書く。ほかで書き換えられたものを押し切って上書きする（Shell がログに書く）
    WriteOverOtherChanges,
    ReadOnly,
    /// 書く直前に確かめて、書かない
    ChangedElsewhere,
    Reading,
    AfterWriting,
}

fn saving(file: &Document, force: SaveForce, now: Option<DiskStamp>) -> Saving {
    match file.judge_save(force) {
        SaveVerdict::ReadOnly => Saving::ReadOnly,
        SaveVerdict::Reading => Saving::Reading,
        SaveVerdict::AfterWriting => Saving::AfterWriting,
        SaveVerdict::Write => match file.write_if(force).check(now) {
            Err(_) => Saving::ChangedElsewhere,
            Ok(()) if file.changed_elsewhere(now) => Saving::WriteOverOtherChanges,
            Ok(()) => Saving::Write,
        },
    }
}

/// 自分のファイルへの保存: 読んだときの印と今の印が違えば止める。`!` を付けた書き込み（`:w!`）とパレットの上書きは
/// 通す（押し切ったと答える）。保存・読み直しのあとは、そのときの印と比べる
#[test]
fn saving_stops_when_the_file_was_changed_elsewhere() {
    let read = stamp(1, 4);
    let mut file = read_with(Some(read));
    assert_eq!(
        saving(&file, SaveForce::Unforced, Some(read)),
        Saving::Write
    );
    let elsewhere = stamp(2, 9);
    assert!(file.changed_elsewhere(Some(elsewhere)));
    assert_eq!(
        saving(&file, SaveForce::Unforced, Some(elsewhere)),
        Saving::ChangedElsewhere
    );
    assert_eq!(
        saving(&file, SaveForce::OtherChanges, Some(elsewhere)),
        Saving::WriteOverOtherChanges
    );
    assert_eq!(
        saving(&file, SaveForce::from(Overwrite::Forced), Some(elsewhere)),
        Saving::WriteOverOtherChanges
    );
    // 消えていれば、今までどおり保存する（作り直す）
    assert_eq!(saving(&file, SaveForce::Unforced, None), Saving::Write);

    // 上書きして保存した: 次はいま書いたものと比べる
    let written = stamp(3, 4);
    assert_eq!(
        file.handle(saved_with(Some(written)), &config()),
        [DocumentEffect::Persist]
    );
    assert_eq!(file.disk(), KnownDisk::Stamp(written));
    assert_eq!(
        saving(&file, SaveForce::Unforced, Some(written)),
        Saving::Write
    );
    assert_eq!(
        saving(&file, SaveForce::Unforced, Some(elsewhere)),
        Saving::ChangedElsewhere
    );

    // 読み直した: 次は読み直したものと比べる
    file.handle(reloaded_with(Some(elsewhere)), &config());
    assert_eq!(file.disk(), KnownDisk::Stamp(elsewhere));
    assert_eq!(
        saving(&file, SaveForce::Unforced, Some(elsewhere)),
        Saving::Write
    );
}

/// 保存の書く仕事に添える条件: 押し切らなければ覚えている状態のまま（新しいファイルなら、まだないまま）なら書き、
/// ほかの変更を押し切るならいつでも書く
#[test]
fn the_write_condition_keeps_the_known_disk_unless_forced() {
    let read = stamp(1, 4);
    let file = read_with(Some(read));
    assert_eq!(
        file.write_if(SaveForce::Unforced),
        WriteIf::Unchanged(KnownDisk::Stamp(read))
    );
    assert_eq!(file.write_if(SaveForce::OtherChanges), WriteIf::Always);
    assert_eq!(file.write_if(SaveForce::Forced), WriteIf::Always);
    assert_eq!(
        new_file().write_if(SaveForce::Unforced),
        WriteIf::Unchanged(KnownDisk::Absent)
    );
}

/// 新しいファイルとして開いた（ファイルがなかった）タブ: 空の中身
fn new_file() -> Document {
    Document::from_file(
        PathBuf::from("/tmp/a.txt"),
        &loaded("", TextEncoding::Utf8, LineEnding::Lf),
        Language::default(),
        KnownDisk::Absent,
    )
}

/// 新しいファイルのタブは、保存していない変更がなく、閉じても確かめない。手付かずならセッションに残さない
/// （戻すときにファイルがなく、開けないため）。消えたファイルとしても扱わない
#[test]
fn an_untouched_new_file_closes_without_asking_and_is_not_kept() {
    let file = new_file();
    assert!(file.is_new_file());
    assert_eq!(file.changes(), Changes::Saved);
    assert_eq!(file.close_check(&StringText::new("")), CloseCheck::Close);
    assert!(!file.keeps_in_session());
    assert!(!file.file_gone(None));
}

/// 新しいファイルを保存する前に、ほかで同じ名前のファイルができていたら止める（Neovim の W13 と同じ考え）。
/// `!` とパレットの上書きは押し切る。まだなければ書く
#[test]
fn a_file_made_elsewhere_before_saving_a_new_file_stops_the_save() {
    let file = new_file();
    assert_eq!(saving(&file, SaveForce::Unforced, None), Saving::Write);
    let made = stamp(1, 4);
    assert_eq!(
        saving(&file, SaveForce::Unforced, Some(made)),
        Saving::ChangedElsewhere
    );
    assert_eq!(
        saving(&file, SaveForce::Forced, Some(made)),
        Saving::WriteOverOtherChanges
    );
}

/// 保存したら、ふつうのファイルのタブになる（次はいま書いたものと比べる）
#[test]
fn saving_a_new_file_makes_it_an_ordinary_file() {
    let mut file = new_file();
    let written = stamp(1, 0);
    file.handle(saved_with(Some(written)), &config());
    assert!(!file.is_new_file());
    assert_eq!(file.disk(), KnownDisk::Stamp(written));
}

/// 手付かずの新しいファイルのタブに戻ったとき、ほかでファイルができていれば読み直してもらう（まだなければ何もしない）
#[test]
fn returning_to_an_untouched_new_file_made_elsewhere_reads_it() {
    let mut file = new_file();
    let none = file.handle(
        DocumentEvent::Returned {
            disk: None,
            can_redo: false,
        },
        &config(),
    );
    assert_eq!(none, []);
    let made = stamp(1, 4);
    let effects = file.handle(
        DocumentEvent::Returned {
            disk: Some(made),
            can_redo: false,
        },
        &config(),
    );
    assert!(
        matches!(effects[..], [DocumentEffect::ReadAgain { disk, .. }] if disk == made),
        "{effects:?}"
    );
}

/// 書いた新しいファイルのタブはセッションに残し、戻しても新しいファイルのまま（ほかで作られたら気づく）
#[test]
fn an_edited_new_file_is_kept_as_a_new_file() {
    let mut file = new_file();
    file.handle(edited(1), &config());
    assert!(file.keeps_in_session());
    let snapshot = file.snapshot();
    assert_eq!(snapshot.disk, KnownDisk::Absent);
    let restored = Document::restore(snapshot, "x");
    assert!(restored.is_new_file());
    assert!(restored.changed_elsewhere(Some(stamp(1, 4))));
}

/// 読み取り専用のタブは、まず読み取り専用で止める（ほかで書き換えられていても、読み取り専用と答える）。
/// `!` は両方を押し切り、パレットの上書きは読み取り専用を押し切らない
#[test]
fn a_read_only_tab_is_judged_read_only_first() {
    let read = stamp(1, 4);
    let mut file = read_with(Some(read));
    file.handle(DocumentEvent::ToggleReadOnly, &config());
    let elsewhere = Some(stamp(2, 9));
    for now in [Some(read), elsewhere, None] {
        for force in [SaveForce::Unforced, SaveForce::OtherChanges] {
            assert_eq!(saving(&file, force, now), Saving::ReadOnly);
        }
    }
    assert_eq!(saving(&file, SaveForce::Forced, Some(read)), Saving::Write);
    assert_eq!(
        saving(&file, SaveForce::Forced, elsewhere),
        Saving::WriteOverOtherChanges
    );
}

/// 印を持たないもの（無題のタブ・印を取れなかったファイル。それを戻したタブも）は確かめない
#[test]
fn documents_without_a_stamp_are_not_checked() {
    let any = Some(stamp(7, 7));
    assert!(!Document::untitled().changed_elsewhere(any));
    assert!(!read_with(None).changed_elsewhere(any));
    let restored = Document::restore(read_with(None).snapshot(), "");
    assert!(!restored.changed_elsewhere(any));
}

/// 印はセッションに残す: 保存していない変更を残して戻したタブは、前の起動で読んだ・保存したときの印と比べる
/// （閉じている間にほかで書き換えられたことに気づく）
#[test]
fn a_restored_document_keeps_the_stamp_it_had() {
    let read = stamp(1, 4);
    let mut file = read_with(Some(read));
    file.handle(edited(1), &config());
    let snapshot = file.snapshot();
    assert_eq!(snapshot.disk, KnownDisk::Stamp(read));
    let mut restored = Document::restore(snapshot, "xabc\n");
    assert_eq!(restored.disk(), KnownDisk::Stamp(read));
    assert!(!restored.changed_elsewhere(Some(read)));
    let elsewhere = stamp(2, 9);
    assert!(restored.changed_elsewhere(Some(elsewhere)));
    assert_eq!(
        saving(&restored, SaveForce::Unforced, Some(elsewhere)),
        Saving::ChangedElsewhere
    );
    assert_eq!(
        restored.handle(returned(Some(elsewhere)), &config()),
        [DocumentEffect::Notify(DocumentNotice::ChangedOnDisk(
            KeyStyle::Vim
        ))]
    );
}

/// タブに戻った（ディスクの今の印は `disk`。やり直せる段はない）
fn returned(disk: Option<DiskStamp>) -> DocumentEvent {
    DocumentEvent::Returned {
        disk,
        can_redo: false,
    }
}

/// やり直せる段があるときに、タブに戻った（ディスクの今の印は `disk`）
fn returned_with_redo(disk: Option<DiskStamp>) -> DocumentEvent {
    DocumentEvent::Returned {
        disk,
        can_redo: true,
    }
}

/// 読み直してと頼んだ（世代は頼んだあとの今のもの）
fn read_again(file: &Document, disk: DiskStamp) -> [DocumentEffect; 1] {
    [DocumentEffect::ReadAgain {
        disk,
        ticket: file.disk_ticket(),
    }]
}

/// 保存していない変更がないタブに戻ったとき、ほかで書き換えられていれば読み直してもらう（読む前の印も渡す）。
/// 書き換えられていない・消えた・印を持たない（無題のタブ）なら何もしない
#[test]
fn returning_to_a_tab_without_changes_reads_the_file_again() {
    let read = stamp(1, 4);
    let mut file = read_with(Some(read));
    assert_eq!(file.handle(returned(Some(read)), &config()), []);
    assert_eq!(file.handle(returned(None), &config()), []);
    let elsewhere = stamp(2, 9);
    assert_eq!(
        file.handle(returned(Some(elsewhere)), &config()),
        read_again(&file, elsewhere)
    );
    let mut untitled = Document::untitled();
    assert_eq!(untitled.handle(returned(Some(elsewhere)), &config()), []);
}

/// 保存していない変更があれば読み直さず、保存の前に止めたときと同じ知らせを出す（キーの流儀に合わせる）。
/// 知らせたあとも、保存は止めたまま
#[test]
fn returning_to_an_edited_tab_tells_instead_of_reading() {
    for keymap in [KeyStyle::Vim, KeyStyle::Plain] {
        let mut config = config();
        config.keymap = keymap;
        let mut file = read_with(Some(stamp(1, 4)));
        file.handle(edited(1), &config);
        let elsewhere = Some(stamp(2, 9));
        assert_eq!(
            file.handle(returned(elsewhere), &config),
            [DocumentEffect::Notify(DocumentNotice::ChangedOnDisk(
                keymap
            ))]
        );
        assert_eq!(
            saving(&file, SaveForce::Unforced, elsewhere),
            Saving::ChangedElsewhere
        );
    }
}

/// 同じ書き換え（同じ印）には 1 度だけ応じ、戻るたびに繰り返さない。また書き換えられたら、また応じる。
/// 応じた印は、保存したら忘れる（あとで同じ印に戻されても、保存したものと違えば応じる）
#[test]
fn returning_answers_each_change_elsewhere_once() {
    let mut file = read_with(Some(stamp(1, 4)));
    file.handle(edited(1), &config());
    let told = [DocumentEffect::Notify(DocumentNotice::ChangedOnDisk(
        KeyStyle::Vim,
    ))];
    assert_eq!(file.handle(returned(Some(stamp(2, 9))), &config()), told);
    assert_eq!(file.handle(returned(Some(stamp(2, 9))), &config()), []);
    assert_eq!(file.handle(returned(Some(stamp(3, 9))), &config()), told);
    assert_eq!(file.handle(returned(Some(stamp(3, 9))), &config()), []);
    // 押し切って保存し、そのあとでほかのアプリが前の印のファイルに戻した
    file.handle(saved_with(Some(stamp(4, 4))), &config());
    assert_eq!(
        file.handle(returned(Some(stamp(3, 9))), &config()),
        read_again(&file, stamp(3, 9))
    );
}

/// 応じたあとで保存していない変更のあり・なしが変わったら、同じ書き換えにももう 1 度応じる: 知らせたあとに
/// 元に戻して変更がなくなり、やり直せる段もなければ読み直し、読み直せなかったあとに編集したら知らせる
#[test]
fn returning_answers_again_when_the_unsaved_changes_come_or_go() {
    let elsewhere = stamp(2, 9);
    let told = [DocumentEffect::Notify(DocumentNotice::ChangedOnDisk(
        KeyStyle::Vim,
    ))];
    let mut file = read_with(Some(stamp(1, 4)));
    file.handle(edited(1), &config());
    assert_eq!(file.handle(returned(Some(elsewhere)), &config()), told);
    // 元に戻して、読んだときの版になった
    file.handle(edited(0), &config());
    assert_eq!(
        file.handle(returned(Some(elsewhere)), &config()),
        read_again(&file, elsewhere)
    );
    // 読み直せなかった（読み直しの結果が届かない）。そのあとは同じ書き換えに繰り返さない
    assert_eq!(file.handle(returned(Some(elsewhere)), &config()), []);
    file.handle(edited(2), &config());
    assert_eq!(file.handle(returned(Some(elsewhere)), &config()), told);
}

/// やり直せる段があれば、保存していない変更がなくても、読んで中身を比べるだけ（読み直すと、元に戻した変更へ
/// やり直しで戻れなくなる）。違えば置き換えずに知らせる。知らせたあとは、変更かやり直せる段が残るうちは同じ
/// 書き換えに繰り返さず、どちらもなくなったら（やり直しを使い切って、保存した版に戻った）読み直す。知らせたあとも、
/// 保存は止めたまま
#[test]
fn returning_while_it_can_redo_tells_instead_of_reading_a_different_text() {
    let elsewhere = stamp(2, 9);
    let mut file = read_with(Some(stamp(1, 4)));
    file.handle(edited(1), &config());
    // 元に戻して、読んだときの版になった（打った分へやり直せる）
    file.handle(edited(0), &config());
    assert_eq!(file.changes(), Changes::Saved);
    assert_eq!(
        file.handle(returned_with_redo(Some(elsewhere)), &config()),
        read_again(&file, elsewhere)
    );
    assert_eq!(
        file.handle(different_text_read_again(elsewhere), &config()),
        [DocumentEffect::Notify(DocumentNotice::ChangedOnDisk(
            KeyStyle::Vim,
        ))]
    );
    assert_eq!(file.disk(), KnownDisk::Stamp(stamp(1, 4)));
    assert_eq!(
        saving(&file, SaveForce::Unforced, Some(elsewhere)),
        Saving::ChangedElsewhere
    );
    assert_eq!(
        file.handle(returned_with_redo(Some(elsewhere)), &config()),
        []
    );
    // やり直して打った分に戻った（変更がある）・また元に戻した（やり直せる段がある）
    file.handle(edited(1), &config());
    assert_eq!(file.handle(returned(Some(elsewhere)), &config()), []);
    file.handle(edited(0), &config());
    assert_eq!(
        file.handle(returned_with_redo(Some(elsewhere)), &config()),
        []
    );
    // やり直せる段がなくなった
    assert_eq!(
        file.handle(returned(Some(elsewhere)), &config()),
        read_again(&file, elsewhere)
    );
}

/// やり直せる段があっても、読んだ中身が同じなら（`touch`・整形ツールが同じ結果を書いた）、黙って印だけ覚え直す
/// （テキストも履歴も触らないので、やり直しの段は残る）。次の保存は止めない
#[test]
fn returning_while_it_can_redo_takes_the_stamp_of_the_same_text() {
    let touched = stamp(2, 4);
    let mut file = read_with(Some(stamp(1, 4)));
    file.handle(edited(1), &config());
    file.handle(edited(0), &config());
    assert_eq!(
        file.handle(returned_with_redo(Some(touched)), &config()),
        read_again(&file, touched)
    );
    let same = same_text_read_again(TextEncoding::Utf8, LineEnding::Lf, touched);
    assert_eq!(file.handle(same, &config()), [DocumentEffect::Persist]);
    assert_eq!(file.disk(), KnownDisk::Stamp(touched));
    assert_eq!(
        saving(&file, SaveForce::Unforced, Some(touched)),
        Saving::Write
    );
    assert_eq!(
        file.handle(returned_with_redo(Some(touched)), &config()),
        []
    );
}

/// 読み直してと頼んだあと何もなければ（読み直しを待っている・読めなかった）、同じ書き換えに繰り返さない。届く前に
/// 編集して元に戻したら、頼んだ読み直しは古い（Shell が捨てる）ので、変更がなくても同じ書き換えにもう 1 度頼む
#[test]
fn returning_asks_again_after_a_dropped_reload() {
    let elsewhere = stamp(2, 9);
    let mut file = read_with(Some(stamp(1, 4)));
    assert_eq!(
        file.handle(returned(Some(elsewhere)), &config()),
        read_again(&file, elsewhere)
    );
    let asked = file.disk_ticket();
    assert_eq!(file.handle(returned(Some(elsewhere)), &config()), []);
    file.handle(edited(1), &config());
    file.handle(edited(0), &config());
    assert_eq!(file.changes(), Changes::Saved);
    assert!(!file.is_current(asked));
    let before = file.disk_ticket();
    assert_eq!(
        file.handle(returned(Some(elsewhere)), &config()),
        read_again(&file, elsewhere)
    );
    // 頼み直した読み直しは新しい世代で頼む（頼み直す前に尋ねたものは古い）
    assert!(!file.is_current(before));
}

/// 裏でディスクに尋ねた結果が古いかを見分ける世代は、保存・読み直し・編集（文字コードを変えたのも）・読み直しの
/// 依頼で変わり、（読み直しを頼まずに）タブに戻る・カーソルを動かす・読み取り専用を切り替えるでは変わらない
#[test]
fn the_disk_ticket_changes_with_saves_reloads_and_edits() {
    let mut file = read_with(Some(stamp(1, 4)));
    let ticket = file.disk_ticket();
    for event in [
        DocumentEvent::CursorMoved(3),
        returned(Some(stamp(1, 4))),
        DocumentEvent::ToggleReadOnly,
        DocumentEvent::ToggleReadOnly,
    ] {
        file.handle(event.clone(), &config());
        assert_eq!(file.disk_ticket(), ticket, "{event:?}");
    }
    for event in [
        edited(1),
        saved_with(Some(stamp(2, 4))),
        // 同じ印で保存し直しても（時刻の粗いファイルシステム）
        saved_with(Some(stamp(2, 4))),
        reloaded_with(Some(stamp(3, 4))),
        // ほかで書き換えられていて、読み直しを頼んだ（先に頼んだ読み直しは古くなる）
        returned(Some(stamp(4, 4))),
        DocumentEvent::SetEncoding(TextEncoding::ShiftJis),
    ] {
        let before = file.disk_ticket();
        file.handle(event.clone(), &config());
        assert_ne!(file.disk_ticket(), before, "{event:?}");
    }
}

/// 読み直したあとのカーソルの所: Vim を使わないなら、改行で終わるテキストの終わりの空の行も行に数える（Vim を使うなら
/// Vim と同じく数えない）
#[test]
fn a_kept_cursor_counts_the_trailing_line_only_without_vim() {
    let text = StringText::new("ab\ncd\n");
    let kept = |line, keeping| {
        KeptCursor {
            line,
            byte: 0,
            keeping,
        }
        .offset_in(&text)
    };
    assert_eq!(kept(2, CursorKeeping::Plain), 6);
    assert_eq!(kept(9, CursorKeeping::Plain), 6);
    assert_eq!(kept(2, CursorKeeping::Vim), 3);
    assert_eq!(kept(2, CursorKeeping::VimOnChar), 3);
}

/// 読み直したあとのカーソルは、書記素（結合文字や絵文字の並びを含む、見た目の 1 文字）の途中ならその頭に置く
#[test]
fn a_kept_cursor_lands_on_the_head_of_a_grapheme() {
    // e と結合するアクセント（2〜3 バイト目）、ZWJ でつないだ家族の絵文字（18 バイト）
    let text =
        StringText::new("xe\u{301}y\n\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}z\nae\u{301}");
    let kept = |line, byte, keeping| {
        KeptCursor {
            line,
            byte,
            keeping,
        }
        .offset_in(&text)
    };
    assert_eq!(kept(0, 2, CursorKeeping::Vim), 1);
    assert_eq!(kept(0, 3, CursorKeeping::Vim), 1);
    assert_eq!(kept(0, 4, CursorKeeping::Vim), 4);
    assert_eq!(kept(1, 4, CursorKeeping::Vim), 6);
    assert_eq!(kept(1, 17, CursorKeeping::Vim), 6);
    assert_eq!(kept(1, 18, CursorKeeping::Vim), 24);
    // 行の終わりより後ろ: 文字の上に置くなら最後の書記素の頭
    assert_eq!(kept(0, 9, CursorKeeping::Plain), 5);
    assert_eq!(kept(0, 9, CursorKeeping::VimOnChar), 4);
    assert_eq!(kept(2, 9, CursorKeeping::VimOnChar), 27);
    assert_eq!(kept(2, 9, CursorKeeping::Vim), 30);
}

/// 読み直したときは、カーソルを読む前と同じ行と列（バイト）に置く（Neovim と同じ）。読み直したテキストの端に丸め
/// （改行で終わるテキストの終わりの空の行は、Vim と同じく行に数えない）、文字の途中なら文字の頭へ。ほかで書き換え
/// られたので読み直したときは読み直したと知らせ、頼まれて読み直したとき（`:e!`）はカーソルの行を画面の真ん中に置く
/// （知らせない。開き直したと Shell が知らせる）
#[test]
fn reading_again_keeps_the_line_and_column_of_the_cursor() {
    let mut file = read_with(Some(stamp(1, 4)));
    let again = |text: &str, reading| DocumentEvent::Loaded {
        path: PathBuf::from("/tmp/a.txt").into(),
        document: loaded(text, TextEncoding::Utf8, LineEnding::Lf),
        language: language("Plain Text"),
        detected_before: Language::default(),
        disk: Some(stamp(2, 9)),
        reading,
    };
    let changed = |line, byte| Reading::ChangedElsewhere {
        cursor: KeptCursor {
            line,
            byte,
            keeping: CursorKeeping::Vim,
        },
    };
    // 2 行目の 5 バイト目は `い` の途中
    assert_eq!(
        file.handle(again("one\nあいう\n", changed(1, 4)), &config()),
        [
            DocumentEffect::Reload {
                text: "one\nあいう\n".into()
            },
            DocumentEffect::MoveCursor(4 + 3),
            DocumentEffect::Highlight,
            DocumentEffect::Persist,
            DocumentEffect::Notify(DocumentNotice::Reloaded),
        ]
    );
    assert_eq!(file.disk(), KnownDisk::Stamp(stamp(2, 9)));
    // 短くなっていれば、端に丸める
    let shorter = file.handle(again("ab\n", changed(4, 9)), &config());
    assert!(
        shorter.contains(&DocumentEffect::MoveCursor(2)),
        "{shorter:?}"
    );
    let emptied = file.handle(again("", changed(4, 9)), &config());
    assert!(
        emptied.contains(&DocumentEffect::MoveCursor(0)),
        "{emptied:?}"
    );
    // 文字の上に置くなら（Normal モード）、行の終わりより後ろは最後の文字へ
    let on_char = Reading::ChangedElsewhere {
        cursor: KeptCursor {
            line: 4,
            byte: 9,
            keeping: CursorKeeping::VimOnChar,
        },
    };
    let shorter = file.handle(again("ab\n", on_char), &config());
    assert!(
        shorter.contains(&DocumentEffect::MoveCursor(1)),
        "{shorter:?}"
    );
    let asked = Reading::Asked {
        cursor: KeptCursor {
            line: 1,
            byte: 1,
            keeping: CursorKeeping::VimOnChar,
        },
    };
    assert_eq!(
        file.handle(again("one\ntwo\n", asked), &config()),
        [
            DocumentEffect::Reload {
                text: "one\ntwo\n".into()
            },
            DocumentEffect::MoveCursor(5),
            DocumentEffect::Highlight,
            DocumentEffect::Persist,
            DocumentEffect::CenterCursorLine,
        ]
    );
}

/// 読み直したときの言語: 今の言語がファイルの名前と読む前の中身から決めたものと同じなら、読んだ中身から決めたものに
/// する（`#!` を書き足されたなど）。違えば（言語のメニューで選んだ）今の言語を保つ
#[test]
fn reading_again_detects_the_language_again_unless_chosen() {
    let again = |detected_before: &str| DocumentEvent::Loaded {
        path: PathBuf::from("/tmp/script").into(),
        document: loaded(
            "#!/usr/bin/env python\n",
            TextEncoding::Utf8,
            LineEnding::Lf,
        ),
        language: language("Python"),
        detected_before: language(detected_before),
        disk: None,
        reading: ASKED,
    };
    let mut detected = from_file("/tmp/script", &decoded(""));
    detected.handle(again("Plain Text"), &config());
    assert_eq!(detected.language().name(), "Python");
    let mut chosen = from_file("/tmp/script", &decoded(""));
    chosen.handle(DocumentEvent::SetLanguage(language("Rust")), &config());
    chosen.handle(again("Plain Text"), &config());
    assert_eq!(chosen.language().name(), "Rust");
}

/// 読み直したテキストが今のものと同じなら（`touch` だけ）、置き換えも知らせもせず、印と付帯情報だけを読んだものに
/// する（次の保存は止めない）。言語はそのまま。次に届く変化は利用者の編集
#[test]
fn reading_the_same_text_again_only_takes_the_stamp() {
    let mut file = read_with(Some(stamp(1, 4)));
    file.handle(DocumentEvent::SetLanguage(language("Rust")), &config());
    let touched = stamp(2, 4);
    assert_eq!(
        file.handle(returned(Some(touched)), &config()),
        read_again(&file, touched)
    );
    let same = same_text_read_again(TextEncoding::Utf8, LineEnding::Lf, touched);
    assert_eq!(file.handle(same, &config()), [DocumentEffect::Persist]);
    assert_eq!(file.disk(), KnownDisk::Stamp(touched));
    assert_eq!(
        saving(&file, SaveForce::Unforced, Some(touched)),
        Saving::Write
    );
    assert_eq!(file.language().name(), "Rust");
    assert_eq!(file.changes(), Changes::Saved);
    file.handle(edited(1), &config());
    assert_eq!(file.changes(), Changes::Unsaved);
}

/// テキストが同じでも、文字コード（BOM のあり・なしも）か改行コードが変わっていれば、読み直したと知らせる
/// （次の保存は、読んだもので書く）
#[test]
fn reading_the_same_text_in_another_format_tells() {
    let reloaded = [
        DocumentEffect::Persist,
        DocumentEffect::Notify(DocumentNotice::Reloaded),
    ];
    for (encoding, line_ending) in [
        (TextEncoding::Utf8, LineEnding::Crlf),
        (TextEncoding::Utf8Bom, LineEnding::Lf),
    ] {
        let mut file = read_with(Some(stamp(1, 4)));
        let same = same_text_read_again(encoding, line_ending, stamp(2, 4));
        assert_eq!(file.handle(same, &config()), reloaded);
        assert_eq!(file.encoding(), encoding);
        assert_eq!(file.line_endings().line, line_ending);
    }
}

/// タブに戻って読み直したら、テキストは今のもの（`abc`）と同じだった
fn same_text_read_again(
    encoding: TextEncoding,
    line_ending: LineEnding,
    disk: DiskStamp,
) -> DocumentEvent {
    DocumentEvent::Loaded {
        path: PathBuf::from("/tmp/a.txt").into(),
        document: loaded("abc\n", encoding, line_ending),
        language: Language::default(),
        detected_before: Language::default(),
        disk: Some(disk),
        reading: Reading::Unchanged,
    }
}

/// タブに戻って読み直したら、テキストは今のもの（`abc`）と違った
fn different_text_read_again(disk: DiskStamp) -> DocumentEvent {
    DocumentEvent::Loaded {
        path: PathBuf::from("/tmp/a.txt").into(),
        document: loaded("from elsewhere\n", TextEncoding::Utf8, LineEnding::Lf),
        language: Language::default(),
        detected_before: Language::default(),
        disk: Some(disk),
        reading: Reading::ChangedElsewhere {
            cursor: KeptCursor {
                line: 0,
                byte: 0,
                keeping: CursorKeeping::Vim,
            },
        },
    }
}

/// 止めたときの知らせには、抜け道を添える: Vim なら `:w!` `:e!`、Vim を使わないならパレットの項目
#[test]
fn the_changed_on_disk_notice_names_the_way_out_for_each_key_style() {
    let vim = DocumentNotice::ChangedOnDisk(KeyStyle::Vim).to_string();
    assert!(vim.contains(":w!") && vim.contains(":e!"), "{vim}");
    let plain = DocumentNotice::ChangedOnDisk(KeyStyle::Plain).to_string();
    assert!(!plain.contains(":w!"), "{plain}");
    assert!(plain.contains("Save (Overwrite Other Changes)"), "{plain}");
    assert!(plain.contains("Reload File"), "{plain}");
}

/// 判定を、ディスクとのやり取りの模型と比べる（性質テスト）
mod disk_model {
    use proptest::prelude::*;

    use super::*;

    /// 起きること
    #[derive(Debug, Clone)]
    enum Step {
        /// ほかのアプリが書いた（大きさ）。消えていれば作った
        WriteElsewhere(u64),
        /// ほかのアプリが消した
        RemoveElsewhere,
        /// zz で保存する（何を押し切るか）。書いたら、書いたものの大きさ
        Save(SaveForce, u64),
        /// zz で読み直す（`:e!`。ファイルがなければ読めず、何も変わらない）
        Reload,
        /// zz で編集する（保存していない変更ができる）
        Edit,
        /// zz で元に戻して、読んだ・保存した版に戻る（保存していない変更がなくなる。その版がなければ何もしない）。
        /// 戻した変更へは、やり直しで戻れる
        Undo,
        /// zz でやり直しを使い切る（元に戻した変更があれば、最後の版に戻る）
        Redo,
        /// タブに戻る。読み直してと頼まれたら、読める（`true`）か読めない（`false`）
        Return(bool),
        /// zz を閉じて、次に起動する（セッションから戻す）
        Restart,
    }

    fn step() -> impl Strategy<Value = Step> {
        let force = prop_oneof![
            Just(SaveForce::Unforced),
            Just(SaveForce::OtherChanges),
            Just(SaveForce::Forced),
        ];
        prop_oneof![
            (0..4u64).prop_map(Step::WriteElsewhere),
            Just(Step::RemoveElsewhere),
            (force, 0..4u64).prop_map(|(force, len)| Step::Save(force, len)),
            Just(Step::Reload),
            Just(Step::Edit),
            Just(Step::Undo),
            Just(Step::Redo),
            any::<bool>().prop_map(Step::Return),
            Just(Step::Restart),
        ]
    }

    /// 模型: 今のほかの書き換えに、タブに戻ったときどう応じたか
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Noticed {
        /// 知らせた（読み直して失うもの（変更かやり直せる段）がなくなるまでは応じた）
        Told,
        /// 読み直して（比べて）と頼んだ（読めなかった）
        Reading,
    }

    /// 模型: 読み直してと頼んだ（読めなかった）あとで編集した・元に戻した。読み直しが届いていても捨てるので、
    /// 同じ書き換えにも応じ直す（知らせたなら、変更のあり・なしで決める）
    fn forget_reading(noticed: &mut Option<Noticed>) {
        if *noticed == Some(Noticed::Reading) {
            *noticed = None;
        }
    }

    /// 読み直す: 読み込んで、置き換えの結果のテキストの変化（新しい版）も届く。`edits` は今までの版の数
    fn reload(document: &mut Document, disk: Option<DiskStamp>, edits: &mut usize) {
        document.handle(reloaded_with(disk), &config());
        *edits += 1;
        document.handle(edited(*edits), &config());
    }

    proptest! {
        // 応じ直すかの食い違いは、書き換え・編集・戻る・元に戻す・戻るのような 5 手ほどが続いて初めて出る。
        // 既定の 256 例ではまず引かないので、既定の 8 倍（2048 例）にする（それでも 1 秒かからない）。
        // 既定の件数に掛けるので、`PROPTEST_CASES` で既定を変えると同じ倍率で変わる
        #![proptest_config(ProptestConfig::with_cases(ProptestConfig::default().cases.saturating_mul(8)))]

        /// 確かめる保存（`Unforced`）が止まるのは、ファイルがあって、最後に zz が読んだ・書いたあとにほかのアプリが
        /// 書いたときだけ。押し切る保存はいつも書き、ほかのアプリが書いていれば押し切ったと答える（書き込みごとに
        /// 時刻は進むので、印は同じにならない）。
        /// タブに戻ったときは、同じときに限って、まだ応じていなければ応じる: 保存していない変更があれば知らせ、
        /// なければ読み直す（読めなければそのまま。保存は止めたまま）。やり直せる段があれば、読んで比べ、（ほかの
        /// アプリが書いたものは違うので）置き換えずに知らせる（保存は止めたまま）。知らせたあとで変更かやり直せる段の
        /// あり・なしが変わったら、同じ書き換えにももう 1 度応じる。読み直してと頼んだあとで編集した・元に戻した・やり直した
        /// ときも（届いた読み直しは捨てる）。
        /// zz を閉じて起動し直しても同じ（保存していない変更を残したタブは、閉じている間の書き換えにも気づく）
        #[test]
        fn saving_is_blocked_exactly_after_writes_elsewhere(
            first_len in 0..4u64,
            steps in proptest::collection::vec(step(), 0..24),
        ) {
            let mut clock = 1;
            let mut disk = Some(stamp(clock, first_len));
            let mut document = read_with(disk);
            // 模型: 最後に zz が読んだ・書いたあとに、ほかのアプリが書いたか
            let mut written_elsewhere = false;
            // 模型: 保存していない変更があるか・やり直せる段があるか・今のほかの書き換えに、タブに戻ったときもう
            // 応じたか（[`Noticed`]）・読んだ・保存した版（何回目の編集の版か。ないこともある）
            let mut unsaved = false;
            let mut redo = false;
            let mut noticed: Option<Noticed> = None;
            let mut edits = 0;
            let mut saved_at = Some(0);
            for step in steps {
                match step {
                    Step::WriteElsewhere(len) => {
                        clock += 1;
                        disk = Some(stamp(clock, len));
                        written_elsewhere = true;
                        noticed = None;
                    }
                    Step::RemoveElsewhere => {
                        disk = None;
                        written_elsewhere = false;
                    }
                    Step::Save(force, len) => {
                        let changed = disk.is_some() && written_elsewhere;
                        let expected = match (changed, force) {
                            (false, _) => Saving::Write,
                            (true, SaveForce::Unforced) => Saving::ChangedElsewhere,
                            (true, _) => Saving::WriteOverOtherChanges,
                        };
                        prop_assert_eq!(saving(&document, force, disk), expected);
                        if expected != Saving::ChangedElsewhere {
                            clock += 1;
                            disk = Some(stamp(clock, len));
                            document.handle(saved_with(disk), &config());
                            written_elsewhere = false;
                            unsaved = false;
                            saved_at = Some(0);
                        }
                    }
                    Step::Reload => {
                        if disk.is_some() {
                            reload(&mut document, disk, &mut edits);
                            written_elsewhere = false;
                            unsaved = false;
                            redo = false;
                            saved_at = Some(edits);
                        }
                    }
                    Step::Edit => {
                        edits += 1;
                        document.handle(edited(edits), &config());
                        unsaved = true;
                        redo = false;
                        forget_reading(&mut noticed);
                    }
                    Step::Undo => {
                        if let Some(at) = saved_at {
                            document.handle(edited(at), &config());
                            redo |= unsaved;
                            unsaved = false;
                            forget_reading(&mut noticed);
                        }
                    }
                    Step::Redo => {
                        if redo {
                            document.handle(edited(edits), &config());
                            unsaved = saved_at != Some(edits);
                            redo = false;
                            forget_reading(&mut noticed);
                        }
                    }
                    Step::Return(readable) => {
                        let event = DocumentEvent::Returned { disk, can_redo: redo };
                        let effects = document.handle(event, &config());
                        let answered = match noticed {
                            Some(Noticed::Told) => unsaved || redo,
                            Some(Noticed::Reading) => true,
                            None => false,
                        };
                        let answers = disk.is_some() && written_elsewhere && !answered;
                        let told = vec![DocumentEffect::Notify(DocumentNotice::ChangedOnDisk(
                            KeyStyle::Vim,
                        ))];
                        let expected = match (answers, unsaved, disk) {
                            (true, false, Some(disk)) => vec![DocumentEffect::ReadAgain {
                                disk,
                                ticket: document.disk_ticket(),
                            }],
                            (true, true, _) => told.clone(),
                            _ => Vec::new(),
                        };
                        prop_assert_eq!(&effects, &expected);
                        if answers {
                            noticed = Some(if unsaved { Noticed::Told } else { Noticed::Reading });
                        }
                        if answers && !unsaved && readable {
                            if let Some(disk) = disk.filter(|_| redo) {
                                let read = different_text_read_again(disk);
                                prop_assert_eq!(document.handle(read, &config()), told);
                                noticed = Some(Noticed::Told);
                            } else {
                                reload(&mut document, disk, &mut edits);
                                written_elsewhere = false;
                                saved_at = Some(edits);
                            }
                        }
                    }
                    Step::Restart => {
                        let mut snapshot = document.snapshot();
                        // 保存していない変更がなければ、ファイルを読み直して戻す（Shell が読む前に取った印にする。
                        // ファイルがなければ戻せない）。あれば本文をセッションから戻し、残した印のまま
                        if !unsaved {
                            if disk.is_none() {
                                continue;
                            }
                            snapshot.disk = KnownDisk::from(disk);
                            written_elsewhere = false;
                        }
                        document = Document::restore(snapshot, "");
                        noticed = None;
                        redo = false;
                        // 戻したタブの版は新しい履歴の最初の版。保存していない変更を残したなら、保存した版はない
                        saved_at = (!unsaved).then_some(0);
                    }
                }
            }
        }
    }
}

/// 末尾に改行を足す設定（`files.final_newline = "add"`）にした設定
fn adding_final_newline() -> AppConfig {
    let mut config = config();
    config.files.final_newline = crate::config::FinalNewline::Add;
    config
}

/// 足すのは、設定が `add` で、空でなく改行で終わらないテキストだけ
#[test]
fn a_final_newline_is_added_only_to_text_without_one() {
    let document = opened();
    let add = adding_final_newline();
    assert!(document.adds_final_newline("a", false, &add));
    assert!(document.adds_final_newline("a\nb", false, &add));
    assert!(
        document.adds_final_newline("a\n ", false, &add),
        "空白だけの行でも"
    );
    assert!(!document.adds_final_newline("a\n", false, &add));
    assert!(!document.adds_final_newline("a\n\n", false, &add));
    // 空のファイルは空のまま（Vim も空のバッファは 0 バイトで書く）
    assert!(!document.adds_final_newline("", false, &add));
    // 既定は足さない
    assert!(!document.adds_final_newline("a", false, &config()));
}

/// CRLF のファイルでは、足した改行も CRLF で書く（テキストは LF で持ち、新しい行はファイルの改行コードで書く）
#[test]
fn a_final_newline_added_to_a_crlf_file_is_written_as_crlf() {
    let document = from_file("/repo/a.txt", &decoded("a\r\nb"));
    let add = adding_final_newline();
    assert!(document.adds_final_newline("a\nb", false, &add));
    let saved = document.save_line_endings("a\nb\n");
    assert_eq!(saved.apply("a\nb\n"), "a\r\nb\r\n");
    // 混在したファイルは、足した改行を一番多い改行コードで書く
    let document = from_file("/repo/a.txt", &decoded("a\r\nb\r\nc\nd"));
    let saved = document.save_line_endings("a\nb\nc\nd\n");
    assert_eq!(saved.apply("a\nb\nc\nd\n"), "a\r\nb\r\nc\nd\r\n");
}

/// 改行で終わっていたテキストを空にしてから入れ直したものは、設定によらず改行を戻して書く（Neovim と同じ）。
/// Vim が終わりの空の行を行として数えていれば、その行にも付ける。空のまま・改行で終わらなかったテキスト・
/// 保存したあと・読み直したあとは足さない
#[test]
fn a_text_emptied_and_filled_again_gets_back_its_final_newline() {
    let keep = config();
    let text = |text: &str| StringText::new(text.to_string());
    let mut document = opened();
    document.note_text(&text("a\n"));
    document.note_text(&text(""));
    assert!(!document.adds_final_newline("", false, &keep));
    document.note_text(&text("x"));
    assert!(document.adds_final_newline("x", false, &keep));
    assert!(document.adds_final_newline("x", false, &adding_final_newline()));
    assert!(!document.adds_final_newline("x\n", false, &keep));
    assert!(document.adds_final_newline("x\n", true, &keep));
    let saved = DocumentEvent::Saved {
        path: PathBuf::from("/repo/a.txt").into(),
        revision: Revision::default(),
        encoding: TextEncoding::Utf8,
        original_line_endings: None,
        original_bytes: None,
        detected: Language::default(),
        disk: None,
    };
    document.handle(saved, &keep);
    assert!(!document.adds_final_newline("x", false, &keep));
    // 改行で終わらなかったテキストを空にしたなら、改行なしのまま
    let mut document = opened();
    document.note_text(&text("a"));
    document.note_text(&text(""));
    document.note_text(&text("x"));
    assert!(!document.adds_final_newline("x", false, &keep));
}

/// 空にした編集を元に戻している間は改行を戻さず、やり直して空にした版以後に戻ったら、また戻す（空にして入れ直した
/// 1 段は、やり直すと空を通らずに入れ直したテキストに戻る）。元に戻してから新しく編集したら、空にした段はもう
/// やり直せないので忘れる
#[test]
fn undoing_the_emptying_stops_getting_back_the_final_newline_until_it_is_redone() {
    let keep = config();
    let mut document = opened();
    let change = |document: &mut Document, changed: &str, edits: usize| {
        document.note_text(&StringText::new(changed.to_string()));
        document.handle(edited(edits), &keep);
    };
    document.note_text(&StringText::new("ab\n".to_string()));
    change(&mut document, "b\n", 1);
    change(&mut document, "", 2);
    change(&mut document, "x", 3);
    assert!(document.adds_final_newline("x", false, &keep));
    // 2 段を元に戻して、空にする前の版へ
    change(&mut document, "b\n", 1);
    assert!(!document.adds_final_newline("b\n", true, &keep));
    // やり直すと、空を通らずに入れ直したテキストへ戻ることもある
    change(&mut document, "x", 3);
    assert!(document.adds_final_newline("x", false, &keep));
    // 元に戻してから新しく編集した（末尾の改行を消した）
    change(&mut document, "b\n", 1);
    change(&mut document, "b", 4);
    assert!(!document.adds_final_newline("b", false, &keep));
    change(&mut document, "b\n", 1);
    change(&mut document, "b", 4);
    assert!(!document.adds_final_newline("b", false, &keep));
}

/// 空にしたテキストに改行を戻すのは、Vim を使うときだけ（Neovim に合わせたもの。Vim を使わないときは、全部選んで
/// 貼ったときと同じくテキストのまま書く）。元に戻して読んだ・保存した版に戻ったら、空にしたことを忘れる
#[test]
fn only_vim_gets_back_the_final_newline_until_the_saved_text_comes_back() {
    let keep = config();
    let mut plain = config();
    plain.keymap = KeyStyle::Plain;
    let text = |text: &str| StringText::new(text.to_string());
    let mut document = opened();
    document.note_text(&text("a\n"));
    document.note_text(&text(""));
    document.handle(edited(1), &keep);
    document.note_text(&text("b"));
    document.handle(edited(2), &keep);
    assert!(document.adds_final_newline("b", false, &keep));
    assert!(!document.adds_final_newline("b", false, &plain));
    // 元に戻して読んだときの中身に戻り、そこから改行で終わらないテキストにした
    document.note_text(&text("a\n"));
    document.handle(edited(0), &keep);
    document.note_text(&text("a"));
    document.handle(edited(3), &keep);
    assert!(!document.adds_final_newline("a", false, &keep));
}

/// 読み取り専用のタブ（`:w!` で書く）とプレビューの間は足さない（本文を変えずに、テキストのまま書く）
#[test]
fn no_final_newline_is_added_while_edits_are_blocked() {
    let mut document = opened();
    let add = adding_final_newline();
    document.handle(DocumentEvent::ToggleReadOnly, &add);
    assert!(!document.adds_final_newline("a", false, &add));
    document.handle(DocumentEvent::ToggleReadOnly, &add);
    assert!(document.adds_final_newline("a", false, &add));
}

/// 固定長のレコードの言語のタブだけ、保存の前に気になる所を答える。比べるのは文書の文字コードと、そろった改行
/// （混在は、そろっていない）
#[test]
fn records_save_concerns_compare_the_document_with_the_layout() {
    let config = config();
    let mut languages = Languages::builtin();
    languages.add(
        crate::syntax::LanguageDefinition::parse(
            "name = \"Sample Records\"\nextensions = [\"rec\"]\n[records]\nwidth = 4\nencoding = \"Shift_JIS\"\nline_ending = \"CRLF\"\n",
        )
        .unwrap(),
    );
    let open = |file: &DecodedFile| {
        Document::from_file(
            PathBuf::from("/tmp/a.rec"),
            file,
            languages.detect("/tmp/a.rec", &file.text),
            KnownDisk::Unknown,
        )
    };
    let fits = StringText::new("01見\n02ｱｲ\n");
    let mut records = open(&loaded(
        fits.as_str(),
        TextEncoding::ShiftJis,
        LineEnding::Crlf,
    ));
    assert_eq!(records.records_save_concerns(&fits), None);
    let short = StringText::new("01見\n02\n");
    assert_eq!(
        records
            .records_save_concerns(&short)
            .and_then(|concerns| concerns.first_line()),
        Some(2)
    );
    // 文字コード・改行を定義と違うものにする
    records.handle(DocumentEvent::SetEncoding(TextEncoding::Utf8), &config);
    let concerns = records.records_save_concerns(&fits).unwrap();
    assert_eq!(concerns.expected_encoding(), Some(TextEncoding::ShiftJis));
    assert_eq!(concerns.expected_line_ending(), None);
    records.handle(DocumentEvent::SetEncoding(TextEncoding::ShiftJis), &config);
    records.handle(DocumentEvent::SetLineEnding(LineEnding::Lf), &config);
    let concerns = records.records_save_concerns(&fits).unwrap();
    assert_eq!(
        (
            concerns.expected_encoding(),
            concerns.expected_line_ending()
        ),
        (None, Some(LineEnding::Crlf))
    );
    // 改行の混在したファイル
    let mixed = open(&decoded("01見\r\n02ｱｲ\n"));
    assert!(matches!(
        mixed.line_ending_status(),
        LineEndingStatus::Mixed(_)
    ));
    assert_eq!(
        mixed
            .records_save_concerns(&fits)
            .and_then(|concerns| concerns.expected_line_ending()),
        Some(LineEnding::Crlf)
    );
    // レコードの言語でなければ尋ねない
    let plain = from_file(
        "/tmp/a.txt",
        &loaded("x", TextEncoding::Utf8, LineEnding::Lf),
    );
    assert_eq!(plain.records_save_concerns(&short), None);
}

/// 外字（標準の書き方では Shift_JIS に書けない字）のある固定長のファイルは、ファイルごとの符号の表で桁が
/// 数えられる（読んだときの符号で書ける）ので、保存のときに尋ねない。記録のないタブと、ほかの文字コードで書く
/// タブは、今までどおり「書けない字のある行」で尋ねる
#[test]
fn records_with_characters_in_the_file_codes_are_not_asked_about() {
    let config = config();
    let mut languages = Languages::builtin();
    languages.add(
        crate::syntax::LanguageDefinition::parse(
            "name = \"Sample Records\"\nextensions = [\"rec\"]\n[records]\nwidth = 4\nencoding = \"Shift_JIS\"\nline_ending = \"CRLF\"\n",
        )
        .unwrap(),
    );
    let open = |file: &DecodedFile| {
        Document::from_file(
            PathBuf::from("/tmp/a.rec"),
            file,
            languages.detect("/tmp/a.rec", &file.text),
            KnownDisk::Unknown,
        )
    };
    // 「01」と外字（`F040` = U+E000）の 4 バイトの行
    let file = decoded_as(
        &[b'0', b'1', 0xF0, 0x40, 0x0D, 0x0A],
        TextEncoding::ShiftJis,
    );
    let text = StringText::new(file.text.as_str());
    assert_eq!(text.as_str(), "01\u{E000}\n");
    let records = open(&file);
    assert_eq!(
        records
            .code_widths()
            .width_of('\u{E000}', TextEncoding::ShiftJis)
            .map(std::num::NonZeroUsize::get),
        Some(2)
    );
    assert_eq!(records.records_save_concerns(&text), None);
    // 同じ本文でも、符号の記録がなければ桁を数えられない
    let without = open(&loaded(
        text.as_str(),
        TextEncoding::ShiftJis,
        LineEnding::Crlf,
    ));
    assert_eq!(
        without
            .records_save_concerns(&text)
            .map(|concerns| concerns.lines().unencodable),
        Some(1)
    );
    // ほかの文字コードで書くことにしたら、記録は残っていても表は使わない（その文字コードでは書けない）
    let mut switched = open(&file);
    switched.handle(DocumentEvent::SetEncoding(TextEncoding::EucJp), &config);
    assert_eq!(switched.code_widths(), CodeWidths::default());
    assert_eq!(
        switched
            .records_save_concerns(&text)
            .map(|concerns| concerns.lines().unencodable),
        Some(1)
    );
}

/// 作り話の言語（名前・`sensitive`・ほかの行を選べる）
fn sample_language(name: &str, sensitive: bool, more: &str) -> Language {
    let mut languages = Languages::builtin();
    languages.add(
        crate::syntax::LanguageDefinition::parse(&format!(
            "name = \"{name}\"\nsensitive = {sensitive}\n{more}"
        ))
        .unwrap(),
    );
    languages.by_name(name).unwrap()
}

/// 言語を替えなかったときの知らせがあるか
fn kept_notice(effects: &[DocumentEffect]) -> bool {
    effects.contains(&DocumentEffect::Notify(
        DocumentNotice::SensitiveLanguageKept,
    ))
}

/// ファイルが機微な定義に当たるタブは、ほかの言語（機微な言語も）を選んでも替えず、替えられないと知らせる。
/// 同じ言語のまま見せ方（表・テキスト）を替えるのは効く。当たらないタブ（手で機微な言語を選んだファイル・無題の
/// タブ）は、選び直せば替わる
#[test]
fn a_tab_whose_file_matches_a_sensitive_definition_keeps_its_language() {
    let secret_table = sample_language("Sample Secret Table", true, "table = \",\"\n");
    let other_secret = sample_language("Sample Other Secret", true, "");
    let markdown = Languages::builtin().by_name("Markdown").unwrap();
    let file = |language: &Language| {
        Document::from_file(
            PathBuf::from("/tmp/data.zzsecret"),
            &loaded("a,b", TextEncoding::Utf8, LineEnding::Lf),
            language.clone(),
            KnownDisk::Unknown,
        )
    };
    let choose = |document: &mut Document, language: &Language, table: bool| {
        document.handle(
            DocumentEvent::Choose(LanguageChoice::of(language, table)),
            &config(),
        )
    };
    // (開いたときの言語, 選ぶ言語, 表で, 替わるか)。開いたときの見せ方は既定のままなので、同じ言語を表でも
    // テキストでも選べば見せ方が替わる
    let table: [(&Language, &Language, bool, bool); 6] = [
        (&secret_table, &markdown, false, false),
        (&secret_table, &other_secret, false, false),
        (&secret_table, &secret_table, false, true),
        (&secret_table, &secret_table, true, true),
        (&markdown, &other_secret, false, true),
        (&markdown, &markdown, false, false),
    ];
    for (opened, chosen, as_table, changes) in table {
        let mut document = file(opened);
        let before = (document.language().clone(), document.options().table);
        let effects = choose(&mut document, chosen, as_table);
        let after = (document.language().clone(), document.options().table);
        let case = format!("{} -> {} table={as_table}", opened.name(), chosen.name());
        assert_eq!(before != after, changes, "{case}");
        let refused = opened.is_sensitive() && chosen != opened;
        assert_eq!(kept_notice(&effects), refused, "{case}");
        assert_eq!(
            document.is_sensitive(),
            opened.is_sensitive() || chosen.is_sensitive(),
            "{case}"
        );
    }
    // 手で機微な言語を選んだだけのタブ（ファイル・無題）は、選び直せば守りが外れる
    for mut document in [file(&markdown), Document::untitled()] {
        choose(&mut document, &other_secret, false);
        assert!(document.is_sensitive());
        let effects = choose(&mut document, &markdown, false);
        assert!(!kept_notice(&effects));
        assert!(!document.is_sensitive());
    }
}

/// 読み直した中身が機微な定義に当たれば、手で選んだ言語によらず機微な言語にし、言語を選び直しても替えない。
/// 機微でない言語に当たるときは、手で選んだ言語を保つ
#[test]
fn reading_content_that_matches_a_sensitive_definition_wins_over_a_chosen_language() {
    let head = sample_language("Sample Secret Head", true, "first_line = '^ZZHEAD'\n");
    let markdown = Languages::builtin().by_name("Markdown").unwrap();
    let plain = Languages::builtin().plain();
    let reloaded_as = |language: &Language| DocumentEvent::Loaded {
        path: PathBuf::from("/tmp/a.txt").into(),
        document: loaded("ZZHEAD x\n", TextEncoding::Utf8, LineEnding::Lf),
        language: language.clone(),
        detected_before: plain.clone(),
        disk: None,
        reading: ASKED,
    };
    let mut document = Document::from_file(
        PathBuf::from("/tmp/a.txt"),
        &loaded("x\n", TextEncoding::Utf8, LineEnding::Lf),
        plain.clone(),
        KnownDisk::Unknown,
    );
    document.handle(DocumentEvent::SetLanguage(markdown.clone()), &config());
    document.handle(reloaded_as(&plain), &config());
    assert_eq!(document.language(), &markdown);
    document.handle(reloaded_as(&head), &config());
    assert_eq!(document.language(), &head);
    assert!(document.is_sensitive());
    let effects = document.handle(DocumentEvent::SetLanguage(markdown.clone()), &config());
    assert!(kept_notice(&effects));
}

/// 1 行目（`first_line`）だけで機微な定義に当たったタブは、読み直した中身が当たらなくなっても（ほかのアプリが 1 行目を
/// 書き換えた・書きかけの空のファイルを読んだ・別の文字コードで読み直した）、機微な言語のままにする（守りを下げない。
/// 言語を選び直すときと同じ決まり）。読み直した中身が別の機微な定義に当たれば、そちらにする
#[test]
fn a_tab_that_matched_a_sensitive_first_line_stays_sensitive_after_reading_again() {
    let head = sample_language("Sample Secret Head", true, "first_line = '^ZZHEAD'\n");
    let other_secret = sample_language("Sample Other Secret", true, "");
    let plain = Languages::builtin().plain();
    let reloaded = |text: &str, language: &Language| DocumentEvent::Loaded {
        path: PathBuf::from("/tmp/a.txt").into(),
        document: loaded(text, TextEncoding::Utf8, LineEnding::Lf),
        language: language.clone(),
        detected_before: head.clone(),
        disk: None,
        reading: ASKED,
    };
    let mut document = Document::from_file(
        PathBuf::from("/tmp/a.txt"),
        &loaded("ZZHEAD x\n", TextEncoding::Utf8, LineEnding::Lf),
        head.clone(),
        KnownDisk::Unknown,
    );
    assert!(document.is_sensitive());
    for text in ["x\n", ""] {
        document.handle(reloaded(text, &plain), &config());
        assert_eq!(document.language(), &head, "{text:?}");
        assert!(document.is_sensitive(), "{text:?}");
    }
    document.handle(reloaded("y\n", &other_secret), &config());
    assert_eq!(document.language(), &other_secret);
    // 定義から `sensitive` を外したあとは、読み直した中身の言語に従う
    let mut document = Document::from_file(
        PathBuf::from("/tmp/a.txt"),
        &loaded("ZZHEAD x\n", TextEncoding::Utf8, LineEnding::Lf),
        head.clone(),
        KnownDisk::Unknown,
    );
    let unmarked = sample_language("Sample Secret Head", false, "first_line = '^ZZHEAD'\n");
    document.handle(
        DocumentEvent::DefinitionReloaded(unmarked.clone()),
        &config(),
    );
    document.handle(
        DocumentEvent::Loaded {
            path: PathBuf::from("/tmp/a.txt").into(),
            document: loaded("x\n", TextEncoding::Utf8, LineEnding::Lf),
            language: plain.clone(),
            detected_before: unmarked,
            disk: None,
            reading: ASKED,
        },
        &config(),
    );
    assert_eq!(document.language(), &plain);
    assert!(!document.is_sensitive());
}

/// ファイルが機微な定義に当たるタブの守りは、保存・読み直し・Shell の引き直しで当たれば付き、そのあと機微でない
/// 名前で保存し直しても・読み直しで機微でない言語になっても・引き直した言語が機微でなくても外れない（タブは機微の
/// ままなので）。外れるのは、定義から `sensitive` を外して今の言語が機微でなくなったときだけ。言語を替える別の
/// 入口（`SetLanguage`）も同じく止める。戻したばかりのタブは、Shell が引き直すまで止めない
#[test]
fn whether_a_file_matches_a_sensitive_definition_follows_saves_and_reloads() {
    let secret = sample_secret(true);
    let markdown = Languages::builtin().by_name("Markdown").unwrap();
    let plain = Languages::builtin().plain();
    let choose_markdown = |document: &mut Document| {
        let choice = LanguageChoice::of(&markdown, false);
        kept_notice(&document.handle(DocumentEvent::Choose(choice), &config()))
    };
    let set_markdown = |document: &mut Document| {
        kept_notice(&document.handle(DocumentEvent::SetLanguage(markdown.clone()), &config()))
    };
    let reloaded_as = |language: &Language| DocumentEvent::Loaded {
        path: PathBuf::from("/tmp/a.txt").into(),
        document: loaded("x\n", TextEncoding::Utf8, LineEnding::Lf),
        language: language.clone(),
        detected_before: language.clone(),
        disk: None,
        reading: ASKED,
    };
    // 保存: 機微な名前で保存すると止め、機微でない名前で保存し直しても、読み直しても止める
    let mut document = Document::untitled();
    document.handle(saved_as("/tmp/a.zzsecret", secret.clone()), &config());
    assert!(choose_markdown(&mut document));
    document.handle(saved_as("/tmp/a.txt", plain.clone()), &config());
    assert!(set_markdown(&mut document));
    document.handle(reloaded_as(&plain), &config());
    assert!(choose_markdown(&mut document));
    assert!(document.is_sensitive());
    // 引き直した言語が機微でなくても止める。定義から `sensitive` を外すと止めない
    let mut document = sensitive_file();
    document.handle(DocumentEvent::Redetected(plain.clone()), &config());
    assert!(choose_markdown(&mut document));
    document.handle(
        DocumentEvent::DefinitionReloaded(sample_secret(false)),
        &config(),
    );
    assert!(!document.is_sensitive());
    assert!(!choose_markdown(&mut document));
    // 機微でない言語のファイルも、引き直して機微な定義に当たれば止める
    let mut document = Document::from_file(
        PathBuf::from("/tmp/data.zzsecret"),
        &loaded("x", TextEncoding::Utf8, LineEnding::Lf),
        plain.clone(),
        KnownDisk::Unknown,
    );
    assert!(!set_markdown(&mut document));
    document.handle(DocumentEvent::Redetected(secret.clone()), &config());
    assert!(document.is_sensitive());
    assert!(choose_markdown(&mut document));
    assert!(set_markdown(&mut document));
    assert!(document.is_sensitive());
    // 戻したばかりのタブ
    let mut restored = Document::restore(sensitive_file().snapshot(), "x");
    assert!(!choose_markdown(&mut restored));
}

// MARK: 裏のスレッドでの読み書き（読んでいる間・書いている間）

/// 読み込み中のタブ（開く・戻す読み込みの途中）は、最近開いたファイルに足さない。頼んだ読み直しの途中は足す
#[test]
fn a_tab_being_opened_is_not_remembered_as_recent() {
    let mut opening = read_with(None);
    let _ = opening.handle(DocumentEvent::OpeningStarted, &config());
    assert!(!opening.remembers_as_recent());
    let mut rereading = read_with(None);
    let _ = rereading.handle(DocumentEvent::ReadStarted, &config());
    assert!(rereading.remembers_as_recent());
}

/// 読み込み中のタブ（開く・戻す読み込み）では、読み直しを頼めない（読み込み中と知らせ、読み込みの番号も変えない）。
/// 頼んだ読み直しの途中は、もう 1 度頼める
#[test]
fn rereading_is_blocked_while_opening_but_not_while_rereading() {
    let mut opening = read_with(None);
    let _ = opening.handle(DocumentEvent::OpeningStarted, &config());
    assert_eq!(opening.file_work(), Some(FileWork::Reading));
    assert_eq!(opening.reread_blocked(), Some(DocumentNotice::FileLoading));
    let ticket = opening.read_ticket();
    let _ = opening.handle(DocumentEvent::ReadStarted, &config());
    assert_eq!(opening.read_ticket(), ticket);

    let mut rereading = read_with(None);
    assert_eq!(rereading.reread_blocked(), None);
    let _ = rereading.handle(DocumentEvent::ReadStarted, &config());
    assert_eq!(rereading.reread_blocked(), None);
    let ticket = rereading.read_ticket();
    let _ = rereading.handle(DocumentEvent::ReadStarted, &config());
    assert_ne!(rereading.read_ticket(), ticket);
}

/// 頼んで読んでいる間は、テキストを変える編集と保存を止め（読み込み中と知らせる）、エディタコンポーネントも
/// 読み取り専用にする。読み終えた・読めなかったら元に戻る
#[test]
fn reading_blocks_edits_and_saves_until_it_ends() {
    let read = stamp(1, 4);
    let mut file = read_with(Some(read));
    assert_eq!(file.file_work(), None);
    assert_eq!(
        file.handle(DocumentEvent::ReadStarted, &config()),
        Vec::<DocumentEffect>::new()
    );
    assert_eq!(file.file_work(), Some(FileWork::Reading));
    assert_eq!(file.judge_edit(), Verdict::Block);
    assert!(file.editor_read_only());
    assert_eq!(file.blocked_edit_notice(), DocumentNotice::FileLoading);
    assert_eq!(
        saving(&file, SaveForce::Forced, Some(read)),
        Saving::Reading
    );
    let _ = file.handle(reloaded_with(Some(stamp(2, 4))), &config());
    assert_eq!(file.file_work(), None);
    assert_eq!(file.judge_edit(), Verdict::Allow);
    assert!(!file.editor_read_only());

    let _ = file.handle(DocumentEvent::ReadStarted, &config());
    let _ = file.handle(DocumentEvent::ReadFailed, &config());
    assert_eq!(file.file_work(), None);
    assert_eq!(
        saving(&file, SaveForce::Unforced, Some(stamp(2, 4))),
        Saving::Write
    );
}

/// もう 1 度頼むと、前に頼んだ読み込みの番号は古くなる。裏で尋ねていたディスクの印・読み直しの結果も古くなる
#[test]
fn asking_to_read_again_makes_the_earlier_reading_stale() {
    let mut file = read_with(Some(stamp(1, 4)));
    let ticket = file.disk_ticket();
    let _ = file.handle(DocumentEvent::ReadStarted, &config());
    assert!(!file.is_current(ticket));
    let first = file.read_ticket();
    assert!(first.is_some());
    let _ = file.handle(DocumentEvent::ReadStarted, &config());
    assert_ne!(file.read_ticket(), first);
    let _ = file.handle(reloaded_with(Some(stamp(2, 4))), &config());
    assert_eq!(file.read_ticket(), None);
}

/// 読んでいる間・書いている間にタブに戻っても、ほかで書き換えられたかを確かめない（何もしない）。終わったあとは
/// ふつうどおり確かめる
#[test]
fn returning_while_reading_or_writing_does_nothing() {
    let mut file = read_with(Some(stamp(1, 4)));
    let elsewhere = Some(stamp(2, 9));
    let _ = file.handle(DocumentEvent::ReadStarted, &config());
    assert_eq!(
        file.handle(returned(elsewhere), &config()),
        Vec::<DocumentEffect>::new()
    );
    let _ = file.handle(DocumentEvent::ReadFailed, &config());
    let _ = file.handle(DocumentEvent::WriteStarted(Revision::default()), &config());
    assert_eq!(
        file.handle(returned(elsewhere), &config()),
        Vec::<DocumentEffect>::new()
    );
    let _ = file.handle(DocumentEvent::WriteFailed { disk: None }, &config());
    assert_eq!(file.file_work(), None);
    assert_eq!(file.handle(returned(elsewhere), &config()).len(), 1);
}

/// 書いている間は保存済みにしない。保存の依頼は、書き終えてから受け直す（今は判定しない）。書き終えたら保存済み
#[test]
fn writing_becomes_saved_only_when_it_ends() {
    let read = stamp(1, 4);
    let mut file = read_with(Some(read));
    let _ = file.handle(edited(1), &config());
    let ticket = file.disk_ticket();
    let _ = file.handle(DocumentEvent::WriteStarted(Revision::default()), &config());
    assert_eq!(file.file_work(), Some(FileWork::Writing));
    assert!(!file.is_current(ticket));
    assert_eq!(file.changes(), Changes::Unsaved);
    assert_eq!(
        saving(&file, SaveForce::Unforced, Some(read)),
        Saving::AfterWriting
    );
    // 書いている間も編集は通す
    assert_eq!(file.judge_edit(), Verdict::Allow);
    let _ = file.handle(saved_at(1, Some(stamp(2, 4))), &config());
    assert_eq!(file.file_work(), None);
    assert_eq!(file.changes(), Changes::Saved);
}

/// 書けなかったあとに Shell がこのタブのファイルの印を取り直して渡したら、その印を覚え直す（その場で書く保存が
/// 途中で失敗して変わったファイルは、自分の書きかけなので、次の保存は止めずに書き直す）。そのあとにまた変われば止める
#[test]
fn a_failed_write_remembers_the_stamp_taken_after_it() {
    let read = stamp(1, 4);
    let torn = stamp(2, 2);
    let mut file = read_with(Some(read));
    let _ = file.handle(edited(1), &config());
    let _ = file.handle(DocumentEvent::WriteStarted(Revision::default()), &config());
    assert_eq!(
        file.handle(DocumentEvent::WriteFailed { disk: Some(torn) }, &config()),
        [DocumentEffect::Persist]
    );
    assert_eq!(file.changes(), Changes::Unsaved);
    assert_eq!(
        saving(&file, SaveForce::Unforced, Some(torn)),
        Saving::Write
    );
    assert_eq!(
        saving(&file, SaveForce::Unforced, Some(stamp(3, 9))),
        Saving::ChangedElsewhere
    );
    // 書いていないときに届いた「書けなかった」の印は覚えない
    let _ = file.handle(
        DocumentEvent::WriteFailed {
            disk: Some(stamp(3, 9)),
        },
        &config(),
    );
    assert_eq!(
        saving(&file, SaveForce::Unforced, Some(stamp(3, 9))),
        Saving::ChangedElsewhere
    );
}

/// 書けなかったら、保存していない変更のまま。印を渡されなければ、印も覚え直さない
#[test]
fn a_failed_write_stays_unsaved() {
    let read = stamp(1, 4);
    let mut file = read_with(Some(read));
    let _ = file.handle(edited(1), &config());
    let _ = file.handle(DocumentEvent::WriteStarted(Revision::default()), &config());
    // 書いている間に止めていたセッションの書き出しを頼み直す（書いていなければ頼まない）
    assert_eq!(
        file.handle(DocumentEvent::WriteFailed { disk: None }, &config()),
        [DocumentEffect::Persist]
    );
    assert_eq!(file.changes(), Changes::Unsaved);
    assert_eq!(
        saving(&file, SaveForce::Unforced, Some(read)),
        Saving::Write
    );
    assert_eq!(
        file.handle(DocumentEvent::WriteFailed { disk: None }, &config()),
        Vec::<DocumentEffect>::new()
    );
}

/// 書いている間に編集したら、書き終えても今の版を保つ（保存していない変更が残る）。元に戻して書いた版に戻れば、
/// 保存していない変更はない
#[test]
fn editing_while_writing_stays_unsaved() {
    let mut file = read_with(Some(stamp(1, 4)));
    let _ = file.handle(edited(1), &config());
    let _ = file.handle(DocumentEvent::WriteStarted(Revision::default()), &config());
    let _ = file.handle(edited(2), &config());
    let _ = file.handle(saved_at(1, Some(stamp(2, 4))), &config());
    assert_eq!(file.changes(), Changes::Unsaved);
    let _ = file.handle(edited(1), &config());
    assert_eq!(file.changes(), Changes::Saved);
}

/// 保存したという知らせが、末尾に足した改行の変化の知らせより先に届いても、保存した版を今の版にする（書いている
/// 間に利用者は編集していない）
#[test]
fn the_saved_revision_may_arrive_before_its_change() {
    let mut file = read_with(Some(stamp(1, 4)));
    let _ = file.handle(edited(1), &config());
    let _ = file.handle(DocumentEvent::WriteStarted(Revision::default()), &config());
    let _ = file.handle(saved_at(2, Some(stamp(2, 5))), &config());
    assert_eq!(file.changes(), Changes::Saved);
    let _ = file.handle(edited(2), &config());
    assert_eq!(file.changes(), Changes::Saved);
}

/// 書いている間に文字コードを変えたら、書き終えても今の文字コードを保ち、保存していない変更を残す
#[test]
fn changing_the_encoding_while_writing_stays_unsaved() {
    let mut file = read_with(Some(stamp(1, 4)));
    let _ = file.handle(DocumentEvent::WriteStarted(Revision::default()), &config());
    let _ = file.handle(
        DocumentEvent::SetEncoding(TextEncoding::ShiftJis),
        &config(),
    );
    let _ = file.handle(saved_at(0, Some(stamp(2, 4))), &config());
    assert_eq!(file.encoding(), TextEncoding::ShiftJis);
    assert_eq!(file.changes(), Changes::Unsaved);
}

/// 書いている間に閉じようとしたら、書けたら失うものがなくなるので、書き終えてから決め直す。書けたら閉じ、
/// 書けなかったら確かめる
#[test]
fn closing_while_writing_decides_after_the_write() {
    let text = StringText::new("x");
    let mut file = read_with(Some(stamp(1, 4)));
    let _ = file.handle(edited(1), &config());
    let _ = file.handle(DocumentEvent::WriteStarted(Revision::default()), &config());
    assert_eq!(
        file.close_check(&text),
        CloseCheck::AfterWriting(Loss::UnsavedChanges)
    );
    let _ = file.handle(saved_at(1, Some(stamp(2, 4))), &config());
    assert_eq!(file.close_check(&text), CloseCheck::Close);

    let mut failing = read_with(Some(stamp(1, 4)));
    let _ = failing.handle(edited(1), &config());
    let _ = failing.handle(DocumentEvent::WriteStarted(Revision::default()), &config());
    let _ = failing.handle(DocumentEvent::WriteFailed { disk: None }, &config());
    assert_eq!(
        failing.close_check(&text),
        CloseCheck::Confirm(Loss::UnsavedChanges)
    );
}

/// 同じ処理の中の編集と保存（マクロの `x:w`）: 書く版を添えた書き始めが編集の知らせより先に届いても、書いている間に
/// 編集したことにしない（閉じるのは書き終えてから決め、書けたら保存済み）
#[test]
fn an_edit_noticed_after_its_write_started_is_not_an_edit_while_writing() {
    let text = StringText::new("x");
    let mut file = read_with(Some(stamp(1, 4)));
    let _ = file.handle(DocumentEvent::WriteStarted(revision(1)), &config());
    let _ = file.handle(edited(1), &config());
    assert_eq!(
        file.close_check(&text),
        CloseCheck::AfterWriting(Loss::UnsavedChanges)
    );
    let _ = file.handle(saved_at(1, Some(stamp(2, 4))), &config());
    assert_eq!(file.changes(), Changes::Saved);
}

/// 書いている間に編集した・文字コードを変えたら、書けても保存していない変更が残るので、待たずに確かめる
#[test]
fn closing_after_changes_made_while_writing_asks_at_once() {
    let text = StringText::new("x");
    let mut file = read_with(Some(stamp(1, 4)));
    let _ = file.handle(edited(1), &config());
    let _ = file.handle(DocumentEvent::WriteStarted(Revision::default()), &config());
    let _ = file.handle(edited(2), &config());
    assert_eq!(
        file.close_check(&text),
        CloseCheck::Confirm(Loss::UnsavedChanges)
    );

    let mut encoded = read_with(Some(stamp(1, 4)));
    let _ = encoded.handle(DocumentEvent::WriteStarted(Revision::default()), &config());
    let _ = encoded.handle(
        DocumentEvent::SetEncoding(TextEncoding::ShiftJis),
        &config(),
    );
    assert_eq!(
        encoded.close_check(&text),
        CloseCheck::Confirm(Loss::UnsavedChanges)
    );
}

/// これから書く保存で消えるのは、保存していない変更だけ（無題のタブの中身は書かないので、今までどおり尋ねる）
#[test]
fn only_unsaved_changes_are_decided_once_written() {
    assert_eq!(
        CloseCheck::Confirm(Loss::UnsavedChanges).once_written(),
        CloseCheck::AfterWriting(Loss::UnsavedChanges)
    );
    assert_eq!(
        CloseCheck::Confirm(Loss::UntitledContent).once_written(),
        CloseCheck::Confirm(Loss::UntitledContent)
    );
    assert_eq!(CloseCheck::Close.once_written(), CloseCheck::Close);
}

/// 保存していない変更のないファイルは、書いている間でもすぐ閉じる（書くことは書く）。中身のある無題のタブを名前を
/// 付けて保存している間は、書き終えてから決め直す
#[test]
fn closing_while_writing_without_a_loss_closes_at_once() {
    let mut file = read_with(Some(stamp(1, 4)));
    let _ = file.handle(DocumentEvent::WriteStarted(Revision::default()), &config());
    assert_eq!(file.close_check(&StringText::new("x")), CloseCheck::Close);

    let mut untitled = Document::untitled();
    let _ = untitled.handle(edited(1), &config());
    let _ = untitled.handle(DocumentEvent::WriteStarted(Revision::default()), &config());
    assert_eq!(
        untitled.close_check(&StringText::new("memo")),
        CloseCheck::AfterWriting(Loss::UntitledContent)
    );
    assert_eq!(
        untitled.close_check(&StringText::new(" ")),
        CloseCheck::Close
    );
}

/// 版 `revision(edits)` を保存して、書いたあとに `disk` の印を取った
fn saved_at(edits: usize, disk: Option<DiskStamp>) -> DocumentEvent {
    DocumentEvent::Saved {
        path: PathBuf::from("/tmp/a.txt").into(),
        revision: revision(edits),
        encoding: TextEncoding::Utf8,
        original_line_endings: None,
        original_bytes: None,
        detected: Language::default(),
        disk,
    }
}

/// 書いている途中には読み始めない（読み込みの番号を出さない）。書き終えてからは読める
#[test]
fn reading_does_not_start_while_writing() {
    let mut file = read_with(Some(stamp(1, 4)));
    let _ = file.handle(DocumentEvent::WriteStarted(Revision::default()), &config());
    let _ = file.handle(DocumentEvent::ReadStarted, &config());
    assert_eq!(file.file_work(), Some(FileWork::Writing));
    assert_eq!(file.read_ticket(), None);
    let _ = file.handle(saved_at(0, Some(stamp(2, 4))), &config());
    let _ = file.handle(DocumentEvent::ReadStarted, &config());
    assert_eq!(file.file_work(), Some(FileWork::Reading));
}

// MARK: 読み込み中のタブに中身を入れる（画面を作り直さない）

/// 読み込み中のタブ（仮の画面）: Shell と同じく、`path` のファイルを空の中身で開き（言語はパスと空の中身から）、
/// 開く読み込みを始めた
fn placeholder_of(path: &str) -> Document {
    let mut placeholder = Document::from_file(
        PathBuf::from(path),
        &DecodedFile::empty(),
        Languages::builtin().detect(path, ""),
        KnownDisk::Unknown,
    );
    let _ = placeholder.handle(DocumentEvent::OpeningStarted, &config());
    placeholder
}

/// 読み終えた（読んだもので作った付帯情報 `read` と、読んだ中身 `text`、入れたあとのカーソル `cursor`）
fn opened_with(read: &Document, text: &str, cursor: usize) -> DocumentEvent {
    DocumentEvent::Opened {
        document: Box::new(read.clone()),
        text: UserText::new(Arc::from(text)),
        cursor,
    }
}

/// 中身を入れる依頼（`text` を入れる）
fn populate(text: &str) -> DocumentEffect {
    DocumentEffect::Populate {
        text: UserText::new(Arc::from(text)),
    }
}

/// 読み終えたら、読んだものの付帯情報にして、色付け・中身を入れる・カーソル・書き出しをこの順に頼む。読み込みは
/// 終わり、編集・保存・読み直しを通す。読み込み中のタブではなくなるので、最近開いたファイルに足す
#[test]
fn opening_takes_what_was_read_and_asks_to_populate() {
    let text = "fn main() {}\n";
    let read = Document::from_file(
        PathBuf::from("/tmp/a.rs"),
        &decoded(text),
        language("Rust"),
        KnownDisk::from(Some(stamp(1, 13))),
    );
    let mut document = placeholder_of("/tmp/a.rs");
    assert_eq!(document.file_work(), Some(FileWork::Reading));
    assert!(!document.remembers_as_recent());
    assert_eq!(
        document.handle(opened_with(&read, text, 3), &config()),
        [
            DocumentEffect::Highlight,
            populate(text),
            DocumentEffect::MoveCursor(3),
            DocumentEffect::Persist,
        ]
    );
    assert_eq!(document.snapshot(), read.snapshot());
    assert_eq!(document.weight(), read.weight());
    assert_eq!(document.file_work(), None);
    assert_eq!(document.read_ticket(), None);
    assert_eq!(document.judge_edit(), Verdict::Allow);
    assert!(!document.editor_read_only());
    assert_eq!(document.reread_blocked(), None);
    assert_eq!(
        saving(&document, SaveForce::Unforced, Some(stamp(1, 13))),
        Saving::Write
    );
    assert!(document.remembers_as_recent());
    assert_eq!(document.changes(), Changes::Saved);
}

/// 入れたあとのカーソルは、文字の途中なら文字の頭に、中身の外なら末尾に丸める
#[test]
fn the_cursor_after_opening_lands_on_a_char_boundary() {
    let text = "aあ\n";
    let read = from_file("/tmp/a.txt", &decoded(text));
    for (cursor, expected) in [(0, 0), (1, 1), (2, 1), (3, 1), (4, 4), (5, 5), (99, 5)] {
        let mut document = placeholder_of("/tmp/a.txt");
        let effects = document.handle(opened_with(&read, text, cursor), &config());
        assert!(
            effects.contains(&DocumentEffect::MoveCursor(expected)),
            "{cursor}: {effects:?}"
        );
    }
}

/// 読み込み中のタブ（開く読み込みの途中）でなければ、何もしない: 開く読み込みを始めていない・頼んだ読み直しの途中・
/// もう中身を入れた
#[test]
fn only_a_tab_being_opened_takes_what_was_read() {
    let text = "abc\n";
    let read = from_file("/tmp/a.txt", &decoded(text));
    let mut idle = from_file("/tmp/a.txt", &DecodedFile::empty());
    assert!(!idle.is_opening());
    let before = idle.clone();
    assert_eq!(idle.handle(opened_with(&read, text, 0), &config()), []);
    assert_eq!(idle, before);

    let mut rereading = from_file("/tmp/a.txt", &DecodedFile::empty());
    let _ = rereading.handle(DocumentEvent::ReadStarted, &config());
    assert!(!rereading.is_opening());
    let before = rereading.clone();
    assert_eq!(rereading.handle(opened_with(&read, text, 0), &config()), []);
    assert_eq!(rereading, before);

    let mut populated = placeholder_of("/tmp/a.txt");
    assert!(populated.is_opening());
    let _ = populated.handle(opened_with(&read, text, 0), &config());
    assert!(!populated.is_opening());
    let before = populated.clone();
    assert_eq!(populated.handle(opened_with(&read, text, 0), &config()), []);
    assert_eq!(populated, before);
}

/// 読み込み中に変えた表示の切り替え（`:set nowrap` など）・タブの幅・読み取り専用・見出しの行・固定する列は、
/// 読み終えても残す（読んだものに戻さない）
#[test]
fn what_was_changed_while_loading_stays_after_opening() {
    let config = config();
    let text = "a,b\n1,2\n";
    let read = from_file("/tmp/a.csv", &decoded(text));
    let mut document = placeholder_of("/tmp/a.csv");
    let width = TabWidth::new(8).unwrap();
    for event in [
        DocumentEvent::SetOption(VimOption::Wrap, Toggle::Off),
        DocumentEvent::SetOption(VimOption::LineNumbers, Toggle::Off),
        DocumentEvent::SetOption(VimOption::Invisibles, Toggle::On),
        DocumentEvent::SetOption(VimOption::Table, Toggle::Off),
        DocumentEvent::SetTabWidth(width),
        DocumentEvent::ToggleReadOnly,
        DocumentEvent::SetHeaderRow(None),
        DocumentEvent::FreezeColumns(2),
    ] {
        let _ = document.handle(event, &config);
    }
    let options = document.options();
    let _ = document.handle(opened_with(&read, text, 0), &config);
    assert_eq!(document.options(), options);
    assert!(!document.soft_wraps(&config));
    assert!(!document.shows_line_numbers(&config));
    assert!(document.shows_invisibles());
    assert_eq!(document.table(&config), None);
    assert_eq!(document.tab_width(&config), width);
    assert_eq!(document.access(), Access::ReadOnly);
    assert_eq!(document.header_row(), None);
    assert_eq!(document.frozen_columns(), 2);
    // 読んだものから決まるものは、読んだもの
    assert_eq!(document.location(), read.location());
    assert_eq!(document.line_ending_status(), read.line_ending_status());
}

/// 言語: 読み込み中に選び直していなければ、読んだものの言語（パスで決まらないファイルは、読んだ中身の 1 行目で
/// 決まる）。選び直していれば、選んだ言語のまま
#[test]
fn a_language_chosen_while_loading_stays_after_opening() {
    let text = "#!/bin/sh\necho\n";
    let read = from_file("/tmp/run", &decoded(text));
    assert_eq!(read.language(), &language("Shell"));
    let mut untouched = placeholder_of("/tmp/run");
    assert!(untouched.language().is_plain());
    let effects = untouched.handle(opened_with(&read, text, 0), &config());
    assert!(effects.contains(&DocumentEffect::Highlight));
    assert_eq!(untouched.language(), &language("Shell"));

    let mut chosen = placeholder_of("/tmp/run");
    let _ = chosen.handle(
        DocumentEvent::Choose(LanguageChoice::of(&language("Markdown"), false)),
        &config(),
    );
    let _ = chosen.handle(opened_with(&read, text, 0), &config());
    assert_eq!(chosen.language(), &language("Markdown"));
}

/// 読み込み中に言語の定義を読み直していれば、読んだものの言語と名前が同じでも、仮の画面の（新しい）定義を使う
#[test]
fn a_definition_reloaded_while_loading_stays_after_opening() {
    let old = sample_language("Sample Notes", false, "extensions = [\"zznotes\"]\n");
    let new = sample_language(
        "Sample Notes",
        false,
        "extensions = [\"zznotes\"]\nline_comment = \"#\"\n",
    );
    let text = "note\n";
    let path = PathBuf::from("/tmp/a.zznotes");
    let read = Document::from_file(
        path.clone(),
        &decoded(text),
        old.clone(),
        KnownDisk::Unknown,
    );
    let mut document = Document::from_file(path, &DecodedFile::empty(), old, KnownDisk::Unknown);
    let _ = document.handle(DocumentEvent::OpeningStarted, &config());
    let _ = document.handle(DocumentEvent::DefinitionReloaded(new.clone()), &config());
    let _ = document.handle(opened_with(&read, text, 0), &config());
    assert!(document.language().same_definition(&new));
}

/// 読んだ中身が機微な定義に当たれば、読み込み中にほかの言語を選んでいても、その言語にする（機微が勝つ）。当たった
/// タブは、そのあと言語を選び直しても替えない
#[test]
fn content_matching_a_sensitive_definition_wins_after_opening() {
    let secret = sample_language("Sample Header Secret", true, "first_line = \"^SECRET\"\n");
    let text = "SECRET\nx\n";
    let read = Document::from_file(
        PathBuf::from("/tmp/data"),
        &decoded(text),
        secret.clone(),
        KnownDisk::Unknown,
    );
    let mut document = placeholder_of("/tmp/data");
    let _ = document.handle(
        DocumentEvent::Choose(LanguageChoice::of(&language("Markdown"), false)),
        &config(),
    );
    let _ = document.handle(opened_with(&read, text, 0), &config());
    assert_eq!(document.language(), &secret);
    assert!(document.is_sensitive());
    assert!(!document.keeps_in_session());
    assert!(!document.remembers_as_recent());
    assert!(kept_notice(&document.handle(
        DocumentEvent::SetLanguage(language("Markdown")),
        &config()
    )));
}

/// パスが機微な定義に当たった仮の画面は、読んだもので当たらなくても、当たったタブのまま（どちらかが当たれば当たった）
#[test]
fn a_placeholder_that_matched_a_sensitive_definition_stays_matched() {
    let secret = sample_secret(true);
    let path = PathBuf::from("/tmp/data.zzsecret");
    let mut document = Document::from_file(
        path.clone(),
        &DecodedFile::empty(),
        secret.clone(),
        KnownDisk::Unknown,
    );
    let _ = document.handle(DocumentEvent::OpeningStarted, &config());
    let text = "x\n";
    let mut read = Document::restore(document.snapshot(), text);
    assert!(!read.detected_sensitive);
    read.location = Location::File(path);
    let _ = document.handle(opened_with(&read, text, 0), &config());
    assert!(kept_notice(&document.handle(
        DocumentEvent::SetLanguage(language("Markdown")),
        &config()
    )));
}

/// 読んだテキストが重く、仮の画面は折り返していれば、中身を入れる前に折り返しを切ってもらい、開いたときと同じ
/// 知らせを最後に出す。読み込み中に `:set wrap` と選んでいれば、切らない
#[test]
fn opening_a_large_text_turns_off_wrapping_before_populating() {
    let config = config();
    let text = text_of(LARGE_TEXT_BYTES + 1);
    let read = from_file("/tmp/a.txt", &decoded(&text));
    let notice = read.opening_notice(&config).unwrap();
    let mut document = placeholder_of("/tmp/a.txt");
    assert!(document.soft_wraps(&config));
    assert_eq!(
        document.handle(opened_with(&read, &text, 0), &config),
        [
            DocumentEffect::TurnOffSoftWrap,
            DocumentEffect::Highlight,
            populate(&text),
            DocumentEffect::MoveCursor(0),
            DocumentEffect::Persist,
            DocumentEffect::Notify(notice),
        ]
    );
    assert!(!document.soft_wraps(&config));
    assert!(document.soft_wrap_off_for_size(&config));

    let mut chosen = placeholder_of("/tmp/a.txt");
    let _ = chosen.handle(
        DocumentEvent::SetOption(VimOption::Wrap, Toggle::On),
        &config,
    );
    let effects = chosen.handle(opened_with(&read, &text, 0), &config);
    assert!(!effects.contains(&DocumentEffect::TurnOffSoftWrap));
    assert!(chosen.soft_wraps(&config));
}

/// 読み終えたら、仮の画面の世代から続けて上げる（仮の画面で頼んだ裏の問い合わせは古くなる）
#[test]
fn opening_bumps_the_generation_and_makes_earlier_tickets_stale() {
    let text = "abc\n";
    let read = from_file("/tmp/a.txt", &decoded(text));
    let mut document = placeholder_of("/tmp/a.txt");
    let _ = document.handle(edited(0), &config());
    let generation = document.generation();
    assert!(generation > read.generation());
    let ticket = document.disk_ticket();
    let _ = document.handle(opened_with(&read, text, 0), &config());
    assert_eq!(document.generation(), generation + 1);
    assert!(!document.is_current(ticket));
}

/// 入れた中身が最初の版: 編集すれば保存していない変更、元に戻して最初の版に戻れば保存済み。保存していない変更を
/// 残した戻したタブは、保存していない変更のまま
#[test]
fn the_populated_text_is_the_first_revision() {
    let text = "abc\n";
    let read = from_file("/tmp/a.txt", &decoded(text));
    let mut document = placeholder_of("/tmp/a.txt");
    let _ = document.handle(opened_with(&read, text, 0), &config());
    assert_eq!(document.changes(), Changes::Saved);
    assert_eq!(
        document.handle(edited(1), &config()),
        [DocumentEffect::Highlight, DocumentEffect::Persist]
    );
    assert_eq!(document.changes(), Changes::Unsaved);
    let _ = document.handle(edited(0), &config());
    assert_eq!(document.changes(), Changes::Saved);

    let mut snapshot = read.snapshot();
    snapshot.changes = Changes::Unsaved;
    let restored = Document::restore(snapshot.clone(), "abcx\n");
    let mut placeholder = Document::restore(snapshot, "");
    let _ = placeholder.handle(DocumentEvent::OpeningStarted, &config());
    let _ = placeholder.handle(opened_with(&restored, "abcx\n", 2), &config());
    assert_eq!(placeholder.changes(), Changes::Unsaved);
}

/// 付帯情報ごと渡す Event のログの行には、ファイルの場所はファイルの名前だけを出す（テストのビルドは中身を見せるので、
/// 見せる形がパスの `Debug` と同じことだけを確かめる）
#[test]
fn a_location_shows_like_a_path() {
    assert_eq!(
        format!("{:?}", Location::File(PathBuf::from("/tmp/a.txt"))),
        format!("File({:?})", Path::new("/tmp/a.txt"))
    );
    assert_eq!(format!("{:?}", Location::Untitled), "Untitled");
}

/// 読み込み中に何も変えていなければ、中身を入れた付帯情報は、読んだもので作った付帯情報と同じ答えを返す
/// （ファイルを開く途中と、戻したタブを読む途中の 2 つの入口）
mod opening_model {
    use super::*;
    use proptest::prelude::*;
    use std::sync::LazyLock;

    /// 組み込みの言語の一覧（例ごとに作り直さない）
    static LANGUAGES: LazyLock<Languages> = LazyLock::new(Languages::builtin);

    /// 比べる答え
    #[derive(Debug, PartialEq)]
    #[expect(
        clippy::struct_excessive_bools,
        reason = "問い合わせの答えをそのまま並べる。答えが真偽のものが多い"
    )]
    struct Answers {
        language: Language,
        weight: TextWeight,
        soft_wraps: bool,
        invisibles: bool,
        highlights: bool,
        table: Option<Delimiter>,
        previews: bool,
        sensitive: bool,
        keeps_in_session: bool,
        changes: Changes,
        title: TabName,
        snapshot: Snapshot,
        notice: Option<DocumentNotice>,
        masks_fields: bool,
    }

    fn answers(document: &Document, text: &str, config: &AppConfig) -> Answers {
        Answers {
            language: document.language().clone(),
            weight: document.weight(),
            soft_wraps: document.soft_wraps(config),
            invisibles: document.shows_invisibles(),
            highlights: document.highlights(),
            table: document.table(config),
            previews: document.previews(),
            sensitive: document.is_sensitive(),
            keeps_in_session: document.keeps_in_session(),
            changes: document.changes(),
            title: document.title(&StringText::new(text)),
            snapshot: document.snapshot(),
            notice: document.opening_notice(config),
            masks_fields: document.masks_fields(),
        }
    }

    fn paths() -> impl Strategy<Value = &'static str> {
        prop::sample::select(vec![
            "/tmp/a.txt",
            "/tmp/a.csv",
            "/tmp/a.md",
            "/tmp/a.rs",
            "/tmp/run",
        ])
    }

    /// 読む中身（空・ふつう・1 行目で言語が決まる・セルの中の改行・改行の混在・長い行・大きい）
    fn texts() -> impl Strategy<Value = String> {
        prop::sample::select(vec![
            String::new(),
            "abc\n".to_string(),
            "#!/bin/sh\necho あ\n".to_string(),
            "a,b\r\n1,\"x\ny\"\r\n".to_string(),
            "a\r\nb\nc\r\n".to_string(),
            "x".repeat(crate::layout::LONG_LINE_BYTES + 1),
            text_of(LARGE_TEXT_BYTES + 1),
        ])
    }

    fn overrides() -> impl Strategy<Value = Override> {
        prop::sample::select(vec![Override::FollowConfig, Override::On, Override::Off])
    }

    fn view_options() -> impl Strategy<Value = ViewOptions> {
        (
            overrides(),
            overrides(),
            overrides(),
            overrides(),
            overrides(),
            overrides(),
            prop::option::of(Just(TabWidth::new(8).unwrap())),
        )
            .prop_map(
                |(soft_wrap, line_numbers, invisibles, table, preview, highlight, tab_width)| {
                    ViewOptions {
                        soft_wrap,
                        line_numbers,
                        invisibles,
                        table,
                        preview,
                        tab_width,
                        highlight,
                    }
                },
            )
    }

    fn configs() -> impl Strategy<Value = AppConfig> {
        (any::<bool>(), any::<bool>(), any::<bool>()).prop_map(|(soft_wrap, csv_wrap, table)| {
            let mut config = AppConfig::default();
            config.editor.soft_wrap = soft_wrap;
            config.csv.soft_wrap = csv_wrap;
            config.csv.table = table;
            config
        })
    }

    /// 中身を入れた（返った依頼の中身とカーソルも確かめる）
    fn populated(
        mut placeholder: Document,
        read: &Document,
        text: &str,
        cursor: usize,
        config: &AppConfig,
    ) -> Document {
        let effects = placeholder.handle(opened_with(read, text, cursor), config);
        assert!(effects.contains(&populate(text)), "{effects:?}");
        assert!(effects.contains(&DocumentEffect::MoveCursor(
            text.floor_char_boundary(cursor)
        )));
        placeholder
    }

    proptest! {
        /// ファイルを開く途中: 仮の画面はパスと空の中身で作り、読んだものはパスと読んだ中身で作る
        #[test]
        fn a_file_opened_without_changes_answers_like_the_file_read(
            path in paths(),
            text in texts(),
            config in configs(),
            stamped in any::<bool>(),
            cursor in 0usize..40,
        ) {
            let disk = if stamped { KnownDisk::from(Some(stamp(1, 4))) } else { KnownDisk::Unknown };
            let mut placeholder = Document::from_file(
                PathBuf::from(path),
                &DecodedFile::empty(),
                LANGUAGES.detect(path, ""),
                KnownDisk::Unknown,
            );
            let _ = placeholder.handle(DocumentEvent::OpeningStarted, &config);
            let decoded = decoded(&text);
            let read = Document::from_file(
                PathBuf::from(path),
                &decoded,
                LANGUAGES.detect(path, &text),
                disk,
            );
            let document = populated(placeholder, &read, &text, cursor, &config);
            prop_assert_eq!(answers(&document, &text, &config), answers(&read, &text, &config));
        }

        /// 戻したタブを読む途中: 仮の画面は残した付帯情報と空の中身で作り、読んだものは同じ付帯情報と読んだ中身で作る
        #[test]
        fn a_restored_tab_opened_without_changes_answers_like_the_tab_read(
            path in paths(),
            text in texts(),
            config in configs(),
            options in view_options(),
            (read_only, unsaved) in (any::<bool>(), any::<bool>()),
            header_row in prop::option::of(0usize..2),
            frozen_columns in 0usize..3,
            cursor in 0usize..40,
        ) {
            let mut snapshot = Document::from_file(
                PathBuf::from(path),
                &decoded(&text),
                LANGUAGES.detect(path, &text),
                KnownDisk::from(Some(stamp(1, 4))),
            )
            .snapshot();
            snapshot.options = options;
            snapshot.access = if read_only { Access::ReadOnly } else { Access::Editable };
            snapshot.changes = if unsaved { Changes::Unsaved } else { Changes::Saved };
            snapshot.header_row = header_row;
            snapshot.frozen_columns = frozen_columns;
            let mut placeholder = Document::restore(snapshot.clone(), "");
            let _ = placeholder.handle(DocumentEvent::OpeningStarted, &config);
            let read = Document::restore(snapshot, &text);
            let document = populated(placeholder, &read, &text, cursor, &config);
            prop_assert_eq!(answers(&document, &text, &config), answers(&read, &text, &config));
        }
    }
}
