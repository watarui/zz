//! キーを読む関数のテスト: 打ったキーの列と、読んだ結果の例（1 つの例が 1 つのテスト）と、法則。

use proptest::prelude::*;

use super::*;
use crate::command::CommandId;
use crate::key::Millis;
use crate::next::command::{
    BlockEdge, BlockReach, CharFind, CharFindStop, CommandLineKind, MarkJump, ObjectKind, PageSize,
    Pair, Replay, Scroll, SelectionEnd, SwapEnds, WordKind,
};
use crate::next::keymap::{Leader, LeaderCommand, VIM};
use crate::pattern::Direction;

/// テストの割り当て: 既定の表と、Space の `<Leader>`（`f` でファイルを開く）
pub(in crate::next) fn keymap() -> Keymap {
    Keymap {
        bindings: VIM,
        leader: Leader {
            key: Some(VimKey::Char(' ')),
            commands: vec![LeaderCommand {
                key: 'f',
                command: CommandId::GoToFile,
                label: "Go to File",
            }],
        },
    }
}

/// Vim の書き方のキーの列（`d<Esc>` `<C-r>` `<D-s>` `<S-Left>`）を、打つキーにする。名前のない `<` は文字
pub(in crate::next) fn inputs(keys: &str) -> Vec<KeyInput> {
    let mut inputs = Vec::new();
    let mut rest = keys;
    while let Some(ch) = rest.chars().next() {
        let named = rest
            .strip_prefix('<')
            .and_then(|tail| tail.split_once('>'))
            .and_then(|(name, tail)| Some((named_key(name)?, tail)));
        let (input, tail) =
            named.unwrap_or((press(Key::Char(ch), Modifier::None), &rest[ch.len_utf8()..]));
        inputs.push(input);
        rest = tail;
    }
    inputs
}

pub(in crate::next) fn press(key: Key, modifier: Modifier) -> KeyInput {
    KeyInput {
        key,
        modifier,
        at: Millis(0),
    }
}

fn named_key(name: &str) -> Option<KeyInput> {
    let (modifier, name) = match name.split_once('-') {
        Some(("C", name)) => (Modifier::Control, name),
        Some(("D", name)) => (Modifier::Primary, name),
        Some(("S", name)) => (Modifier::Shift, name),
        _ => (Modifier::None, name),
    };
    let key = match name {
        "Esc" => Key::Escape,
        "CR" => Key::Enter,
        "Tab" => Key::Tab,
        "BS" => Key::Backspace,
        "Del" => Key::Delete,
        "Left" => Key::Left,
        "Right" => Key::Right,
        "Up" => Key::Up,
        "Down" => Key::Down,
        "Home" => Key::Home,
        "End" => Key::End,
        "PageUp" => Key::PageUp,
        "PageDown" => Key::PageDown,
        "Space" => Key::Char(' '),
        _ if modifier != Modifier::None && name.chars().count() == 1 => {
            Key::Char(name.chars().next()?)
        }
        _ => return None,
    };
    Some(press(key, modifier))
}

/// 打ちかけのない所から `keys` を順に読む。打ち終えたあとにキーが残っていたら失敗にする
pub(in crate::next) fn run(context: &Context, keys: &str) -> Parsed {
    let mut parsed = Parsed::Incomplete(Pending::default());
    for input in inputs(keys) {
        assert!(
            matches!(parsed, Parsed::Incomplete(_)),
            "{keys}: 打ち終えたあとにキーが残る（{parsed:?}）"
        );
        if let Parsed::Incomplete(pending) = parsed {
            parsed = parse(context, pending, input);
        }
    }
    parsed
}

fn in_mode(mode: CommandMode, recording: Recording, keys: &str) -> Parsed {
    let keymap = keymap();
    let context = Context {
        keymap: &keymap,
        mode,
        recording,
    };
    run(&context, keys)
}

fn normal(keys: &str) -> Parsed {
    in_mode(CommandMode::Normal, Recording::Stopped, keys)
}

fn visual(kind: VisualKind, keys: &str) -> Parsed {
    in_mode(CommandMode::Visual(kind), Recording::Stopped, keys)
}

fn done(kind: CommandKind) -> Parsed {
    counted(None, kind)
}

fn counted(count: Option<usize>, kind: CommandKind) -> Parsed {
    Parsed::Complete(Command {
        count: count.and_then(Count::new),
        register: None,
        kind,
    })
}

fn operate(operator: Operator, target: Target) -> CommandKind {
    CommandKind::Operate(Operation {
        operator,
        target,
        forced: None,
    })
}

const fn word() -> Motion {
    Motion::WordForward(WordKind::Word)
}

/// 打ちかけのキーの見せ方
fn typed(keys: &str) -> String {
    match normal(keys) {
        Parsed::Incomplete(pending) => pending.typed(),
        parsed => format!("{parsed:?}"),
    }
}

#[test]
fn counts_before_and_after_an_operator_multiply() {
    assert_eq!(
        normal("3d2w"),
        counted(Some(6), operate(Operator::Delete, Target::Motion(word())))
    );
}

#[test]
fn a_count_before_a_register_multiplies_with_the_one_after() {
    assert_eq!(
        normal("2\"a3yy"),
        Parsed::Complete(Command {
            count: Count::new(6),
            register: Some(RegisterName::Named('a')),
            kind: operate(Operator::Yank, Target::Lines),
        })
    );
}

#[test]
fn a_name_vim_does_not_know_after_a_quote_is_refused() {
    assert_eq!(normal("\"!"), Parsed::Refused);
}

#[test]
fn a_text_object_after_an_operator_is_the_range() {
    let object = TextObject {
        kind: ObjectKind::Bracket(Pair::Paren),
        scope: Scope::Inner,
    };
    assert_eq!(
        normal("ci("),
        done(operate(Operator::Change, Target::Object(object)))
    );
}

#[test]
fn a_text_object_in_visual_selects_it() {
    let object = TextObject {
        kind: ObjectKind::Word(WordKind::Word),
        scope: Scope::Around,
    };
    assert_eq!(
        visual(VisualKind::Char, "aw"),
        done(CommandKind::SelectObject(object))
    );
}

#[test]
fn v_after_an_operator_forces_the_shape_of_the_range() {
    assert_eq!(
        normal("dvj"),
        done(CommandKind::Operate(Operation {
            operator: Operator::Delete,
            target: Target::Motion(Motion::Down),
            forced: Some(VisualKind::Char),
        }))
    );
}

#[test]
fn x_deletes_the_character_under_the_cursor() {
    assert_eq!(
        normal("x"),
        done(operate(Operator::Delete, Target::Motion(Motion::Right)))
    );
}

#[test]
fn x_in_visual_deletes_the_selection() {
    assert_eq!(
        visual(VisualKind::Line, "x"),
        done(operate(Operator::Delete, Target::Selection))
    );
}

#[test]
fn the_second_key_of_a_g_operator_works_on_lines() {
    assert_eq!(
        normal("gUU"),
        done(operate(Operator::Uppercase, Target::Lines))
    );
}

#[test]
fn a_g_operator_typed_twice_works_on_lines() {
    assert_eq!(
        normal("gUgU"),
        done(operate(Operator::Uppercase, Target::Lines))
    );
}

#[test]
fn gcc_comments_the_lines() {
    assert_eq!(
        normal("gcc"),
        done(operate(Operator::Comment, Target::Lines))
    );
}

#[test]
fn gc_after_an_operator_is_the_comment_lines() {
    assert_eq!(
        normal("dgc"),
        done(operate(Operator::Delete, Target::Comments))
    );
}

#[test]
fn c_after_gc_and_a_forced_shape_is_another_operator() {
    assert_eq!(normal("gcVc"), Parsed::Refused);
}

#[test]
fn a_search_after_an_operator_opens_the_command_line_for_it() {
    let pending = PendingOperator {
        operator: Operator::Delete,
        forced: None,
    };
    assert_eq!(
        normal("d/"),
        done(CommandKind::CommandLine(
            CommandLineKind::SearchForward,
            Some(pending)
        ))
    );
}

#[test]
fn a_count_goes_with_the_motion() {
    assert_eq!(
        normal("5G"),
        counted(Some(5), CommandKind::Move(Motion::LastLine))
    );
}

#[test]
fn zero_without_a_count_is_the_line_start() {
    assert_eq!(normal("0"), done(CommandKind::Move(Motion::LineStart)));
}

#[test]
fn zero_after_a_digit_is_part_of_the_count() {
    assert_eq!(
        normal("10G"),
        counted(Some(10), CommandKind::Move(Motion::LastLine))
    );
}

#[test]
fn q_waits_for_the_register_to_record_into() {
    assert!(matches!(normal("q"), Parsed::Incomplete(_)));
    assert_eq!(
        normal("qA"),
        done(CommandKind::Record(RegisterName::Append('a')))
    );
}

#[test]
fn q_while_recording_stops_the_recording() {
    assert_eq!(
        in_mode(CommandMode::Normal, Recording::Running, "q"),
        done(CommandKind::StopRecording)
    );
}

#[test]
fn a_macro_is_recorded_only_into_a_letter() {
    assert_eq!(normal("q1"), Parsed::Refused);
}

#[test]
fn macros_are_played_by_name_again_or_as_the_last_ex_command() {
    assert_eq!(
        normal("3@a"),
        counted(Some(3), CommandKind::Play(Replay::Macro('a')))
    );
    assert_eq!(normal("@@"), done(CommandKind::Play(Replay::Last)));
    assert_eq!(normal("@:"), done(CommandKind::Play(Replay::Ex)));
}

#[test]
fn uppercase_d_in_a_block_deletes_to_the_line_end() {
    assert_eq!(
        visual(VisualKind::Block, "D"),
        done(operate(
            Operator::Delete,
            Target::SelectedLines(BlockReach::ToLineEnd)
        ))
    );
}

#[test]
fn i_in_a_block_inserts_on_every_line() {
    assert_eq!(
        visual(VisualKind::Block, "I"),
        done(CommandKind::BlockInsert(BlockEdge::Left))
    );
}

#[test]
fn i_in_a_characterwise_selection_is_refused() {
    assert_eq!(visual(VisualKind::Char, "I"), Parsed::Refused);
}

#[test]
fn uppercase_o_swaps_the_corners_of_a_block_on_the_same_line() {
    assert_eq!(
        visual(VisualKind::Block, "O"),
        done(CommandKind::SwapEnds(SwapEnds::SameLine))
    );
    assert_eq!(
        visual(VisualKind::Line, "O"),
        done(CommandKind::SwapEnds(SwapEnds::Opposite))
    );
}

#[test]
fn the_leader_runs_an_app_command_without_the_count() {
    assert_eq!(
        normal("3<Space>f"),
        done(CommandKind::App(CommandId::GoToFile))
    );
}

#[test]
fn the_leader_key_after_an_operator_is_its_motion() {
    assert_eq!(
        normal("d<Space>"),
        done(operate(Operator::Delete, Target::Motion(Motion::Right)))
    );
}

#[test]
fn escape_drops_what_was_typed() {
    assert_eq!(normal("d<Esc>"), Parsed::Escaped);
    assert_eq!(normal("2<C-c>"), Parsed::Escaped);
    assert_eq!(visual(VisualKind::Char, "<C-[>"), Parsed::Escaped);
}

#[test]
fn escape_while_waiting_for_a_character_keeps_visual() {
    assert_eq!(normal("f<Esc>"), Parsed::Cancelled);
    assert_eq!(visual(VisualKind::Char, "i<Esc>"), Parsed::Cancelled);
}

#[test]
fn removed_keys_are_refused() {
    assert_eq!(normal("U"), Parsed::Refused);
    assert_eq!(normal("gq"), Parsed::Refused);
    assert_eq!(normal("dis"), Parsed::Refused);
    assert_eq!(normal("("), Parsed::Refused);
}

#[test]
fn ctrl_r_after_an_operator_redoes() {
    assert_eq!(normal("d<C-r>"), done(CommandKind::Redo));
}

#[test]
fn arrows_backspace_and_enter_are_motions() {
    assert_eq!(normal("<Left>"), done(CommandKind::Move(Motion::Left)));
    assert_eq!(normal("<BS>"), done(CommandKind::Move(Motion::Left)));
    assert_eq!(
        normal("<CR>"),
        done(CommandKind::Move(Motion::LineFirstNonBlank(
            Direction::Forward
        )))
    );
    assert_eq!(
        normal("g<Down>"),
        done(CommandKind::Move(Motion::ScreenRow(Direction::Forward)))
    );
}

#[test]
fn page_down_scrolls_a_screen() {
    assert_eq!(
        normal("<PageDown>"),
        done(CommandKind::Scroll(Scroll::Page {
            size: PageSize::Full,
            direction: Direction::Forward,
        }))
    );
}

#[test]
fn ctrl_keys_that_name_other_keys_work_as_those_keys() {
    assert_eq!(normal("<C-n>"), done(CommandKind::Move(Motion::Down)));
    assert_eq!(normal("<C-p>"), done(CommandKind::Move(Motion::Up)));
    assert_eq!(normal("g<C-n>"), Parsed::Passed);
}

#[test]
fn a_ctrl_key_after_a_lead_is_read_with_the_lead() {
    assert_eq!(normal("g<C-d>"), Parsed::Refused);
    assert_eq!(
        visual(VisualKind::Line, "g<C-a>"),
        done(CommandKind::Increment(crate::next::command::Increment {
            sign: crate::next::command::Sign::Add,
            sequence: crate::next::command::Sequence::Growing,
        }))
    );
}

#[test]
fn r_then_enter_replaces_with_a_line_break() {
    assert_eq!(normal("r<CR>"), done(CommandKind::ReplaceChar('\n')));
    assert_eq!(normal("r<C-j>"), done(CommandKind::ReplaceChar('\n')));
    assert_eq!(normal("r<Tab>"), done(CommandKind::ReplaceChar('\t')));
}

#[test]
fn keys_vim_does_not_use_pass_through() {
    assert_eq!(normal("<D-s>"), Parsed::Passed);
    assert_eq!(normal("d<C-s>"), Parsed::Passed);
    assert_eq!(normal("<S-Left>"), Parsed::Passed);
    assert_eq!(normal("<Del>"), Parsed::Passed);
}

#[test]
fn tab_drops_what_was_typed() {
    assert_eq!(normal("d<Tab>"), Parsed::Cancelled);
}

#[test]
fn gn_after_an_operator_is_the_match() {
    assert_eq!(
        normal("dgn"),
        done(operate(Operator::Delete, Target::Match(Direction::Forward)))
    );
    assert_eq!(
        visual(VisualKind::Char, "gn"),
        done(CommandKind::SelectMatch(Direction::Forward))
    );
}

#[test]
fn dot_repeats_with_a_count_in_normal_only() {
    assert_eq!(normal("3."), counted(Some(3), CommandKind::Repeat));
    assert_eq!(visual(VisualKind::Char, "."), Parsed::Refused);
}

#[test]
fn u_undoes_in_normal_and_lowercases_in_visual() {
    assert_eq!(normal("u"), done(CommandKind::Undo));
    assert_eq!(
        visual(VisualKind::Char, "u"),
        done(operate(Operator::Lowercase, Target::Selection))
    );
}

#[test]
fn marks_are_set_and_jumped_to_by_name() {
    assert_eq!(
        normal("ma"),
        done(CommandKind::SetMark(MarkName::Letter('a')))
    );
    assert_eq!(normal("m<"), Parsed::Refused);
    assert_eq!(
        normal("d'<"),
        done(operate(
            Operator::Delete,
            Target::Motion(Motion::Mark {
                name: MarkName::LastSelection(SelectionEnd::Start),
                jump: MarkJump::Line,
            })
        ))
    );
}

#[test]
fn a_character_find_after_an_operator_is_the_range() {
    let find = CharFind {
        direction: Direction::Forward,
        stop: CharFindStop::On,
    };
    assert_eq!(
        normal("dfx"),
        done(operate(
            Operator::Delete,
            Target::Motion(Motion::FindChar { find, target: 'x' })
        ))
    );
}

#[test]
fn keys_after_scroll_and_close_leads_end_the_command() {
    assert_eq!(normal("zx"), Parsed::Refused);
    assert_eq!(normal("dzt"), Parsed::Refused);
    assert_eq!(visual(VisualKind::Char, "Z"), Parsed::Refused);
}

#[test]
fn what_was_typed_is_shown_in_order() {
    assert_eq!(typed("\"a2d3"), "2\"ad3");
    assert_eq!(typed("dv"), "dv");
    assert_eq!(typed("d<C-v>"), "d^V");
    assert_eq!(typed("gug"), "gug");
    assert_eq!(typed("<Space>"), "<Leader>");
    assert_eq!(typed("ci"), "ci");
}

/// どんなキー（文字・特別なキー・修飾キー）でも読めるキーの集まり
fn any_key() -> impl Strategy<Value = KeyInput> {
    let key = prop_oneof![
        proptest::char::range(' ', '~').prop_map(Key::Char),
        Just(Key::Escape),
        Just(Key::Enter),
        Just(Key::Backspace),
        Just(Key::Tab),
        Just(Key::Delete),
        Just(Key::Left),
        Just(Key::Up),
        Just(Key::PageDown),
    ];
    let modifier = prop_oneof![
        4 => Just(Modifier::None),
        1 => Just(Modifier::Control),
        1 => Just(Modifier::Shift),
        1 => Just(Modifier::Primary),
    ];
    (key, modifier).prop_map(|(key, modifier)| press(key, modifier))
}

fn any_mode() -> impl Strategy<Value = CommandMode> {
    prop_oneof![
        Just(CommandMode::Normal),
        Just(CommandMode::Visual(VisualKind::Char)),
        Just(CommandMode::Visual(VisualKind::Line)),
        Just(CommandMode::Visual(VisualKind::Block)),
    ]
}

proptest! {
    /// どんなキーの列でも止まらずに読め、打ちかけの見せ方は短いまま（回数は頭打ちで、レジスタは上書き）
    #[test]
    fn any_keys_are_read_and_what_was_typed_stays_short(
        mode in any_mode(),
        keys in proptest::collection::vec(any_key(), 0..60),
    ) {
        let keymap = keymap();
        let context = Context { keymap: &keymap, mode, recording: Recording::Stopped };
        let mut pending = Pending::default();
        for input in keys {
            match parse(&context, pending, input) {
                Parsed::Incomplete(next) => {
                    prop_assert!(next.typed().len() <= 32, "{}", next.typed());
                    pending = next;
                }
                Parsed::Passed => {}
                Parsed::Complete(_) | Parsed::Escaped | Parsed::Cancelled | Parsed::Refused => {
                    pending = Pending::default();
                }
            }
        }
    }
}
