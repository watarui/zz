use super::store::Store;
use super::*;

/// 持ち主と決まった置き場（読み書きするのは持ち主だけ。そのフォルダの持ち主の置き場が、ほかに残っていないこと）。
/// ほかの zz が持ち主と答えたら、2 秒まで、10 ms ごとに置き場を作り直してつかみ直す。
///
/// 錠（flock）は、開いたファイルに付く。同じプロセスのほかのテストのスレッドが子プロセスを作ると、子は、作られた
/// ときに開いていた錠のファイルを、exec するまで持つ。その間に前の置き場を捨てても、錠は外れない（置き場のテストの
/// `claim_after_drop` と同じ）
fn claimed(dir: &Path) -> Store {
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    loop {
        let mut store = Store::new(dir);
        if store.claim() == Holder::This {
            return store;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "前の持ち主の置き場が残っている"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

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
                highlight: Override::On,
            },
            header_row: Some(3),
            disk: KnownDisk::Stamp(DiskStamp {
                modified: UNIX_EPOCH + Duration::new(1_700_000_000, 123_456_789),
                len: 42,
                inode: Some(1_234_567),
            }),
            frozen_columns: 2,
        },
        text: text.map(SessionText::from),
        cursor: 7,
        top_line: 40,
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
            override_value(),
        )
            .prop_map(
                |(wrap, line_numbers, invisibles, table, preview, tab_width, highlight)| {
                    ViewOptions {
                        soft_wrap: wrap,
                        line_numbers,
                        invisibles,
                        table,
                        preview,
                        tab_width: tab_width.and_then(TabWidth::new),
                        highlight,
                    }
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
                    disk: KnownDisk::from(disk),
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
            (text, 1..100usize).prop_map(|(text, times)| SessionText::live(
                Rope::from(text.repeat(times)),
                VERSION_1
            )),
        ]
    }

    fn saved_tab() -> impl Strategy<Value = SessionTab> {
        (
            any::<u128>(),
            any::<bool>(),
            snapshot(),
            proptest::option::of(session_text()),
            any::<usize>(),
            any::<usize>(),
        )
            .prop_map(
                |(id, pinned, snapshot, text, cursor, top_line)| SessionTab {
                    tab: Tab {
                        id: TabId::new(id),
                        pin: if pinned { Pin::Pinned } else { Pin::Unpinned },
                    },
                    snapshot,
                    text,
                    cursor,
                    top_line,
                },
            )
    }

    /// 例ごとの空のデータフォルダ
    fn case_dir() -> PathBuf {
        static CASE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let case = CASE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        temp_dir(&format!("round-trip-{case}"))
    }

    /// タブの本文を参照に置き換えたもの（`session.json` だけを書いて読んだときに戻るもの）
    fn as_referenced(session: &Session, folder: &Path) -> (Session, Vec<Option<TextRef>>) {
        let mut referenced = session.clone();
        let mut texts = Vec::new();
        for (index, tab) in referenced.tabs.iter_mut().enumerate() {
            let reference = tab
                .text
                .as_ref()
                .map(|text| TextRef::new(format!("owner/{index}.txt"), text.len()));
            tab.text = reference.clone().map(|reference| {
                SessionText::File(TextFile {
                    path: folder.join(&reference.file),
                    reference,
                    head: Arc::from(""),
                })
            });
            texts.push(reference);
        }
        (referenced, texts)
    }

    proptest! {
        /// `session.json` は、書いて読むと元と同じになる（付帯情報・本文のファイルの参照・カーソル・選んでいるタブ）
        #[test]
        fn a_written_index_reads_back_the_same(
            tabs in proptest::collection::vec(saved_tab(), 0..4),
            selected in proptest::option::of(any::<u128>()),
        ) {
            let session = Session {
                tabs,
                selected: selected.map(TabId::new),
                save_temporaries: Vec::new(),
            };
            let folder = Path::new("/data/zz/session");
            let (expected, texts) = as_referenced(&session, folder);
            let mut bytes = Vec::new();
            write_json(&mut bytes, &session, &texts).unwrap();
            prop_assert_eq!(read_json(&bytes, folder, &LANGUAGES).unwrap(), expected);
        }
    }

    proptest! {
        // ファイルに書き、ディスクまで書き切るので、例を既定の 3/32（24 例）に減らす。既定の件数に掛けるので、
        // `PROPTEST_CASES` で既定を変えると同じ倍率で変わる
        #![proptest_config(ProptestConfig::with_cases(ProptestConfig::default().cases.saturating_mul(3) / 32))]

        /// セッションは、書いて（別の zz として）読むと元と同じになる（付帯情報・本文・カーソル・選んでいるタブ）
        #[test]
        fn a_written_session_reads_back_the_same(
            tabs in proptest::collection::vec(saved_tab(), 0..4),
            selected in proptest::option::of(any::<u128>()),
        ) {
            let session = Session {
                tabs,
                selected: selected.map(TabId::new),
                save_temporaries: Vec::new(),
            };
            let dir = case_dir();
            claimed(&dir).persist(&session).unwrap();
            let back = claimed(&dir).load(&LANGUAGES).unwrap().unwrap();
            prop_assert_eq!(read_texts(back), session);
            std::fs::remove_dir_all(dir).unwrap();
        }

        /// 画面の本文（Rope）を塊ごとに流して書いたファイルは、本文の UTF-8 そのまま（1 つの文字列で書いたものと同じ）
        #[test]
        fn a_rope_is_written_as_its_text(text in session_text()) {
            let whole = text.loaded().unwrap();
            let dir = case_dir();
            let mut store = claimed(&dir);
            let session = Session {
                tabs: vec![
                    SessionTab { text: Some(text), ..session_tab(Location::Untitled, None) },
                    SessionTab {
                        tab: Tab { id: TabId::new(2), pin: Pin::Unpinned },
                        text: Some(SessionText::Stored(whole.clone())),
                        ..session_tab(Location::Untitled, None)
                    },
                ],
                selected: None,
                save_temporaries: Vec::new(),
            };
            store.persist(&session).unwrap();
            drop(store);
            let back = claimed(&dir).load(&LANGUAGES).unwrap().unwrap();
            for tab in &back.tabs {
                let bytes = match &tab.text {
                    Some(SessionText::File(file)) => std::fs::read(file.path()).ok(),
                    _ => None,
                };
                prop_assert_eq!(bytes.as_deref(), Some(whole.as_bytes()));
            }
            std::fs::remove_dir_all(dir).unwrap();
        }
    }
}

/// ファイルにある本文を読んだもの（書いたものと比べる）
fn read_texts(mut session: Session) -> Session {
    for tab in &mut session.tabs {
        if let Some(SessionText::File(file)) = &tab.text {
            tab.text = Some(SessionText::Stored(read_text(file).unwrap()));
        }
    }
    session
}

/// 書き出す中身は裏のスレッドへ渡して書く。画面の本文（Rope）の clone も渡せる
#[test]
fn the_session_can_be_handed_to_another_thread() {
    fn assert<T: Send + Sync>() {}
    assert::<Rope>();
    assert::<Session>();
}

/// 塊をいくつもまたぐ画面の本文（Rope）も、書いて読むと元と同じ（全角・絵文字が塊の境に来ても崩れない）
#[test]
fn a_rope_spanning_many_chunks_reads_back_the_same() {
    let text = "a\"b\\c\nあ😀\t\u{1}".repeat(10_000);
    let rope = Rope::from(text.as_str());
    assert!(rope.chunks().count() > 10, "塊をまたがない");
    let session = Session {
        tabs: vec![SessionTab {
            text: Some(SessionText::live(rope, VERSION_1)),
            ..session_tab(Location::Untitled, None)
        }],
        selected: None,
        save_temporaries: Vec::new(),
    };
    let dir = temp_dir("chunks");
    claimed(&dir).persist(&session).unwrap();
    let back = read_texts(claimed(&dir).load(&Languages::builtin()).unwrap().unwrap());
    assert_eq!(back.tabs[0].text, Some(SessionText::from(text.as_str())));
    assert_eq!(back, session);
    std::fs::remove_dir_all(dir).unwrap();
}

/// テストで使う画面の本文の版
const VERSION_1: TextVersion = TextVersion {
    view: 1,
    generation: 1,
};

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
    assert!(
        claimed(&dir).load(&Languages::builtin()).unwrap().is_none(),
        "ないときは何も戻さない"
    );
    let session = Session {
        tabs: vec![session_tab(Location::Untitled, Some("memo"))],
        selected: Some(TabId::new(0xabc)),
        save_temporaries: Vec::new(),
    };
    claimed(&dir).persist(&session).unwrap();
    let back = read_texts(claimed(&dir).load(&Languages::builtin()).unwrap().unwrap());
    assert_eq!(back.selected, session.selected);
    assert_eq!(back.tabs.len(), 1);
    assert_eq!(back.tabs[0].text, Some(SessionText::from("memo")));
    std::fs::remove_dir_all(dir).unwrap();
}

/// 書いている途中だった保存の一時ファイルのパスも、書いて読める（次の起動で消す）
#[test]
fn save_temporaries_are_read_back() {
    let dir = temp_dir("save-temporaries");
    let session = Session {
        tabs: Vec::new(),
        selected: None,
        save_temporaries: vec![
            PathBuf::from("/w/.a.txt.zz-1-0.tmp"),
            PathBuf::from("/w/日本語/.b.txt.zz-1-1.tmp"),
        ],
    };
    claimed(&dir).persist(&session).unwrap();
    let back = claimed(&dir).load(&Languages::builtin()).unwrap().unwrap();
    assert_eq!(back.save_temporaries, session.save_temporaries);
    std::fs::remove_dir_all(dir).unwrap();
}

/// 保存の一時ファイルの項目がない `session.json`（項目を足す前に書いたもの）も読め、一時ファイルはないと読む
#[test]
fn a_session_without_save_temporaries_reads_as_none() {
    let json = format!(r#"{{"version":{VERSION},"selected":null,"tabs":[]}}"#);
    let session = read_json(json.as_bytes(), Path::new("/s"), &Languages::builtin()).unwrap();
    assert_eq!(session.save_temporaries, Vec::<PathBuf>::new());
}

/// 保存していない大きなタブを持つセッションを初めて書き出す（本文をすべて書く）時間を測る（落とさない）。
/// 10 MB のタブ 3 つと 100 MB のタブ 1 つを、本文が 1 つの文字列のときと Rope のときで。
/// `cargo test --release -p zz measure_session_save -- --ignored --nocapture`
#[test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_session_save() {
    let line = "the quick brown fox jumps over the lazy dog 0123456789\n";
    let dir = temp_dir("measure");
    for (tabs, megabytes) in [(3, 10), (1, 100)] {
        let text = line.repeat(megabytes * 1024 * 1024 / line.len());
        // 読んだ本文（1 つの文字列）と、画面の本文（Rope。塊ごとに流す）
        let texts = [
            ("stored", SessionText::from(text.as_str())),
            (
                "rope",
                SessionText::live(Rope::from(text.as_str()), VERSION_1),
            ),
        ];
        for (kind, text) in texts {
            let session = Session {
                tabs: (0..tabs)
                    .map(|id| SessionTab {
                        tab: Tab {
                            id: TabId::new(id),
                            pin: Pin::Unpinned,
                        },
                        text: Some(text.clone()),
                        ..session_tab(Location::Untitled, None)
                    })
                    .collect(),
                selected: None,
                save_temporaries: Vec::new(),
            };
            let label = format!("{kind} {tabs} x {megabytes} MB");
            for _ in 0..3 {
                // 別の zz として書く（控えがないので、本文をすべて書く）
                let started = std::time::Instant::now();
                claimed(&dir).persist(&session).unwrap();
                eprintln!("save {label}: {:?}", started.elapsed());
            }
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// このプロセスがこれまでに write に渡したバイト数（Linux の `/proc/self/io` の `wchar`）
fn bytes_written_so_far() -> u64 {
    let io = std::fs::read_to_string("/proc/self/io").unwrap();
    io.lines()
        .find_map(|line| line.strip_prefix("wchar: "))
        .unwrap()
        .parse()
        .unwrap()
}

/// 100 MB の保存していない無題のタブがあるとき、別のタブで 1 字打ったあとの書き出しの、書くバイト数と時間。
/// `cargo test --release -p zz measure_session_save_after_typing -- --ignored --nocapture`
#[test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_session_save_after_typing() {
    let line = "the quick brown fox jumps over the lazy dog 0123456789\n";
    let dir = temp_dir("measure-typing");
    let large = Rope::from(line.repeat(100 * 1024 * 1024 / line.len()).as_str());
    let tab = |id: u128, rope: Rope, generation: u64| SessionTab {
        tab: Tab {
            id: TabId::new(id),
            pin: Pin::Unpinned,
        },
        text: Some(SessionText::live(
            rope,
            TextVersion {
                view: u64::try_from(id).unwrap(),
                generation,
            },
        )),
        ..session_tab(Location::Untitled, None)
    };
    let mut small = Rope::from("memo\n");
    let mut store = claimed(&dir);
    store
        .persist(&Session {
            tabs: vec![tab(1, large.clone(), 0), tab(2, small.clone(), 0)],
            selected: None,
            save_temporaries: Vec::new(),
        })
        .unwrap();
    for typed in 1..=3 {
        small.insert(0, "x");
        let session = Session {
            tabs: vec![tab(1, large.clone(), 0), tab(2, small.clone(), typed)],
            selected: None,
            save_temporaries: Vec::new(),
        };
        let before = bytes_written_so_far();
        let started = std::time::Instant::now();
        store.persist(&session).unwrap();
        let elapsed = started.elapsed();
        let written = bytes_written_so_far() - before;
        eprintln!("typed {typed}: {written} bytes in {elapsed:?}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// 起動のときのセッションの扱い（[`open`]）: ふつうの起動だけが持ち主になろうとし、持ち主と決まってから読む。
/// 読めなければ知らせて空で始める。ほかの zz が持ち主なら、読まずに知らせを足してセッションなしの起動にする。
/// 差分ビューアは錠もつかまない。前からの知らせは消さない
#[test]
fn only_a_normal_launch_that_holds_the_session_reads_it() {
    /// 表の 1 行: 起動の種類・錠の答え・`session.json` が読めるか → 開いた起動の種類・戻したか・呼ばれた順・
    /// 足された知らせ
    struct Case {
        launch: Launch,
        holder: Holder,
        readable: bool,
        launched: Launch,
        restored: bool,
        calls: &'static [&'static str],
        added: Vec<Message>,
    }
    let held = Message::new(
        "Another zz is using the session, so the tabs in this window will not be kept.",
    );
    let earlier = Message::new("Cannot read the settings file");
    let broken = || Broken {
        kept: None,
        reason: "bad".to_string(),
    };
    let saved = || Session {
        tabs: vec![session_tab(Location::Untitled, Some("memo"))],
        selected: None,
        save_temporaries: Vec::new(),
    };
    let quiet = |launch: Launch, holder: Holder| Case {
        launch,
        holder,
        readable: true,
        launched: launch,
        restored: false,
        calls: &[],
        added: vec![],
    };
    let cases = [
        Case {
            launch: Launch::Normal,
            holder: Holder::This,
            readable: true,
            launched: Launch::Normal,
            restored: true,
            calls: &["claim", "load"],
            added: vec![],
        },
        Case {
            launch: Launch::Normal,
            holder: Holder::This,
            readable: false,
            launched: Launch::Normal,
            restored: false,
            calls: &["claim", "load"],
            added: vec![broken().message()],
        },
        Case {
            launch: Launch::Normal,
            holder: Holder::Another,
            readable: true,
            launched: Launch::SessionHeld,
            restored: false,
            calls: &["claim"],
            added: vec![held],
        },
        quiet(Launch::DiffOnly, Holder::This),
        quiet(Launch::DiffOnly, Holder::Another),
        quiet(Launch::SessionHeld, Holder::This),
    ];
    for Case {
        launch,
        holder,
        readable,
        launched,
        restored,
        calls,
        added,
    } in cases
    {
        let case = format!("{launch:?} {holder:?} readable={readable}");
        let called = std::cell::RefCell::new(Vec::new());
        let mut problems = vec![earlier.clone()];
        let (opened, session) = open(
            launch,
            || {
                called.borrow_mut().push("claim");
                holder
            },
            || {
                called.borrow_mut().push("load");
                if readable {
                    Ok(Some(saved()))
                } else {
                    Err(broken())
                }
            },
            &mut problems,
        );
        assert_eq!(opened, launched, "{case}");
        assert_eq!(session.is_some(), restored, "{case}");
        assert_eq!(called.into_inner(), calls, "{case}");
        let mut expected = vec![earlier.clone()];
        expected.extend(added);
        assert_eq!(problems, expected, "{case}");
    }
}

/// 開発のビルドは、セッションの名前（持ち主の錠も）がどれも `.dev` 入りで、入れてある zz（リリースのビルド）の
/// 名前と重ならない。`.dev` を除くとリリースのビルドの名前になる（入れてある zz は、今までのセッションをそのまま
/// 読む）。名前はどれも別
#[test]
fn the_session_of_a_development_build_has_its_own_names() {
    let names = [FILE_NAME, TEXT_FOLDER, BROKEN_FOLDER, HOLDER_LOCK];
    let released = ["session.json", "session", "session.broken", "session.lock"];
    for (name, released) in names.into_iter().zip(released) {
        assert_eq!(name.contains(".dev"), cfg!(debug_assertions), "{name}");
        assert_eq!(name.replacen(".dev", "", 1), released);
    }
    let distinct: std::collections::HashSet<&str> = names.into_iter().collect();
    assert_eq!(distinct.len(), names.len(), "{names:?}");
}

#[test]
fn unreadable_session_is_kept_aside_and_reported() {
    let dir = temp_dir("broken");
    let path = dir.join(FILE_NAME);
    std::fs::write(&path, "{\"version\":2,\"tabs\":[{\"id\":").unwrap();
    let broken = claimed(&dir).load(&Languages::builtin()).err().unwrap();
    let kept = broken_path(&path);
    assert_eq!(broken.kept.as_deref(), Some(kept.as_path()));
    let kept_name = kept.file_name().unwrap().to_str().unwrap();
    assert!(broken.to_string().contains(kept_name), "{broken}");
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
}

/// 書いたタブ 1 つの JSON（本文はファイルの参照）
fn entry_json(session_tab: &SessionTab) -> serde_json::Value {
    let reference = TextRef::new("owner/1-1.txt".to_string(), 1);
    let text = session_tab.text.as_ref().map(|_| &reference);
    serde_json::to_value(to_entry(session_tab, text)).unwrap()
}

/// JSON のタブ 1 つを読む（本文は `x` として読む）
fn read_entry(json: &serde_json::Value) -> Option<SessionTab> {
    let json = json.to_string();
    let entry: TabEntry<'_, TextRef> = serde_json::from_str(&json).unwrap();
    from_entry(entry, &Languages::builtin(), |_| SessionText::from("x"))
}

#[test]
fn json_round_trip_preserves_session() {
    let original = session_tab(Location::File(PathBuf::from("/tmp/a.csv")), Some("x"));
    let back = read_entry(&entry_json(&original)).unwrap();
    assert_eq!(back.tab, original.tab);
    assert_eq!(back.snapshot, original.snapshot);
    assert_eq!(back.text, original.text);
    assert_eq!(back.cursor, 7);
    assert_eq!(back.top_line, 40);
}

/// 書き出した形のタブ 1 つに `patch` の項目を上書きして読む
fn read_patched(patch: &serde_json::Value) -> Option<SessionTab> {
    let mut value = entry_json(&session_tab(Location::Untitled, Some("x")));
    for (key, item) in patch.as_object().unwrap() {
        value[key] = item.clone();
    }
    read_entry(&value)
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

/// 版が今の版と違う・版がない `session.json` は読めない
#[test]
fn a_session_of_another_version_is_unreadable() {
    let languages = Languages::builtin();
    let folder = Path::new("/data/zz/session");
    let json = |version: &str| format!(r#"{{{version}"selected":null,"tabs":[]}}"#);
    let same = json(&format!(r#""version":{VERSION},"#));
    assert!(read_json(same.as_bytes(), folder, &languages).is_ok());
    for other in [VERSION - 1, VERSION + 1, 0] {
        let json = json(&format!(r#""version":{other},"#));
        let error = read_json(json.as_bytes(), folder, &languages).unwrap_err();
        assert!(
            matches!(error, ReadError::Version(found) if found == other),
            "{error:?}"
        );
        assert!(error.to_string().contains(&other.to_string()), "{error}");
    }
    let error = read_json(json("").as_bytes(), folder, &languages).unwrap_err();
    assert!(matches!(error, ReadError::Json(_)), "{error:?}");
}

/// 版が違うものも、壊れたものと同じく退避して知らせる
#[test]
fn a_session_of_another_version_is_kept_aside_and_reported() {
    let dir = temp_dir("version");
    let path = dir.join(FILE_NAME);
    let json = r#"{"version":1,"selected":null,"tabs":[]}"#;
    std::fs::write(&path, json).unwrap();
    let broken = claimed(&dir).load(&Languages::builtin()).err().unwrap();
    let kept = broken_path(&path);
    assert_eq!(broken.kept.as_deref(), Some(kept.as_path()));
    assert!(!path.exists());
    assert_eq!(std::fs::read_to_string(&kept).unwrap(), json);
    let _ = std::fs::remove_dir_all(&dir);
}

/// ない項目は既定値で読み、知らない項目は読み飛ばす（項目を足しても、足す前・足したあとの形を互いに読める）
#[test]
fn missing_fields_read_as_defaults_and_unknown_fields_are_skipped() {
    let json = format!(
        r#"{{"version":{VERSION},"tabs":[{{"id":"1","path":"/w/a.txt","unsaved":true,"future":{{"x":1}}}}],"later":0}}"#
    );
    let session = read_json(json.as_bytes(), Path::new("/s"), &Languages::builtin()).unwrap();
    assert_eq!(session.selected, None);
    assert_eq!(session.tabs.len(), 1, "{session:?}");
    let tab = &session.tabs[0];
    assert_eq!(tab.tab.id, TabId::new(1));
    assert_eq!(tab.tab.pin, Pin::Unpinned);
    assert_eq!(tab.text, None);
    assert_eq!(tab.cursor, 0);
    assert_eq!(tab.top_line, 0);
    assert_eq!(tab.snapshot.changes, Changes::Unsaved);
    assert_eq!(tab.snapshot.encoding, TextEncoding::Utf8);
    assert_eq!(tab.snapshot.options.soft_wrap, Override::FollowConfig);
    assert_eq!(tab.snapshot.options.highlight, Override::FollowConfig);
    assert_eq!(tab.snapshot.language.name(), "Plain Text");
    // 版がなければ読めない（ほかの形かもしれない）
    let error = read_json(br#"{"tabs":[]}"#, Path::new("/s"), &Languages::builtin());
    assert!(matches!(error, Err(ReadError::Json(_))));
}

/// 新しいファイルのタブ（ファイルがまだない）は、JSON を通しても新しいファイルのまま戻る（印は書かない）。
/// ふつうのタブは新しいファイルにならない
#[test]
fn a_new_file_tab_survives_the_json() {
    let mut original = session_tab(Location::File(PathBuf::from("/w/new.txt")), Some("x"));
    original.snapshot.disk = KnownDisk::Absent;
    let json = entry_json(&original);
    assert_eq!(json["new_file"], serde_json::json!(true));
    assert_eq!(json["disk"], serde_json::Value::Null);
    let back = read_entry(&json).unwrap();
    assert_eq!(back.snapshot.disk, KnownDisk::Absent);
    original.snapshot.disk = KnownDisk::Unknown;
    let back = read_entry(&entry_json(&original)).unwrap();
    assert_eq!(back.snapshot.disk, KnownDisk::Unknown);
}

/// ディスクの印で表せない時刻（1970 年より前・手で書き換えて大きすぎる）は残さず、確かめないタブとして戻す
#[test]
fn a_stamp_out_of_range_is_not_kept() {
    let mut original = session_tab(Location::File(PathBuf::from("/w/a.txt")), Some("x"));
    original.snapshot.disk = KnownDisk::Stamp(DiskStamp {
        modified: UNIX_EPOCH - Duration::from_secs(1),
        len: 3,
        inode: None,
    });
    let back = read_entry(&entry_json(&original)).unwrap();
    assert_eq!(back.snapshot.disk, KnownDisk::Unknown);
    let huge = serde_json::json!({ "seconds": u64::MAX, "nanos": 999_999_999, "len": 3 });
    let back = read_patched(&serde_json::json!({ "disk": huge })).unwrap();
    assert_eq!(back.snapshot.disk, KnownDisk::Unknown);
}

/// 色付けの選び直しは `highlight` に書き、欄がなければ（足す前に書いた版 6）選び直していないものとして読む
#[test]
fn the_highlight_choice_is_read_from_its_field() {
    let read = |highlight: serde_json::Value| {
        read_patched(&serde_json::json!({ "highlight": highlight }))
            .unwrap()
            .snapshot
            .options
            .highlight
    };
    assert_eq!(read(serde_json::json!(true)), Override::On);
    assert_eq!(read(serde_json::json!(false)), Override::Off);
    assert_eq!(read(serde_json::Value::Null), Override::FollowConfig);
    let mut original = session_tab(Location::File(PathBuf::from("/w/a.rs")), None);
    original.snapshot.options.highlight = Override::Off;
    assert_eq!(entry_json(&original)["highlight"], serde_json::json!(false));
    original.snapshot.options.highlight = Override::FollowConfig;
    assert_eq!(entry_json(&original)["highlight"], serde_json::Value::Null);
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

/// 本文のファイルの中身は、書いたときの長さで UTF-8 として読めれば本文、短い・長い・読めなければ壊れた本文
#[test]
fn a_text_file_is_checked_by_its_length_and_encoding() {
    assert_eq!(decode_text(b"abc".to_vec(), 3).ok().as_deref(), Some("abc"));
    for (bytes, len, read) in [
        (&b"ab"[..], 3, "ab"),
        (&b"abcd"[..], 3, "abcd"),
        (&b"a\xffb"[..], 3, "a\u{fffd}b"),
    ] {
        assert!(
            matches!(decode_text(bytes.to_vec(), len), Err(TextProblem::Damaged(text)) if text == read),
            "{bytes:?}"
        );
    }
}

/// 先頭は字の途中で切らない。先頭が本文の全部かも答える
#[test]
fn the_head_is_cut_at_a_character_boundary() {
    let short = SessionText::from("short");
    assert_eq!(short.head(), "short");
    assert!(short.head_is_whole());
    let long = "あ".repeat(HEAD_BYTES);
    for text in [
        SessionText::from(long.as_str()),
        SessionText::live(Rope::from(long.as_str()), VERSION_1),
    ] {
        let head = text.head();
        assert_eq!(head.len(), HEAD_BYTES - HEAD_BYTES % 3);
        assert!(long.starts_with(head.as_ref()));
        assert!(!text.head_is_whole());
    }
}
