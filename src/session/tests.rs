use super::*;

fn session_tab(location: Location, text: Option<&str>) -> SessionTab {
    SessionTab {
        tab: Tab {
            id: TabId::new(0xabc),
            pin: Pin::Pinned,
        },
        snapshot: Snapshot {
            location,
            encoding: TextEncoding::ShiftJis,
            line_endings: DefaultLineEndings {
                line: LineEnding::Crlf,
                in_cell: LineEnding::Lf,
            },
            cell_delimiter: Some(Delimiter::Comma),
            mixed_line_endings: true,
            language: Languages::builtin().by_name("CSV").unwrap(),
            changes: Changes::Unsaved,
            access: Access::ReadOnly,
            options: ViewOptions {
                soft_wrap: Override::Off,
                line_numbers: Override::FollowConfig,
                invisibles: Override::On,
                table: Override::On,
                preview: Override::Off,
                tab_width: TabWidth::new(2),
            },
            header_row: Some(3),
            disk: Some(DiskStamp {
                modified: UNIX_EPOCH + Duration::new(1_700_000_000, 123_456_789),
                len: 42,
                inode: Some(1_234_567),
            }),
            frozen_columns: 2,
        },
        text: text.map(SessionText::from),
        cursor: 7,
    }
}

mod round_trip {
    use proptest::prelude::*;
    use proptest::sample::select;

    use super::*;

    /// 組み込みの言語の一覧（例ごとに作ると遅いので 1 回だけ）
    static LANGUAGES: std::sync::LazyLock<Languages> = std::sync::LazyLock::new(Languages::builtin);

    fn override_value() -> impl Strategy<Value = Override> {
        select(vec![Override::FollowConfig, Override::On, Override::Off])
    }

    fn options() -> impl Strategy<Value = ViewOptions> {
        (
            override_value(),
            override_value(),
            override_value(),
            override_value(),
            override_value(),
            proptest::option::of(1usize..=16),
        )
            .prop_map(
                |(wrap, line_numbers, invisibles, table, preview, tab_width)| ViewOptions {
                    soft_wrap: wrap,
                    line_numbers,
                    invisibles,
                    table,
                    preview,
                    tab_width: tab_width.and_then(TabWidth::new),
                },
            )
    }

    fn snapshot() -> impl Strategy<Value = Snapshot> {
        let languages = LANGUAGES.all().to_vec();
        (
            proptest::option::of("/[a-zあ ._-]{1,8}(/[a-zあ ._-]{1,8}){0,3}"),
            select(TextEncoding::ALL.to_vec()),
            select(LineEnding::ALL.to_vec()),
            select(LineEnding::ALL.to_vec()),
            proptest::option::of(select(Delimiter::ALL.to_vec())),
            any::<bool>(),
            select(languages),
            any::<bool>(),
            any::<bool>(),
            options(),
            (proptest::option::of(any::<usize>()), any::<usize>()),
            proptest::option::of(stamp()),
        )
            .prop_map(
                |(
                    path,
                    encoding,
                    line,
                    in_cell,
                    cell_delimiter,
                    mixed_line_endings,
                    language,
                    unsaved,
                    read_only,
                    options,
                    (header_row, frozen_columns),
                    disk,
                )| Snapshot {
                    location: path.map_or(Location::Untitled, |path| {
                        Location::File(PathBuf::from(path))
                    }),
                    encoding,
                    line_endings: DefaultLineEndings { line, in_cell },
                    cell_delimiter,
                    mixed_line_endings,
                    language,
                    changes: if unsaved {
                        Changes::Unsaved
                    } else {
                        Changes::Saved
                    },
                    access: if read_only {
                        Access::ReadOnly
                    } else {
                        Access::Editable
                    },
                    options,
                    header_row,
                    disk,
                    frozen_columns,
                },
            )
    }

    /// 1970 年からあとの、ナノ秒まであるディスクの印（ファイルの番号はあってもなくても）
    fn stamp() -> impl Strategy<Value = DiskStamp> {
        (
            0..1u64 << 40,
            0..1_000_000_000u32,
            any::<u64>(),
            proptest::option::of(any::<u64>()),
        )
            .prop_map(|(seconds, nanos, len, inode)| DiskStamp {
                modified: UNIX_EPOCH + Duration::new(seconds, nanos),
                len,
                inode,
            })
    }

    /// 本文。改行・引用符・バックスラッシュ・制御文字・全角・絵文字を含む。画面の本文（Rope）は繰り返して、
    /// 塊（1 KiB ほど）をまたぐ長さにもする（塊の境でエスケープが崩れないことを見る）
    fn session_text() -> impl Strategy<Value = SessionText> {
        let text = "[a-z\n\r\t\"\\\\\u{0}\u{1b}あ😀 ]{0,40}";
        prop_oneof![
            text.prop_map(|text| SessionText::from(text.as_str())),
            (text, 1..100usize)
                .prop_map(|(text, times)| SessionText::Live(Rope::from(text.repeat(times)))),
        ]
    }

    fn saved_tab() -> impl Strategy<Value = SessionTab> {
        (
            any::<u128>(),
            any::<bool>(),
            snapshot(),
            proptest::option::of(session_text()),
            any::<usize>(),
        )
            .prop_map(|(id, pinned, snapshot, text, cursor)| SessionTab {
                tab: Tab {
                    id: TabId::new(id),
                    pin: if pinned { Pin::Pinned } else { Pin::Unpinned },
                },
                snapshot,
                text,
                cursor,
            })
    }

    proptest! {
        /// セッションの形式は、書いて読むと元と同じになる（付帯情報・本文・カーソル・選んでいるタブ）
        #[test]
        fn a_written_session_reads_back_the_same(
            tabs in proptest::collection::vec(saved_tab(), 0..4),
            selected in proptest::option::of(any::<u128>()),
        ) {
            let session = Session {
                tabs,
                selected: selected.map(TabId::new),
            };
            let mut bytes = Vec::new();
            write_json(&mut bytes, &session).unwrap();
            let back = read_json(&bytes, &LANGUAGES).unwrap();
            prop_assert_eq!(back, session);
        }

        /// 画面の本文（Rope）を塊ごとに流して書いた JSON は、同じ本文を 1 つの文字列で書いた JSON と
        /// バイト列まで同じ
        #[test]
        fn a_rope_is_written_like_the_same_string(text in session_text()) {
            let session = |text: SessionText| Session {
                tabs: vec![SessionTab {
                    text: Some(text),
                    ..session_tab(Location::Untitled, None)
                }],
                selected: None,
            };
            let written = |session: &Session| {
                let mut bytes = Vec::new();
                write_json(&mut bytes, session).unwrap();
                bytes
            };
            let whole = SessionText::Stored(text.whole());
            prop_assert_eq!(written(&session(text)), written(&session(whole)));
        }
    }
}

/// 書き出す中身は裏のスレッドへ渡して書く。画面の本文（Rope）の clone も渡せる
#[test]
fn the_session_can_be_handed_to_another_thread() {
    fn assert<T: Send + Sync>() {}
    assert::<Rope>();
    assert::<Session>();
}

/// 塊をいくつもまたぐ画面の本文（Rope）も、書いて読むと元と同じ（エスケープの要る文字・全角・絵文字が
/// 塊の境に来ても崩れない）
#[test]
fn a_rope_spanning_many_chunks_reads_back_the_same() {
    let text = "a\"b\\c\nあ😀\t\u{1}".repeat(10_000);
    let rope = Rope::from(text.as_str());
    assert!(rope.chunks().count() > 10, "塊をまたがない");
    let session = Session {
        tabs: vec![SessionTab {
            text: Some(SessionText::Live(rope)),
            ..session_tab(Location::Untitled, None)
        }],
        selected: None,
    };
    let mut bytes = Vec::new();
    write_json(&mut bytes, &session).unwrap();
    let back = read_json(&bytes, &Languages::builtin()).unwrap();
    assert_eq!(back.tabs[0].text, Some(SessionText::from(text.as_str())));
    assert_eq!(back, session);
}

/// テストごとの空のフォルダ
fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("zz-session-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn written_session_is_read_back() {
    let dir = temp_dir("round-trip");
    let path = dir.join(FILE_NAME);
    assert!(
        load_from(&path).unwrap().is_none(),
        "ないときは何も戻さない"
    );
    let session = Session {
        tabs: vec![session_tab(Location::Untitled, Some("memo"))],
        selected: Some(TabId::new(0xabc)),
    };
    persist_to(&path, &session).unwrap();
    let back = load_from(&path).unwrap().unwrap();
    assert_eq!(back.selected, session.selected);
    assert_eq!(back.tabs.len(), 1);
    assert_eq!(back.tabs[0].text, Some(SessionText::from("memo")));
    std::fs::remove_dir_all(dir).unwrap();
}

/// 保存していない大きなタブを持つセッションを書き出す時間を測る（落とさない）。10 MB のタブ 3 つと 100 MB の
/// タブ 1 つを、本文が 1 つの文字列のときと Rope のときで、JSON を作る時間（書き捨て）とファイルに書くまでの
/// 時間を分けて出す。
/// `cargo test --release -p zz measure_session_save -- --ignored --nocapture`
#[test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_session_save() {
    let line = "the quick brown fox jumps over the lazy dog 0123456789\n";
    let dir = temp_dir("measure");
    let path = dir.join(FILE_NAME);
    for (tabs, megabytes) in [(3, 10), (1, 100)] {
        let text = line.repeat(megabytes * 1024 * 1024 / line.len());
        // 読んだ本文（1 つの文字列）と、画面の本文（Rope。塊ごとに流す）
        let texts = [
            ("stored", SessionText::from(text.as_str())),
            ("rope", SessionText::Live(Rope::from(text.as_str()))),
        ];
        for (kind, text) in texts {
            let session = Session {
                tabs: (0..tabs)
                    .map(|_| SessionTab {
                        text: Some(text.clone()),
                        ..session_tab(Location::Untitled, None)
                    })
                    .collect(),
                selected: None,
            };
            let label = format!("{kind} {tabs} x {megabytes} MB");
            for _ in 0..3 {
                let started = std::time::Instant::now();
                write_json(&mut std::io::sink(), &session).unwrap();
                eprintln!("json {label}: {:?}", started.elapsed());
            }
            for _ in 0..3 {
                let started = std::time::Instant::now();
                persist_to(&path, &session).unwrap();
                eprintln!("save {label}: {:?}", started.elapsed());
            }
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn unreadable_session_is_kept_aside_and_reported() {
    let dir = temp_dir("broken");
    let path = dir.join(FILE_NAME);
    std::fs::write(&path, "{\"version\":2,\"tabs\":[{\"id\":").unwrap();
    let broken = load_from(&path).err().unwrap();
    let kept = dir.join("session.json.broken");
    assert_eq!(broken.kept.as_deref(), Some(kept.as_path()));
    assert!(
        broken.to_string().contains("session.json.broken"),
        "{broken}"
    );
    // 中身はそのまま残り、次の書き出しで上書きされない
    assert_eq!(
        std::fs::read_to_string(&kept).unwrap(),
        "{\"version\":2,\"tabs\":[{\"id\":"
    );
    assert!(!path.exists());
    std::fs::remove_dir_all(dir).unwrap();
}

/// 知らせには、退避したファイルの名前だけを出す（フォルダまで書くと長くて、ステータスバーで切れる。
/// 退避した場所はログに書く）
#[test]
fn the_notice_names_only_the_kept_file() {
    let broken = Broken {
        kept: Some(PathBuf::from("/data/zz/session.json.broken")),
        reason: "EOF while parsing".to_string(),
    };
    assert_eq!(
        broken.to_string(),
        "Cannot restore the previous session (kept as session.json.broken): EOF while parsing"
    );
    assert_eq!(
        broken.message().render(zz_core::i18n::UiLanguage::Ja),
        "前回のタブを戻せません（session.json.broken として残しました）: EOF while parsing"
    );
}

#[test]
fn json_round_trip_preserves_session() {
    let original = session_tab(Location::File(PathBuf::from("/tmp/a.csv")), Some("a,b"));
    let json = serde_json::to_string(&to_entry(&original)).unwrap();
    let back = from_entry(serde_json::from_str(&json).unwrap(), &Languages::builtin()).unwrap();
    assert_eq!(back.tab, original.tab);
    assert_eq!(back.snapshot, original.snapshot);
    assert_eq!(back.text, original.text);
    assert_eq!(back.cursor, 7);
}

/// 書き出した形のタブ 1 つに `patch` の項目を上書きして読む
fn read_patched(patch: &serde_json::Value) -> Option<SessionTab> {
    let original = session_tab(Location::Untitled, Some("x"));
    let mut value = serde_json::to_value(to_entry(&original)).unwrap();
    for (key, item) in patch.as_object().unwrap() {
        value[key] = item.clone();
    }
    let json = value.to_string();
    from_entry(serde_json::from_str(&json).unwrap(), &Languages::builtin())
}

/// 知らない名前はデフォルト値（セルの中の改行は行の区切りと同じ）
#[test]
fn unknown_names_fall_back_to_default() {
    let back = read_patched(&serde_json::json!({
        "encoding": "Latin1",
        "line_ending": "Crlf",
        "cell_line_ending": "Nel",
        "cell_delimiter": "Semicolon",
    }))
    .unwrap();
    assert_eq!(back.snapshot.encoding, TextEncoding::Utf8);
    assert_eq!(back.snapshot.cell_delimiter, None);
    assert_eq!(
        back.snapshot.line_endings,
        DefaultLineEndings::uniform(LineEnding::Crlf)
    );
    let back = read_patched(&serde_json::json!({ "line_ending": "Nel" })).unwrap();
    assert_eq!(back.snapshot.line_endings.line, LineEnding::Lf);
}

/// 書き出す項目が欠けたセッションは読まない（今の形だけを読む。読めないものとして退避される）
/// 版が今のものと違う・版がない `session.json` は読めない（古い形を救わない）。同じなら読める
#[test]
fn a_session_of_another_version_is_unreadable() {
    let languages = Languages::builtin();
    let json = |version: &str| format!(r#"{{{version}"selected":null,"tabs":[]}}"#);
    let same = json(&format!(r#""version":{VERSION},"#));
    assert!(read_json(same.as_bytes(), &languages).is_ok());
    for other in [VERSION - 1, VERSION + 1, 0] {
        let json = json(&format!(r#""version":{other},"#));
        let error = read_json(json.as_bytes(), &languages).unwrap_err();
        assert!(
            matches!(error, ReadError::Version(found) if found == other),
            "{error:?}"
        );
        assert!(error.to_string().contains(&other.to_string()), "{error}");
    }
    let error = read_json(json("").as_bytes(), &languages).unwrap_err();
    assert!(matches!(error, ReadError::Json(_)), "{error:?}");
}

/// 版が違うものも、壊れたものと同じく退避して知らせる
#[test]
fn a_session_of_another_version_is_kept_aside_and_reported() {
    let dir = temp_dir("version");
    let path = dir.join("session.json");
    let json = r#"{"version":1,"selected":null,"tabs":[]}"#;
    std::fs::write(&path, json).unwrap();
    let broken = load_from(&path).err().unwrap();
    let kept = dir.join("session.json.broken");
    assert_eq!(broken.kept.as_deref(), Some(kept.as_path()));
    assert!(!path.exists());
    assert_eq!(std::fs::read_to_string(&kept).unwrap(), json);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_session_missing_a_field_is_unreadable() {
    let json = format!(
        r#"{{"version":{VERSION},"selected":null,"tabs":[{{"id":"1","path":null,"text":"x"}}]}}"#
    );
    assert!(matches!(
        read_json(json.as_bytes(), &Languages::builtin()),
        Err(ReadError::Json(_))
    ));
}

/// ディスクの印で表せない時刻（1970 年より前・手で書き換えて大きすぎる）は残さず、確かめないタブとして戻す
#[test]
fn a_stamp_out_of_range_is_not_kept() {
    let mut original = session_tab(Location::File(PathBuf::from("/w/a.txt")), Some("x"));
    original.snapshot.disk = Some(DiskStamp {
        modified: UNIX_EPOCH - Duration::from_secs(1),
        len: 3,
        inode: None,
    });
    let json = serde_json::to_string(&to_entry(&original)).unwrap();
    let back = from_entry(serde_json::from_str(&json).unwrap(), &Languages::builtin()).unwrap();
    assert_eq!(back.snapshot.disk, None);
    let huge = serde_json::json!({ "seconds": u64::MAX, "nanos": 999_999_999, "len": 3 });
    let back = read_patched(&serde_json::json!({ "disk": huge })).unwrap();
    assert_eq!(back.snapshot.disk, None);
}

/// 手で書き換えたなどで範囲の外になったタブの幅は、設定に従う
#[test]
fn tab_width_out_of_range_follows_the_config() {
    let back = read_patched(&serde_json::json!({ "tab_width": 0 })).unwrap();
    assert_eq!(back.snapshot.options.tab_width, None);
}

#[test]
fn tabs_with_unreadable_id_are_dropped() {
    assert!(read_patched(&serde_json::json!({ "id": "zz" })).is_none());
}

#[test]
fn language_is_restored_by_name_or_detected_again_from_path() {
    let languages = Languages::builtin();
    let name = |saved: &str, path: Option<&str>| {
        language_of(saved, path.map(Path::new), &languages)
            .name()
            .to_string()
    };
    assert_eq!(name("JSON", Some("/tmp/a.txt")), "JSON", "選んだ言語を保つ");
    assert_eq!(name("TypeScript", None), "TypeScript");
    // 見つからない名前は、パスから決め直す
    assert_eq!(name("Conf", Some("/etc/my.cnf")), "Config");
    assert_eq!(name("Gone", Some("/tmp/a.json")), "JSON");
    assert_eq!(name("Gone", None), languages.plain().name());
    assert_eq!(name("", None), languages.plain().name());
}
