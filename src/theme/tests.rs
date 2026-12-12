use super::*;

fn hsl(l: f32) -> Hsla {
    Hsla {
        h: 0.6,
        s: 0.2,
        l,
        a: 1.,
    }
}

#[test]
fn shifts_tab_bar_lightness_only_when_too_close_to_body() {
    // 十分に離れていればテーマのまま
    assert_eq!(tab_bar_color(hsl(0.2), hsl(0.3), ThemeMode::Dark), hsl(0.3));
    // 明るいほうに少しだけ離れていれば、同じ向きに離す
    let bar = tab_bar_color(hsl(0.2), hsl(0.22), ThemeMode::Dark);
    assert!((bar.l - 0.26).abs() < 1e-6);
    // 同じ色なら暗くする
    let bar = tab_bar_color(hsl(0.2), hsl(0.2), ThemeMode::Dark);
    assert!((bar.l - 0.14).abs() < 1e-6);
    let bar = tab_bar_color(hsl(0.98), hsl(0.98), ThemeMode::Light);
    assert!((bar.l - 0.91).abs() < 1e-6);
    // 白に近い本文で明るくできなければ暗くする
    let bar = tab_bar_color(hsl(0.99), hsl(1.0), ThemeMode::Light);
    assert!((bar.l - 0.92).abs() < 1e-6);
}

/// 同梱のテーマはどれも読めて、暗い・明るいの組がそろっている（zz だけは選択範囲の色も決めている）
#[test]
fn bundled_themes_load_with_dark_and_light() {
    let mut themes: Vec<_> = BUNDLED
        .iter()
        .flat_map(|(_, text)| {
            let set: gpui_kit::component::ThemeSet =
                serde_json::from_str(&jsonc::to_json(text)).unwrap();
            set.themes
        })
        .map(|theme| {
            (
                theme.name.to_string(),
                theme.mode,
                theme.highlight.is_some(),
                theme.colors.selection.is_some(),
            )
        })
        .collect();
    themes.sort_by(|a, b| a.0.cmp(&b.0));
    let expected = [
        ("Ayu Dark", ThemeMode::Dark, true, false),
        ("Ayu Light", ThemeMode::Light, true, false),
        ("Ayu Mirage", ThemeMode::Dark, true, false),
        ("One Dark", ThemeMode::Dark, true, false),
        ("One Light", ThemeMode::Light, true, false),
        ("Tokyo Day", ThemeMode::Light, true, false),
        ("Tokyo Moon", ThemeMode::Dark, true, false),
        ("Tokyo Night", ThemeMode::Dark, true, false),
        ("Tokyo Storm", ThemeMode::Dark, true, false),
        ("zz Dark", ThemeMode::Dark, true, true),
        ("zz Light", ThemeMode::Light, true, true),
    ]
    .map(|(name, mode, highlight, selection)| (name.to_string(), mode, highlight, selection));
    assert_eq!(themes, expected);
    for (name, ..) in &expected {
        assert!(is_bundled(name), "{name}");
    }
}

/// 同梱でないテーマの名前（利用者が置いたもの）は、ログに名前を書かない
#[test]
fn only_bundled_theme_names_are_bundled() {
    for name in ["My Theme", "zz", "One", "zz dark", ""] {
        assert!(!is_bundled(name), "{name}");
    }
}

#[test]
fn exports_missing_bundled_themes_without_overwriting() {
    let dir = std::env::temp_dir().join(format!("zz-theme-export-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(export_bundled(&dir), Vec::<zz_core::i18n::Message>::new());
    for (name, text) in BUNDLED {
        assert_eq!(std::fs::read_to_string(dir.join(name)).unwrap(), text);
    }
    let path = dir.join("zz.jsonc");
    // 書き換えたものはそのまま残す
    std::fs::write(&path, "{}").unwrap();
    assert_eq!(export_bundled(&dir), Vec::<zz_core::i18n::Message>::new());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{}");
    std::fs::remove_dir_all(&dir).unwrap();
}

fn hex(text: &str) -> Color {
    Color::parse(text).unwrap()
}

/// 色の並びを `#rrggbb` の色にする（読み方の違う同じ色を比べるため）
fn rgb_of(colors: &[Hsla]) -> Vec<Color> {
    colors.iter().map(|&color| to_color(color)).collect()
}

/// 同梱のテーマはどれも、すべてのモードの色を書いている。zz Dark / zz Light の色は組み込みの色と同じ
#[test]
fn bundled_themes_color_every_vim_mode() {
    let mut themes = Vec::new();
    for (_, text) in BUNDLED {
        for (name, extras) in read_extras(&jsonc::to_json(text)) {
            let colors = extras.modes;
            let missing: Vec<_> = mode_colors::MODES
                .into_iter()
                .filter(|&mode| colors.get(mode).is_none())
                .collect();
            assert_eq!(missing, [], "{name}");
            themes.push((name, colors.map(|_, color| color.map(to_color))));
        }
    }
    assert_eq!(themes.len(), 11);
    let colors_of = |wanted: &str| {
        themes
            .iter()
            .find(|(name, _)| name == wanted)
            .map(|(_, colors)| *colors)
            .unwrap()
    };
    let built_in = |colors: PerMode<Color>| colors.map(|_, color| Some(color));
    assert_eq!(colors_of("zz Dark"), built_in(mode_colors::BUILT_IN_DARK));
    assert_eq!(colors_of("zz Light"), built_in(mode_colors::BUILT_IN_LIGHT));
}

/// 同梱のテーマはどれも、キーガイドの案内の色を書いていて、どのモードの色とも違う。
/// zz Dark / zz Light の色は組み込みの色と同じ
#[test]
fn bundled_themes_color_the_key_guide_hint() {
    let mut themes = Vec::new();
    for (_, text) in BUNDLED {
        for (name, extras) in read_extras(&jsonc::to_json(text)) {
            let key_guide = extras.key_guide.map(to_color);
            assert!(key_guide.is_some(), "{name}");
            let modes = mode_colors::MODES.map(|mode| extras.modes.get(mode).map(to_color));
            assert!(!modes.contains(&key_guide), "{name}");
            themes.push((name.to_string(), key_guide));
        }
    }
    assert_eq!(themes.len(), 11);
    let color_of = |wanted: &str| {
        themes
            .iter()
            .find(|(name, _)| name == wanted)
            .and_then(|(_, color)| *color)
    };
    assert_eq!(color_of("zz Dark"), Some(mode_colors::KEY_GUIDE_DARK));
    assert_eq!(color_of("zz Light"), Some(mode_colors::KEY_GUIDE_LIGHT));
}

/// 同梱のテーマはどれも、ラベルの色を書いている。zz Dark / zz Light の色は組み込みの色と同じ
#[test]
fn bundled_themes_color_the_labels() {
    let mut themes = Vec::new();
    for (_, text) in BUNDLED {
        for (name, extras) in read_extras(&jsonc::to_json(text)) {
            let label = extras.label.map(to_color);
            assert!(label.is_some(), "{name}");
            themes.push((name.to_string(), label));
        }
    }
    assert_eq!(themes.len(), 11);
    let color_of = |wanted: &str| {
        themes
            .iter()
            .find(|(name, _)| name == wanted)
            .and_then(|(_, color)| *color)
    };
    assert_eq!(color_of("zz Dark"), Some(mode_colors::LABEL_DARK));
    assert_eq!(color_of("zz Light"), Some(mode_colors::LABEL_LIGHT));
}

/// 同梱のテーマはどれも、Markdown の箇条書きの印（`-` `*` `1.`）・区切り・強調を塗る。名前がなければ `.` の前の
/// 名前（`punctuation` など）に戻って引くので、エディタコンポーネントと同じ引き方で確かめる
#[test]
fn bundled_themes_style_markdown_lists_and_emphasis() {
    const NAMES: [&str; 5] = [
        "punctuation.list_marker",
        "punctuation.delimiter",
        "punctuation.special",
        "emphasis",
        "emphasis.strong",
    ];
    let mut themes = 0;
    for (_, text) in BUNDLED {
        let set: gpui_kit::component::ThemeSet =
            serde_json::from_str(&jsonc::to_json(text)).unwrap();
        for theme in set.themes {
            let syntax = &theme.highlight.as_ref().unwrap().syntax;
            let missing: Vec<_> = NAMES
                .into_iter()
                .filter(|name| syntax.style(name).is_none())
                .collect();
            assert_eq!(missing, Vec::<&str>::new(), "{}", theme.name);
            themes += 1;
        }
    }
    assert_eq!(themes, 11);
}

#[test]
fn reads_mode_colors_and_skips_ones_it_cannot_read() {
    let json = r##"{
            "name": "Mine",
            "themes": [
                {
                    "name": "Mine Dark",
                    "mode": "dark",
                    "colors": {
                        "background": "#000000",
                        "vim.normal.background": "#112233",
                        "vim.insert.background": "#11223380",
                        "vim.visual.background": "pastel",
                        "vim.visual_line.background": 42,
                        "status_bar.key_guide.background": "#445566",
                        "label_jump.label.background": "#aa3366"
                    }
                },
                {
                    "name": "Mine Dim",
                    "mode": "dark",
                    "colors": {
                        "status_bar.key_guide.background": "pastel",
                        "label_jump.label.background": "pastel"
                    }
                },
                { "name": "Mine Light", "mode": "light" }
            ]
        }"##;
    let themes = read_extras(json);
    assert_eq!(themes.len(), 3);
    let (name, dark) = &themes[0];
    assert_eq!(dark.key_guide.map(to_color), Some(hex("#445566")));
    assert_eq!(dark.label.map(to_color), Some(hex("#aa3366")));
    let dark = &dark.modes;
    assert_eq!(name, "Mine Dark");
    assert_eq!(dark.normal.map(to_color), Some(hex("#112233")));
    // 半透明の色も読む（描くときにステータスバーの地に重ねる）
    assert!(
        dark.insert
            .is_some_and(|color| (color.a - 0.5).abs() < 0.01)
    );
    assert_eq!((dark.visual, dark.visual_line), (None, None));
    assert_eq!((dark.visual_block, dark.command), (None, None));
    // 読めないキーガイドの案内とラベルの色は、書かれていないのと同じ
    assert_eq!(themes[1].1, Extras::default());
    assert_eq!(themes[2].1, Extras::default());
    assert_eq!(read_extras("{ not json"), []);
}

/// テーマ 1 つ分（`highlight` の中身）だけのテーマファイルから、列の色を読む
fn csv_columns_in(highlight: &str) -> Option<Vec<Color>> {
    let json = format!(
        r#"{{ "name": "Mine", "themes": [{{ "name": "Mine Dark", "mode": "dark", "highlight": {highlight} }}] }}"#
    );
    let themes = read_extras(&json);
    assert_eq!(themes.len(), 1, "{json}");
    Some(rgb_of(themes[0].1.csv_columns.as_ref()?))
}

#[test]
fn reads_csv_columns_in_order() {
    assert_eq!(
        csv_columns_in(r##"{ "csv.columns": ["#112233", "#AABBCC", "#123"] }"##),
        Some(vec![hex("#112233"), hex("#aabbcc"), hex("#112233")])
    );
    // 1 色でもよい（すべての列がその色）
    assert_eq!(
        csv_columns_in(r##"{ "csv.columns": ["#445566"] }"##),
        Some(vec![hex("#445566")])
    );
    // 半透明の色も、ほかの色と同じく透明度ごと読む
    let json =
        r##"{ "themes": [{ "name": "A", "highlight": { "csv.columns": ["#11223380"] } }] }"##;
    let alpha = read_extras(json)[0]
        .1
        .csv_columns
        .as_ref()
        .map(|colors| colors[0].a);
    assert!(
        alpha.is_some_and(|alpha| (alpha - 0.5).abs() < 0.01),
        "{alpha:?}"
    );
}

/// 列の色が書かれていない・読めないテーマは `None`（設定か組み込みの色になる）。
/// 読めない色が 1 つでもあれば配列ごと使わない。モード表示の色はそのまま読む
#[test]
fn csv_columns_are_none_when_missing_or_unreadable() {
    for highlight in [
        "{}",
        "null",
        r#"{ "csv.columns": [] }"#,
        r##"{ "csv.columns": ["#112233", "pastel"] }"##,
        r##"{ "csv.columns": ["#112233", 42] }"##,
        r##"{ "csv.columns": "#112233" }"##,
        r#"{ "csv.columns": null }"#,
    ] {
        assert_eq!(csv_columns_in(highlight), None, "{highlight}");
    }
    // `highlight` がないテーマ・`colors` に書いた列の色（置き場所が違う）も読まない
    let json = r##"{
            "themes": [
                { "name": "A", "colors": { "csv.columns": ["#112233"], "vim.normal.background": "#445566" } },
                { "name": "B", "highlight": null, "colors": { "vim.normal.background": "#445566" } }
            ]
        }"##;
    let themes = read_extras(json);
    assert_eq!(themes.len(), 2);
    for (name, extras) in themes {
        assert_eq!(extras.csv_columns, None, "{name}");
        assert_eq!(
            extras.modes.normal.map(to_color),
            Some(hex("#445566")),
            "{name}"
        );
    }
}

/// 同梱のテーマで列の色を書いているのは zz Dark / zz Light だけで、色は組み込みの 12 色と同じ。
/// ほかの同梱のテーマは組み込みの色を使う（テーマの色のまま、今までと同じ見た目）
#[test]
fn bundled_zz_themes_write_the_built_in_csv_columns() {
    use crate::highlight::ColumnColors;
    let mut written = Vec::new();
    for (_, text) in BUNDLED {
        for (name, extras) in read_extras(&jsonc::to_json(text)) {
            if let Some(columns) = extras.csv_columns {
                written.push((name.to_string(), columns));
            }
        }
    }
    let names: Vec<_> = written.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["zz Dark", "zz Light"]);
    assert_eq!(
        rgb_of(&written[0].1),
        rgb_of(&ColumnColors::built_in(true).colors())
    );
    assert_eq!(
        rgb_of(&written[1].1),
        rgb_of(&ColumnColors::built_in(false).colors())
    );
}

/// 同梱のテーマだけを読み込み、見えないウインドウを 1 つ開く
fn bundled_only(cx: &mut gpui_kit::TestAppContext) -> &mut gpui_kit::VisualTestContext {
    cx.update(|cx| {
        gpui_kit::init(cx);
        assert_eq!(load_from(None, cx), Vec::<zz_core::i18n::Message>::new());
    });
    cx.add_empty_window()
}

/// `preset` のテーマを `configure` した設定で当て、モード表示の色を返す
fn badges_with(
    cx: &mut gpui_kit::VisualTestContext,
    preset: &str,
    configure: impl FnOnce(&mut AppConfig),
) -> Option<PerMode<Badge>> {
    let mut config = AppConfig::default();
    config.theme.preset = zz_core::config::NonBlank::parse(preset).unwrap();
    configure(&mut config);
    cx.update(|window, cx| {
        apply(&config, window, cx);
        assert_eq!(current(cx).as_ref(), preset);
        cx.global::<ModeBadges>().0
    })
}

/// 今当てている配色の、キーガイドの案内の色
fn key_guide(cx: &mut gpui_kit::VisualTestContext) -> Badge {
    cx.update(|_, cx| key_guide_badge(cx)).unwrap()
}

/// 今当てている配色の、ラベルジャンプのラベルの色
fn label(cx: &mut gpui_kit::VisualTestContext) -> Badge {
    cx.update(|_, cx| label_badge(cx)).unwrap()
}

#[gpui_kit::test]
fn mode_badges_come_from_config_then_theme(cx: &mut gpui_kit::TestAppContext) {
    let cx = bundled_only(cx);
    let badges = badges_with(cx, "One Dark", |_| {}).unwrap();
    // One Dark のテーマファイルの色。淡い地なので、文字はステータスバーの地の色
    assert_eq!(
        badges.normal,
        Badge {
            background: hex("#a1c1e4"),
            text: hex("#3b414d"),
        }
    );
    assert_eq!(badges.visual_block.background, hex("#dac99e"));

    // 設定に書いたモードだけ設定の色。ただしステータスバーに近すぎる色は、見分けられるまで離す
    let badges = badges_with(cx, "One Dark", |config| {
        config.vim.colors.insert = Some(hex("#203050"));
    })
    .unwrap();
    let bar = cx.update(|_, cx| to_color(Theme::global(cx).status_bar));
    assert!(hex("#203050").contrast_ratio(bar) < mode_colors::MIN_SURFACE_CONTRAST);
    assert_eq!(
        badges.insert.background,
        hex("#203050").separated_from(bar, mode_colors::MIN_SURFACE_CONTRAST)
    );
    assert!(
        badges.insert.background.contrast_ratio(badges.insert.text) >= mode_colors::MIN_CONTRAST
    );
    assert_eq!(badges.normal.background, hex("#a1c1e4"));
    // キーガイドの案内も、設定に書けば設定の色
    badges_with(cx, "One Dark", |config| {
        config.vim.key_guide_color = Some(hex("#203050"));
    });
    let guide = key_guide(cx);
    assert_eq!(
        guide.background,
        hex("#203050").separated_from(bar, mode_colors::MIN_SURFACE_CONTRAST)
    );
    assert!(guide.background.contrast_ratio(guide.text) >= mode_colors::MIN_CONTRAST);

    // 色を付けない設定
    let badges = badges_with(cx, "One Dark", |config| {
        config.vim.mode_colors = false;
        config.vim.colors.insert = Some(hex("#203050"));
    });
    assert_eq!(badges, None);
    cx.update(|_, cx| assert_eq!(mode_badge(ModeKind::Insert, cx), None));
    // キーガイドの案内はモードの色ではないので、色を付けたまま
    assert_eq!(key_guide(cx).background, hex("#bcbfc7"));
}

/// テーマファイルに書いたラベルの色を使う。文字は本文の地の色と文字色のうち、読めるほう
#[gpui_kit::test]
fn the_label_color_comes_from_the_theme_file(cx: &mut gpui_kit::TestAppContext) {
    let cx = bundled_only(cx);
    cx.update(|_, cx| {
        register(
            r##"{
                "name": "Mine",
                "themes": [{
                    "name": "Mine Dark",
                    "mode": "dark",
                    "colors": {
                        "background": "#000000",
                        "foreground": "#ffffff",
                        "label_jump.label.background": "#336699"
                    }
                }]
            }"##,
            cx,
        )
        .unwrap();
    });
    badges_with(cx, "Mine Dark", |_| {});
    assert_eq!(
        label(cx),
        Badge {
            background: hex("#336699"),
            text: hex("#ffffff"),
        }
    );
}

/// 同梱のどのテーマでも、地はテーマファイルの色で、文字は読める（AA）。
/// 文字色が中くらいの明るさのテーマ（Ayu Light・Tokyo Day）だけ、テーマの色では足りずに黒で書く
#[gpui_kit::test]
fn every_bundled_theme_draws_readable_mode_badges(cx: &mut gpui_kit::TestAppContext) {
    let cx = bundled_only(cx);
    let names = cx.update(|_, cx| names(cx));
    assert_eq!(names.len(), 11);
    let mut black_or_white = Vec::new();
    let mut labels_in_black_or_white = Vec::new();
    for name in names {
        let themed = cx.update(|_, cx| cx.global::<ThemeExtras>().0[&name].modes);
        let badges = badges_with(cx, &name, |_| {}).unwrap();
        let (surface, foreground) = cx.update(|_, cx| {
            let theme = Theme::global(cx);
            (to_color(theme.status_bar), to_color(theme.foreground))
        });
        for mode in mode_colors::MODES {
            let badge = badges.get(mode);
            assert_eq!(
                Some(badge.background),
                themed
                    .get(mode)
                    .map(to_color)
                    .map(|color| color.separated_from(surface, mode_colors::MIN_SURFACE_CONTRAST))
            );
            assert!(
                badge.background.contrast_ratio(surface) >= mode_colors::MIN_SURFACE_CONTRAST,
                "{name} {mode}: 地が {} でステータスバーに溶ける",
                badge.background
            );
            assert!(
                badge.background.contrast_ratio(badge.text) >= mode_colors::MIN_CONTRAST,
                "{name} {mode}"
            );
            if badge.text != surface && badge.text != foreground {
                black_or_white.push(name.to_string());
            }
        }
        // キーガイドの案内も同じ（地はテーマファイルの色で、文字は読める）
        let themed = cx.update(|_, cx| cx.global::<ThemeExtras>().0[&name].key_guide);
        let badge = key_guide(cx);
        assert_eq!(
            Some(badge.background),
            themed
                .map(to_color)
                .map(|color| color.separated_from(surface, mode_colors::MIN_SURFACE_CONTRAST)),
            "{name}"
        );
        assert!(
            badge.background.contrast_ratio(surface) >= mode_colors::MIN_SURFACE_CONTRAST,
            "{name}: 地が {} でステータスバーに溶ける",
            badge.background
        );
        assert!(
            badge.background.contrast_ratio(badge.text) >= mode_colors::MIN_CONTRAST,
            "{name}"
        );
        if badge.text != surface && badge.text != foreground {
            black_or_white.push(name.to_string());
        }
        // ラベルは本文の上に描くので、文字の候補は本文の地の色と文字色。書いていないテーマは組み込みの色
        let (dark, background) = cx.update(|_, cx| {
            let theme = Theme::global(cx);
            (theme.mode.is_dark(), to_color(theme.background))
        });
        let themed = cx.update(|_, cx| cx.global::<ThemeExtras>().0[&name].label);
        let built_in = if dark {
            mode_colors::LABEL_DARK
        } else {
            mode_colors::LABEL_LIGHT
        };
        let badge = label(cx);
        assert_eq!(
            badge.background,
            themed
                .map_or(built_in, to_color)
                .separated_from(background, mode_colors::MIN_SURFACE_CONTRAST),
            "{name}"
        );
        assert!(
            badge.background.contrast_ratio(background) >= mode_colors::MIN_SURFACE_CONTRAST,
            "{name}: ラベルの地が {} で本文に溶ける",
            badge.background
        );
        assert!(
            badge.background.contrast_ratio(badge.text) >= mode_colors::MIN_CONTRAST,
            "{name}"
        );
        if badge.text != background && badge.text != foreground {
            labels_in_black_or_white.push(name.to_string());
        }
        // ラベルの地は、カーソル・検索の印・選択のどれともはっきり違う
        let others = cx.update(|_, cx| {
            let theme = Theme::global(cx);
            [theme.caret, theme.warning, theme.selection].map(to_color)
        });
        for other in others {
            assert!(far_apart(badge.background, other), "{name} {other}");
        }
    }
    black_or_white.dedup();
    // 離したあとの地が、テーマの 2 色（ステータスバーの地・文字色）のどちらからも 4.5 に届かないテーマだけ、
    // 白か黒で書く（One Light は、淡い地を離して中くらいの明るさになったので、ここに入る）
    assert_eq!(black_or_white, ["Ayu Light", "One Light", "Tokyo Day"]);
    // ラベルの地が本文の地とも文字色とも近い明るさのテーマだけ、白か黒で書く
    assert_eq!(
        labels_in_black_or_white,
        ["Tokyo Moon", "Tokyo Storm", "Ayu Light", "Tokyo Day"]
    );
}

/// 同じテーマを 2 度当てても、zz が重ねた色（タブバーの地・問いの重ね）は残る。
///
/// コンポーネントは「この更新で触っていない欄」を**更新の前の値**と比べて決め、触っていない欄にはテーマ
/// ファイルの色を戻す。テーマを入れるのと zz が重ねるのを 1 回の更新でやると、2 度目は「前と同じ値を書いた」
/// = 触っていない、と見なされて直しが捨てられる（起動では、ウインドウの外観の知らせで 2 度目が来る）
#[gpui_kit::test]
fn applying_the_same_theme_twice_keeps_the_colors_zz_adds(cx: &mut gpui_kit::TestAppContext) {
    let cx = bundled_only(cx);
    let colors = |cx: &mut gpui_kit::VisualTestContext| {
        cx.update(|_, cx| {
            let theme = Theme::global(cx);
            (
                to_color(theme.tab_bar),
                to_color(theme.overlay),
                theme.overlay.a,
            )
        })
    };
    badges_with(cx, "zz Dark", |_| {});
    let once = colors(cx);
    // テーマファイルの色（`#1c1c1c`）そのままではなく、本文の地から離した色
    assert_ne!(once.0, hex("#1c1c1c"));
    badges_with(cx, "zz Dark", |_| {});
    assert_eq!(colors(cx), once, "2 度目で直しが捨てられている");
    // 別のテーマを挟んで戻しても同じ
    badges_with(cx, "One Dark", |_| {});
    badges_with(cx, "zz Dark", |_| {});
    assert_eq!(colors(cx), once);
}

/// 同梱のどのテーマでも、CSV の列の色と、レコードの形に合わない所の色は本文の地の上で読める（AA）。
/// 組み込みの 12 色は明るいテーマの地で 3.06〜3.85 しかなかったので、使うときに濃くしている
#[gpui_kit::test]
fn every_bundled_theme_colors_csv_columns_readably(cx: &mut gpui_kit::TestAppContext) {
    use crate::highlight::{ColumnColors, editor_background, readable_misfit_color};
    let cx = bundled_only(cx);
    let names = cx.update(|_, cx| names(cx));
    assert_eq!(names.len(), 11);
    for name in names {
        badges_with(cx, &name, |_| {});
        let (columns, misfit, body) = cx.update(|_, cx| {
            let config = AppConfig::default();
            (
                rgb_of(&ColumnColors::current(&config, cx).colors()),
                to_color(readable_misfit_color(cx)),
                to_color(editor_background(cx)),
            )
        });
        assert_eq!(columns.len(), 12, "{name}");
        for color in &columns {
            assert!(
                color.contrast_ratio(body) >= mode_colors::MIN_CONTRAST,
                "{name}: 列の色 {color} が本文の地 {body} に埋もれる"
            );
        }
        // 濃くしても 12 色は重ならない（列どうしを見分けられる）
        let mut distinct: Vec<u32> = columns.iter().map(|color| color.to_u32()).collect();
        distinct.sort_unstable();
        distinct.dedup();
        assert_eq!(distinct.len(), 12, "{name}");
        assert!(
            misfit.contrast_ratio(body) >= mode_colors::MIN_CONTRAST,
            "{name}: 合わない所の色 {misfit}"
        );
    }
}

/// 同梱のどのテーマでも、パレットの一致した文字の色は、一覧の地と選んでいる行の地のどちらの上でも読め（AA）、
/// ふつうの候補の文字の色と見分けられる
#[gpui_kit::test]
fn every_bundled_theme_colors_palette_matches_readably(cx: &mut gpui_kit::TestAppContext) {
    let cx = bundled_only(cx);
    let names = cx.update(|_, cx| names(cx));
    assert_eq!(names.len(), 11);
    for name in names {
        badges_with(cx, &name, |_| {});
        let (matched, list, selected, text) = cx.update(|_, cx| {
            let theme = Theme::global(cx);
            (
                to_color(palette_match_color(cx)),
                to_color(theme.popover),
                to_color(theme.popover.blend(theme.list_active)),
                to_color(theme.popover_foreground),
            )
        });
        assert!(
            matched.contrast_ratio(list) >= mode_colors::MIN_CONTRAST,
            "{name}: 一致の色 {matched} が一覧の地 {list} に埋もれる"
        );
        assert!(
            matched.contrast_ratio(selected) >= mode_colors::MIN_CONTRAST,
            "{name}: 一致の色 {matched} が選んでいる行の地 {selected} に埋もれる"
        );
        assert!(
            far_apart(matched, text),
            "{name}: 一致の色 {matched} がふつうの文字の色 {text} と見分けにくい"
        );
    }
}

/// 問いを出すときに窓を覆う層は、同梱のどのテーマでも「覆った」と分かる（コンポーネントの既定の黒の α だと、
/// 暗いテーマでは `#141414` → `#101010` しか変わらなかった）。暗いテーマは明るく、明るいテーマは暗くなる
#[gpui_kit::test]
fn every_bundled_theme_dims_the_window_visibly(cx: &mut gpui_kit::TestAppContext) {
    let cx = bundled_only(cx);
    let names = cx.update(|_, cx| names(cx));
    assert_eq!(names.len(), 11);
    for name in names {
        badges_with(cx, &name, |_| {});
        let (overlay, body, dark) = cx.update(|_, cx| {
            let theme = Theme::global(cx);
            let body = theme
                .highlight_theme
                .style
                .editor_background
                .unwrap_or(theme.background);
            (theme.overlay, body, theme.mode.is_dark())
        });
        let contrast = if dark {
            OVERLAY_CONTRAST_DARK
        } else {
            OVERLAY_CONTRAST_LIGHT
        };
        let dimmed = body.blend(overlay);
        let moved = dimmed.l - body.l;
        assert!(
            moved.abs() >= contrast - 1e-4,
            "{name}: 明るさが {moved} しか動かない（地 {}、覆う色 {:?}）",
            body.l,
            overlay
        );
        assert_eq!(
            moved > 0.,
            dark,
            "{name}: 暗いテーマは明るく、明るいテーマは暗くなる"
        );
        // 薄く覆う（後ろの本文が読めなくならない）
        assert!(
            overlay.a <= MAX_OVERLAY_ALPHA,
            "{name}: 濃さが {} で濃すぎる",
            overlay.a
        );
    }
}

/// 覆う層の色の決め方: テーマの色で薄く届くならその色、届かないなら地から遠い端に振る
#[test]
fn the_overlay_covers_from_the_far_end_when_the_theme_color_cannot_reach() {
    let hsla = |color: &str| -> Hsla { rgb(Color::parse(color).unwrap().to_u32()).into() };
    let black = Hsla {
        h: 0.,
        s: 0.,
        l: 0.,
        a: 0.2,
    };
    // 真っ黒に近い地: 黒で覆っても暗くならないので、白で薄く覆う
    let body = hsla("#141414");
    let veil = overlay_color(black, body, ThemeMode::Dark);
    assert!((veil.l - 1.).abs() < 1e-6, "{veil:?}");
    assert!(veil.a <= MAX_OVERLAY_ALPHA, "{veil:?}");
    assert!(
        (body.blend(veil).l - body.l) >= OVERLAY_CONTRAST_DARK - 1e-4,
        "{:?}",
        body.blend(veil)
    );
    // 明るい地: 黒のまま薄く覆える
    let body = hsla("#fafafa");
    let veil = overlay_color(black, body, ThemeMode::Light);
    assert!(veil.l.abs() < 1e-6, "{veil:?}");
    assert!(veil.a <= MAX_OVERLAY_ALPHA, "{veil:?}");
    assert!(
        (body.l - body.blend(veil).l) >= OVERLAY_CONTRAST_LIGHT - 1e-4,
        "{:?}",
        body.blend(veil)
    );
    // テーマが書いた色で届くなら、その色味のまま濃さだけ決める
    let tinted = Hsla {
        h: 0.6,
        s: 0.5,
        l: 0.9,
        a: 0.02,
    };
    let body = hsla("#141414");
    let veil = overlay_color(tinted, body, ThemeMode::Dark);
    assert!(
        (veil.h - tinted.h).abs() < 1e-6 && (veil.l - tinted.l).abs() < 1e-6,
        "{veil:?}"
    );
    assert!(veil.a > tinted.a, "薄すぎる α は上げる: {veil:?}");
}

/// 赤・緑・青のどれかが 0x40 以上離れている（目で見分けられる）
fn far_apart(a: Color, b: Color) -> bool {
    [
        (a.red(), b.red()),
        (a.green(), b.green()),
        (a.blue(), b.blue()),
    ]
    .iter()
    .any(|&(x, y)| x.abs_diff(y) >= 0x40)
}

/// 設定フォルダのテーマは、同じ名前の同梱のテーマより優先する（読み直しても入れ替わらない）。
/// フォルダのテーマに書かれていないモードは組み込みの色。列の色（`csv.columns`）は省ける項目なので、
/// 書いていないテーマでも組み込みの列の色になる
#[gpui_kit::test]
fn themes_in_the_folder_win_over_bundled_ones(cx: &mut gpui_kit::TestAppContext) {
    let dir = std::env::temp_dir().join(format!("zz-theme-folder-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("zz.jsonc"),
        r##"// 書き換えた zz
            {
              "name": "zz",
              "themes": [{
                "name": "zz Dark",
                "mode": "dark",
                "colors": {
                  "background": "#102030",
                  "vim.insert.background": "#405060",
                },
              }],
            }"##,
    )
    .unwrap();
    cx.update(|cx| {
        gpui_kit::init(cx);
        assert_eq!(
            load_from(Some(&dir), cx),
            Vec::<zz_core::i18n::Message>::new()
        );
        assert_eq!(
            load_from(Some(&dir), cx),
            Vec::<zz_core::i18n::Message>::new()
        );
    });
    let cx = cx.add_empty_window();
    let badges = badges_with(cx, "zz Dark", |_| {}).unwrap();
    let background = cx.update(|_, cx| to_color(Theme::global(cx).background));
    assert_eq!(background, hex("#102030"));
    let bar = cx.update(|_, cx| to_color(Theme::global(cx).status_bar));
    assert_eq!(
        badges.insert.background,
        hex("#405060").separated_from(bar, mode_colors::MIN_SURFACE_CONTRAST)
    );
    assert_eq!(badges.normal.background, mode_colors::BUILT_IN_DARK.normal);
    // キーガイドの案内とラベルの色も、書いていなければ組み込みの色
    assert_eq!(key_guide(cx).background, mode_colors::KEY_GUIDE_DARK);
    assert_eq!(label(cx).background, mode_colors::LABEL_DARK);
    let columns = cx.update(|_, cx| {
        let config = AppConfig::default();
        let body = crate::highlight::editor_background(cx);
        (
            csv_columns(cx),
            crate::highlight::ColumnColors::current(&config, cx),
            body,
        )
    });
    assert_eq!(
        (columns.0, columns.1),
        (
            None,
            crate::highlight::ColumnColors::built_in(true).readable_on(columns.2)
        )
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// 読めないテーマファイルと読めない色は、`warn` の行に種類と位置（JSON の行・列、色の項目と値の型）だけを書く。
/// 誤りの文・テーマの名前・書いた値は、同じ名前の `trace` の行にだけ出る
#[gpui_kit::test]
fn theme_problems_log_their_kind_without_the_written_values(cx: &mut gpui_kit::TestAppContext) {
    let dir = std::env::temp_dir().join(format!("zz-theme-log-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("broken.json"), r#"{"themes": "secret-themes"}"#).unwrap();
    std::fs::write(
        dir.join("odd.jsonc"),
        r#"{
              "name": "Secret Set",
              "themes": [{
                "name": "Secret Dark",
                "mode": "dark",
                "colors": {
                  "vim.normal.background": "secret-color",
                  "label_jump.label.background": 7,
                },
              }],
            }"#,
    )
    .unwrap();
    let mut problems = Vec::new();
    let lines = crate::test_support::capture_log(|| {
        cx.update(|cx| {
            gpui_kit::init(cx);
            problems = load_from(Some(&dir), cx);
        });
    });
    assert_eq!(problems.len(), 1, "{problems:?}");
    let above_trace: Vec<_> = lines
        .iter()
        .filter(|line| line.text.starts_with("theme.") && line.level != log::Level::Trace)
        .map(|line| (line.level, line.text.as_str()))
        .collect();
    assert_eq!(
        above_trace,
        [
            (
                log::Level::Warn,
                "theme.load_failed name=broken.json reason=data line=1 column=26"
            ),
            (
                log::Level::Warn,
                "theme.invalid_color key=vim.normal.background kind=string"
            ),
            (
                log::Level::Warn,
                "theme.invalid_color key=label_jump.label.background kind=number"
            ),
        ]
    );
    let traced: Vec<_> = lines
        .iter()
        .filter(|line| line.text.starts_with("theme.") && line.level == log::Level::Trace)
        .map(|line| line.text.as_str())
        .collect();
    assert_eq!(traced.len(), 3, "{traced:#?}");
    assert!(traced[0].contains("secret-themes"), "{traced:#?}");
    assert!(traced[1].contains("Secret Dark") && traced[1].contains("secret-color"));
    let leaks: Vec<_> = lines
        .iter()
        .filter(|line| {
            line.level != log::Level::Trace && line.text.to_lowercase().contains("secret")
        })
        .collect();
    assert!(leaks.is_empty(), "{leaks:#?}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// UI のフォントは、テーマファイルが決めていればそのまま、決めていなければ OS のもの（なければ GPUI の決め方に任せる名前）
#[test]
fn ui_font_follows_the_theme_or_the_system() {
    let themed = SharedString::new_static("Theme Sans");
    let system = SharedString::new_static("System Sans");
    assert_eq!(ui_font_family(Some(&themed), Some(&system)), None);
    assert_eq!(ui_font_family(Some(&themed), None), None);
    assert_eq!(ui_font_family(None, Some(&system)), Some(system.clone()));
    assert_eq!(
        ui_font_family(None, None),
        Some(SharedString::new_static(SYSTEM_UI_FONT))
    );
}

/// UI のフォントを決めたテーマから、決めていないテーマに替えると、前のテーマのフォントを残さない
#[gpui_kit::test]
fn switching_to_a_theme_without_a_ui_font_drops_the_previous_one(
    cx: &mut gpui_kit::TestAppContext,
) {
    let dir = std::env::temp_dir().join(format!("zz-theme-ui-font-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("fonty.jsonc"),
        r#"{
              "name": "Fonty",
              "themes": [{ "name": "Fonty Dark", "mode": "dark", "font.family": "Fonty Sans", "colors": {} }],
            }"#,
    )
    .unwrap();
    cx.update(|cx| {
        gpui_kit::init(cx);
        assert_eq!(
            load_from(Some(&dir), cx),
            Vec::<zz_core::i18n::Message>::new()
        );
    });
    let cx = cx.add_empty_window();
    let ui_font = |cx: &mut gpui_kit::VisualTestContext, preset: &str| {
        let mut config = AppConfig::default();
        config.theme.preset = zz_core::config::NonBlank::parse(preset).unwrap();
        cx.update(|window, cx| {
            apply(&config, window, cx);
            Theme::global(cx).font_family.clone()
        })
    };
    assert_eq!(ui_font(cx, "Fonty Dark").as_ref(), "Fonty Sans");
    assert_ne!(ui_font(cx, "zz Dark").as_ref(), "Fonty Sans");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// 当てたテーマのファイルに書かれた列の色を使い、書かれていないテーマに替えたら組み込みの色に戻る。
/// 設定の `csv_palette` はテーマの色より優先する
#[gpui_kit::test]
fn csv_columns_follow_the_applied_theme(cx: &mut gpui_kit::TestAppContext) {
    use crate::highlight::ColumnColors;
    let cx = bundled_only(cx);
    cx.update(|_, cx| {
        let theme = r##"{
                "name": "Columns",
                "themes": [{
                    "name": "Columns Dark",
                    "mode": "dark",
                    // gpui-component は `highlight` に `syntax` がないと読めない
                    "highlight": { "csv.columns": ["#112233", "#445566"], "syntax": {} },
                }],
            }"##;
        register(theme, cx).unwrap();
    });
    // `preset` のテーマを `configure` した設定で当て、テーマに書かれた列の色と、使う列の色を返す
    let columns_with =
        |cx: &mut gpui_kit::VisualTestContext, preset: &str, configure: &dyn Fn(&mut AppConfig)| {
            let mut config = AppConfig::default();
            config.theme.preset = zz_core::config::NonBlank::parse(preset).unwrap();
            configure(&mut config);
            cx.update(|window, cx| {
                apply(&config, window, cx);
                assert_eq!(current(cx).as_ref(), preset);
                let themed = csv_columns(cx).map(|colors| rgb_of(&colors));
                // 使う色は、本文の地の上で読める濃さに直したもの（`crate::highlight` の `readable`）
                let body = crate::highlight::editor_background(cx);
                (themed, ColumnColors::current(&config, cx), body)
            })
        };
    let theme_colors = vec![hex("#112233"), hex("#445566")];
    let (themed, chosen, body) = columns_with(cx, "Columns Dark", &|_| {});
    assert_eq!(themed.as_ref(), Some(&theme_colors));
    let readable =
        ColumnColors::from(&zz_core::config::Palette::new(theme_colors.clone()).unwrap())
            .readable_on(body);
    assert_eq!(chosen, readable);
    // テーマの色は淡い地の上で読めるまで濃く（明るく）なっている
    assert_ne!(rgb_of(&chosen.colors()), theme_colors);
    // 設定の色が優先する
    let palette = zz_core::config::Palette::new(vec![hex("#778899")]).unwrap();
    let (themed, chosen, body) = columns_with(cx, "Columns Dark", &|config| {
        config.theme.csv_palette = Some(palette.clone());
    });
    assert_eq!(themed, Some(theme_colors));
    assert_eq!(chosen, ColumnColors::from(&palette).readable_on(body));
    // 列の色を書いていない同梱のテーマ（同じ暗い配色）に替えると、組み込みの色
    let (themed, chosen, body) = columns_with(cx, "One Dark", &|_| {});
    assert_eq!(
        (themed, chosen),
        (None, ColumnColors::built_in(true).readable_on(body))
    );
    // zz Light は組み込みの明るい配色の色を書いている
    let (themed, chosen, body) = columns_with(cx, "zz Light", &|_| {});
    let built_in = rgb_of(&ColumnColors::built_in(false).colors());
    assert_eq!(themed.as_ref(), Some(&built_in));
    assert_eq!(chosen, ColumnColors::built_in(false).readable_on(body));
}

/// 設定の字の太さと文字の描き方を当てる。設定を読み直して変えたときも同じ道（[`apply`]）で当たる。
/// 本文の外で本文の字を描くフォント（[`mono_font`]）は、テーマの等幅フォントに設定の太さを付けたもの
#[gpui_kit::test]
fn applies_font_weight_and_text_rendering(cx: &mut gpui_kit::TestAppContext) {
    use zz_core::config::FontWeight as Weight;
    let cx = bundled_only(cx);
    let applied = |cx: &mut gpui_kit::VisualTestContext, config: &AppConfig| {
        cx.update(|window, cx| {
            apply(config, window, cx);
            let font = mono_font(cx);
            assert_eq!(font.family, Theme::global(cx).mono_font_family);
            assert_eq!(font.weight, mono_font_weight(cx));
            (font.weight, cx.text_rendering_mode())
        })
    };
    let mut config = AppConfig::default();
    assert_eq!(
        applied(cx, &config),
        (FontWeight::NORMAL, TextRenderingMode::PlatformDefault)
    );
    config.editor.font_weight = Weight::new(500).unwrap();
    config.window.text_rendering = TextRendering::Grayscale;
    assert_eq!(
        applied(cx, &config),
        (FontWeight(500.), TextRenderingMode::Grayscale)
    );
    config.window.text_rendering = TextRendering::Subpixel;
    assert_eq!(
        applied(cx, &config),
        (FontWeight(500.), TextRenderingMode::Subpixel)
    );
    assert_eq!(
        applied(cx, &AppConfig::default()),
        (FontWeight::NORMAL, TextRenderingMode::PlatformDefault)
    );
}

/// 表の見出しの太さは本文の太さ + 200（下限 600、上限 900）。本文を太くしても、見出しが本文より細くならない
#[gpui_kit::test]
fn the_heading_stays_bolder_than_the_body(cx: &mut gpui_kit::TestAppContext) {
    use zz_core::config::FontWeight as Weight;
    let cx = bundled_only(cx);
    let heading = |cx: &mut gpui_kit::VisualTestContext, weight: i64| {
        let mut config = AppConfig::default();
        config.editor.font_weight = Weight::new(weight).unwrap();
        cx.update(|window, cx| {
            apply(&config, window, cx);
            mono_heading_weight(cx)
        })
    };
    assert_eq!(heading(cx, 400), FontWeight::SEMIBOLD);
    assert_eq!(heading(cx, 700), FontWeight::BLACK);
    assert_eq!(heading(cx, 800), FontWeight::BLACK);
    // 本文を細くしても見出しは 600 より細くしない（Regular と Bold しかないフォントで Regular にならない）
    assert_eq!(heading(cx, 100), FontWeight::SEMIBOLD);
    assert_eq!(heading(cx, 300), FontWeight::SEMIBOLD);
    assert_eq!(heading(cx, 500), FontWeight::BOLD);
    assert_eq!(heading_weight(FontWeight(900.)), FontWeight::BLACK);
}

/// 本文のフォントにない字を借りるフォントは、本文の外で本文の字を描くフォント（[`mono_font`]）にも、
/// 等幅フォントで字を書く要素（[`MonoFallbacks`]）にも付く。`None`（ほかの OS で借り先を書いていない）なら付けない
/// （要素は外の要素のものを引き継ぐ）
#[gpui_kit::test]
fn mono_fallbacks_reach_fonts_and_elements(cx: &mut gpui_kit::TestAppContext) {
    let cx = bundled_only(cx);
    cx.update(|_, cx| {
        let fallbacks = FontFallbacks::from_fonts(vec!["PlemolJP Console NF".to_string()]);
        cx.set_global(MonoFontExtras {
            weight: FontWeight::NORMAL,
            fallbacks: Some(fallbacks.clone()),
        });
        assert_eq!(mono_font(cx).fallbacks, Some(fallbacks.clone()));
        let mut element = gpui_kit::div().mono_fallbacks(cx);
        assert_eq!(element.text_style().font_fallbacks, Some(fallbacks));

        cx.set_global(MonoFontExtras {
            weight: FontWeight::NORMAL,
            fallbacks: None,
        });
        assert_eq!(mono_font(cx).fallbacks, None);
        let mut element = gpui_kit::div().mono_fallbacks(cx);
        assert_eq!(element.text_style().font_fallbacks, None);
    });
}

/// 設定の `font_family` で本文のフォントのあとに書いたもののうち、入っているものが、書いた順に本文のフォントにない字を
/// 借りる先（[`MonoFontExtras`]）に届く（[`apply`] の道を通して確かめる）。あとに何も書いていなければ、Linux では
/// 空の一覧（OS の借り先はここでは入っていないので除かれる）、ほかの OS では `None`（OS に任せる）
#[gpui_kit::test]
fn the_fonts_written_after_the_body_font_are_mono_fallbacks(cx: &mut gpui_kit::TestAppContext) {
    static INSTALLED: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| {
        ["Body Mono", "Kana Mono", "Hangul Mono"]
            .map(String::from)
            .to_vec()
    });
    let cx = bundled_only(cx);
    cx.update(|_, cx| cx.set_global(TestInstalledFonts(&INSTALLED)));
    let applied = |cx: &mut gpui_kit::VisualTestContext, families: Option<&str>| {
        let mut config = AppConfig::default();
        config.editor.font_family = families.and_then(FontFamilies::parse);
        cx.update(|window, cx| {
            apply(&config, window, cx);
            let font = mono_font(cx);
            (font.family, font.fallbacks)
        })
    };
    let fallbacks = |names: &[&str]| {
        Some(FontFallbacks::from_fonts(
            names.iter().copied().map(String::from).collect(),
        ))
    };
    let (family, written) = applied(
        cx,
        Some("'No Such Mono', Body Mono, No Such Kana, kana mono, Hangul Mono"),
    );
    assert_eq!(family.as_ref(), "Body Mono");
    assert_eq!(written, fallbacks(&["Kana Mono", "Hangul Mono"]));
    let none_written = if cfg!(target_os = "linux") {
        fallbacks(&[])
    } else {
        None
    };
    let (family, only_body) = applied(cx, Some("Body Mono"));
    assert_eq!(family.as_ref(), "Body Mono");
    assert_eq!(only_body, none_written);
    assert_eq!(applied(cx, None).1, none_written);
}

/// UI の借り先は根元の要素に当たる。中の等幅の要素は、本文の借り先（空の一覧も）で当て直す
#[gpui_kit::test]
fn ui_fallbacks_reach_elements_and_mono_replaces_them(cx: &mut gpui_kit::TestAppContext) {
    let cx = bundled_only(cx);
    cx.update(|_, cx| {
        let ui = FontFallbacks::from_fonts(vec!["BIZ UDPGothic".to_string()]);
        cx.set_global(UiFontFallbacks(Some(ui.clone())));
        let mut element = gpui_kit::div().ui_fallbacks(cx);
        assert_eq!(element.text_style().font_fallbacks, Some(ui));

        let none = FontFallbacks::from_fonts(Vec::new());
        cx.set_global(MonoFontExtras {
            weight: FontWeight::NORMAL,
            fallbacks: Some(none.clone()),
        });
        let mut element = gpui_kit::div().ui_fallbacks(cx).mono_fallbacks(cx);
        assert_eq!(element.text_style().font_fallbacks, Some(none));

        cx.set_global(UiFontFallbacks(None));
        let mut element = gpui_kit::div().ui_fallbacks(cx);
        assert_eq!(element.text_style().font_fallbacks, None);
    });
}

#[test]
fn theme_files_are_json_or_jsonc() {
    assert!(is_theme_file(Path::new("/t/zz.jsonc")));
    assert!(is_theme_file(Path::new("/t/One.JSON")));
    assert!(!is_theme_file(Path::new("/t/notes.txt")));
    assert!(!is_theme_file(Path::new("/t/json")));
}

/// fontconfig が選んだフォント（ファイルと番号）を GPUI が呼ぶ名前にする所（[`FaceNames`]）。
/// 機械に入っているフォントに頼らないよう、名前の表（`name`）だけのフォントをテストの中で作って読ませる
#[cfg(target_os = "linux")]
mod face_names {
    use super::*;

    /// 名前の表に書く 1 つの名前（Windows・Unicode の書き方）
    struct Name {
        /// 何の名前か（1 は家族の名前、6 は PostScript の名前、16 は書体の家族の名前）
        id: u16,
        /// 言語（0x0409 は英語（米国）、0x0411 は日本語）
        language: u16,
        text: &'static str,
    }

    const ENGLISH: u16 = 0x0409;
    const JAPANESE: u16 = 0x0411;

    fn family(language: u16, text: &'static str) -> Name {
        Name {
            id: 1,
            language,
            text,
        }
    }

    fn postscript(text: &'static str) -> Name {
        Name {
            id: 6,
            language: ENGLISH,
            text,
        }
    }

    /// 名前の表（format 0）
    fn name_table(names: &[Name]) -> Vec<u8> {
        let strings: Vec<Vec<u8>> = names
            .iter()
            .map(|name| {
                name.text
                    .encode_utf16()
                    .flat_map(u16::to_be_bytes)
                    .collect()
            })
            .collect();
        let count = u16::try_from(names.len()).unwrap();
        let mut table = Vec::new();
        table.extend(0u16.to_be_bytes());
        table.extend(count.to_be_bytes());
        table.extend((6 + 12 * count).to_be_bytes());
        let mut offset = 0u16;
        for (name, string) in names.iter().zip(&strings) {
            let length = u16::try_from(string.len()).unwrap();
            for field in [3, 1, name.language, name.id, length, offset] {
                table.extend(u16::to_be_bytes(field));
            }
            offset += length;
        }
        table.extend(strings.concat());
        table
    }

    /// 名前の表だけを持つ字体の、表の目次（`table_at` は名前の表を置くファイルの中の位置）
    fn directory(table_at: u32, table_length: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend(0x0001_0000u32.to_be_bytes());
        for field in [1u16, 16, 0, 0] {
            bytes.extend(field.to_be_bytes());
        }
        bytes.extend(*b"name");
        bytes.extend(0u32.to_be_bytes());
        bytes.extend(table_at.to_be_bytes());
        bytes.extend(table_length.to_be_bytes());
        bytes
    }

    /// 目次の長さ（頭の 12 バイトと、表 1 つの 16 バイト）
    const DIRECTORY: u32 = 28;

    /// 字体が 1 つのフォントファイル
    fn single(names: &[Name]) -> Vec<u8> {
        let table = name_table(names);
        let mut bytes = directory(DIRECTORY, u32::try_from(table.len()).unwrap());
        bytes.extend(table);
        bytes
    }

    /// 字体が `faces.len()` 個のフォントファイル（TrueType Collection）
    fn collection(faces: &[&[Name]]) -> Vec<u8> {
        let count = u32::try_from(faces.len()).unwrap();
        let header = 12 + 4 * count;
        let tables: Vec<Vec<u8>> = faces.iter().map(|names| name_table(names)).collect();
        let mut bytes = Vec::new();
        bytes.extend(*b"ttcf");
        bytes.extend(0x0001_0000u32.to_be_bytes());
        bytes.extend(count.to_be_bytes());
        for index in 0..count {
            bytes.extend((header + DIRECTORY * index).to_be_bytes());
        }
        let mut table_at = header + DIRECTORY * count;
        for table in &tables {
            let length = u32::try_from(table.len()).unwrap();
            bytes.extend(directory(table_at, length));
            table_at += length;
        }
        bytes.extend(tables.concat());
        bytes
    }

    /// テストごとのフォルダに `bytes` を書いたファイル
    fn font_file(test: &str, file: &str, bytes: &[u8]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("zz-face-names-{test}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(file);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    fn face_names() -> FaceNames {
        FaceNames(fontdb::Database::new())
    }

    /// fontconfig の答えの名前は書かれた順の最初のもの（日本語）でも、GPUI は英語（米国）の名前で並べるので、
    /// その名前にする
    #[test]
    fn the_name_is_the_english_one_gpui_lists_even_when_written_second() {
        let path = font_file(
            "english",
            "mincho.ttf",
            &single(&[
                family(JAPANESE, "テスト明朝"),
                family(ENGLISH, "Test Mincho"),
                postscript("TestMincho"),
            ]),
        );
        assert_eq!(
            face_names().name_in(&path, 0).as_deref(),
            Some("Test Mincho")
        );
    }

    /// 書体の家族の名前（太さを含まない名前）があれば、GPUI と同じくそれにする（家族の名前は太さを含むことがある）
    #[test]
    fn the_typographic_family_wins_over_the_family_with_the_weight() {
        let path = font_file(
            "typographic",
            "sans-bold.ttf",
            &single(&[
                family(ENGLISH, "Test Sans Bold"),
                Name {
                    id: 16,
                    language: ENGLISH,
                    text: "Test Sans",
                },
                postscript("TestSans-Bold"),
            ]),
        );
        assert_eq!(face_names().name_in(&path, 0).as_deref(), Some("Test Sans"));
    }

    /// 言語ごとに字体を分けて 1 つのファイルに入れたフォントでは、fontconfig が選んだ番号の字体の名前にする
    /// （同じファイルの別の言語の字体に置き換わらない）。可変フォントの名前付きの字体（上の 16 ビット）も同じ
    #[test]
    fn the_chosen_face_of_a_collection_keeps_its_own_name() {
        let path = font_file(
            "collection",
            "cjk.ttc",
            &collection(&[
                &[family(ENGLISH, "Test CJK JP"), postscript("TestCJKJP")],
                &[family(ENGLISH, "Test CJK KR"), postscript("TestCJKKR")],
            ]),
        );
        let mut names = face_names();
        assert_eq!(names.name_in(&path, 1).as_deref(), Some("Test CJK KR"));
        assert_eq!(names.name_in(&path, 0).as_deref(), Some("Test CJK JP"));
        assert_eq!(
            names.name_in(&path, (3 << 16) | 1).as_deref(),
            Some("Test CJK KR")
        );
    }

    /// 言語ごとに何度も引き直しても、前に読んだ別のファイルの名前に置き換わらない（同じファイルは 1 度だけ読む）
    #[test]
    fn asking_again_keeps_each_file_to_its_own_name() {
        let jp = font_file(
            "again",
            "jp.ttf",
            &single(&[family(ENGLISH, "Test JP"), postscript("TestJP")]),
        );
        let kr = font_file(
            "again",
            "kr.ttf",
            &single(&[family(ENGLISH, "Test KR"), postscript("TestKR")]),
        );
        let mut names = face_names();
        for _ in 0..2 {
            assert_eq!(names.name_in(&jp, 0).as_deref(), Some("Test JP"));
            assert_eq!(names.name_in(&kr, 0).as_deref(), Some("Test KR"));
        }
        assert_eq!(names.0.len(), 2, "同じファイルを読み直している");
    }

    /// 選んだ字体が読めないなら、同じファイルのほかの字体の名前で代えず `None`（借りるフォントから外れるだけ）
    #[test]
    fn a_face_that_cannot_be_read_has_no_name() {
        let path = font_file(
            "unreadable",
            "broken.ttc",
            &collection(&[
                &[family(ENGLISH, "Test Good"), postscript("TestGood")],
                // 名前のない字体（fontdb は読まない）
                &[],
            ]),
        );
        let mut names = face_names();
        assert_eq!(names.name_in(&path, 1), None);
        assert_eq!(names.name_in(&path, 2), None);
        assert_eq!(names.name_in(&path, 0).as_deref(), Some("Test Good"));
        assert_eq!(names.name_in(&path.with_file_name("missing.ttf"), 0), None);
    }

    /// この機械の fontconfig に尋ねた答え（等幅・UI 向きと、言語ごとのもの）は、どれも GPUI が知っている名前
    /// （GPUI と同じ fontdb で OS のフォントを読んだときの、字体の最初の名前）になっている。知らない名前に
    /// 化けると、借りるフォントから黙って外れる。フォントがない・fontconfig を使えない機械では答えがなく、何も確かめない
    #[test]
    fn every_answer_of_fontconfig_is_a_name_gpui_knows() {
        let fonts = ask_fontconfig();
        let mut system = fontdb::Database::new();
        system.load_system_fonts();
        let known: std::collections::HashSet<String> = system
            .faces()
            .filter_map(|face| face.families.first().map(|(name, _)| name.clone()))
            .collect();
        let answers = [
            ("monospace", &fonts.monospace),
            ("sans-serif", &fonts.sans_serif),
        ]
        .into_iter()
        .chain(fonts.mono_by_lang.iter().map(|(lang, name)| (*lang, name)))
        .chain(fonts.sans_by_lang.iter().map(|(lang, name)| (*lang, name)));
        for (asked, name) in answers {
            if let Some(name) = name {
                assert!(
                    known.contains(name),
                    "{asked} の答え {name} を GPUI は知らない"
                );
            }
        }
    }
}
