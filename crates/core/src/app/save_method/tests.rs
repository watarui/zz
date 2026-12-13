use proptest::prelude::*;

use super::*;

/// ハードリンクが 1 つで、特殊ビットもフラグもない、ふつうのファイル（`rw-r--r--`）
const PLAIN: FileKind = FileKind::Regular {
    links: 1,
    mode: 0o100_644,
    flags: 0,
    write: WriteAccess::Allowed,
};

fn facts(file: FileKind) -> FileFacts {
    FileFacts {
        file,
        folder: FolderKind::Other,
    }
}

fn in_temporary_top(file: FileKind) -> FileFacts {
    FileFacts {
        file,
        folder: FolderKind::TemporaryTop,
    }
}

fn regular(links: u64, mode: u32, flags: u32) -> FileKind {
    FileKind::Regular {
        links,
        mode,
        flags,
        write: WriteAccess::Allowed,
    }
}

// どちらで書くか（条件ごとに 1 つ）

#[test]
fn a_new_file_is_renamed_into_place() {
    assert_eq!(choose(&facts(FileKind::Missing)), SaveMethod::Rename);
}

#[test]
fn a_dangling_link_is_written_in_place() {
    assert_eq!(
        choose(&facts(FileKind::DanglingLink)),
        SaveMethod::InPlace(InPlaceReason::DanglingLink)
    );
}

#[test]
fn a_file_that_is_not_regular_is_written_in_place() {
    assert_eq!(
        choose(&facts(FileKind::NotRegular)),
        SaveMethod::InPlace(InPlaceReason::NotRegular)
    );
}

#[test]
fn a_file_with_hard_links_is_written_in_place() {
    assert_eq!(
        choose(&facts(regular(2, 0o100_644, 0))),
        SaveMethod::InPlace(InPlaceReason::HardLinks)
    );
}

#[test]
fn a_setuid_file_is_written_in_place() {
    assert_eq!(
        choose(&facts(regular(1, 0o104_755, 0))),
        SaveMethod::InPlace(InPlaceReason::SpecialBits)
    );
}

#[test]
fn a_setgid_file_is_written_in_place() {
    assert_eq!(
        choose(&facts(regular(1, 0o102_755, 0))),
        SaveMethod::InPlace(InPlaceReason::SpecialBits)
    );
}

#[test]
fn a_sticky_file_is_written_in_place() {
    assert_eq!(
        choose(&facts(regular(1, 0o101_644, 0))),
        SaveMethod::InPlace(InPlaceReason::SpecialBits)
    );
}

#[test]
fn a_file_with_flags_is_written_in_place() {
    assert_eq!(
        choose(&facts(regular(1, 0o100_644, 0x8000))),
        SaveMethod::InPlace(InPlaceReason::FileFlags)
    );
}

#[test]
fn a_file_right_under_a_temporary_folder_is_written_in_place() {
    assert_eq!(
        choose(&in_temporary_top(PLAIN)),
        SaveMethod::InPlace(InPlaceReason::TemporaryFolder)
    );
}

#[test]
fn a_plain_file_is_renamed_into_place() {
    assert_eq!(choose(&facts(PLAIN)), SaveMethod::Rename);
}

/// 新しいファイルは、一時フォルダの直下でも名前を替える（開いたまま待つプログラムがない）
#[test]
fn a_new_file_right_under_a_temporary_folder_is_renamed_into_place() {
    assert_eq!(
        choose(&in_temporary_top(FileKind::Missing)),
        SaveMethod::Rename
    );
}

/// 条件は順に調べ、最初に当たったもので決める
#[test]
fn the_first_matching_condition_decides() {
    assert_eq!(
        choose(&in_temporary_top(regular(3, 0o104_755, 0x2))),
        SaveMethod::InPlace(InPlaceReason::HardLinks)
    );
    assert_eq!(
        choose(&in_temporary_top(regular(1, 0o104_755, 0x2))),
        SaveMethod::InPlace(InPlaceReason::SpecialBits)
    );
    assert_eq!(
        choose(&in_temporary_top(regular(1, 0o100_644, 0x2))),
        SaveMethod::InPlace(InPlaceReason::FileFlags)
    );
}

/// 書けないファイル（`r--r--r--` など）はその場で書く（名前を替えると書けてしまう。その場で書いて、今と同じく止める）
#[test]
fn a_file_that_cannot_be_written_is_written_in_place() {
    let read_only = FileKind::Regular {
        links: 1,
        mode: 0o100_444,
        flags: 0,
        write: WriteAccess::Denied,
    };
    assert_eq!(
        choose(&facts(read_only)),
        SaveMethod::InPlace(InPlaceReason::NotWritable)
    );
}

/// 書けないのは、ほかの条件より先に見る（どのわけでも、その場で書いたときのエラーで止まる）
#[test]
fn a_file_that_cannot_be_written_is_reported_before_other_conditions() {
    let read_only = FileKind::Regular {
        links: 2,
        mode: 0o104_444,
        flags: 0x2,
        write: WriteAccess::Denied,
    };
    assert_eq!(
        choose(&in_temporary_top(read_only)),
        SaveMethod::InPlace(InPlaceReason::NotWritable)
    );
}

/// 書く先を調べられなければ、その場で書く（今と同じ動き。失敗にしない）
#[test]
fn a_file_that_cannot_be_inspected_is_written_in_place() {
    assert_eq!(
        choose(&facts(FileKind::NotInspected)),
        SaveMethod::InPlace(InPlaceReason::NotInspected)
    );
}

/// 調べられないのは、一時フォルダの直下かより先に見る（フォルダを比べるには、ファイルを調べる必要がある）
#[test]
fn a_file_that_cannot_be_inspected_right_under_a_temporary_folder_is_written_in_place() {
    assert_eq!(
        choose(&in_temporary_top(FileKind::NotInspected)),
        SaveMethod::InPlace(InPlaceReason::NotInspected)
    );
}

/// その場で書くわけのログの名前は、どれも違い、小文字と `_` だけ
#[test]
fn in_place_reasons_have_distinct_log_names() {
    let reasons = [
        InPlaceReason::NotInspected,
        InPlaceReason::DanglingLink,
        InPlaceReason::NotWritable,
        InPlaceReason::NotRegular,
        InPlaceReason::HardLinks,
        InPlaceReason::SpecialBits,
        InPlaceReason::FileFlags,
        InPlaceReason::TemporaryFolder,
        InPlaceReason::TemporaryNotCreated,
        InPlaceReason::OwnerNotKept,
        InPlaceReason::PermissionsNotKept,
        InPlaceReason::AttributesNotKept,
        InPlaceReason::RenameFailed,
    ];
    let names: std::collections::BTreeSet<&str> =
        reasons.iter().map(|reason| reason.name()).collect();
    assert_eq!(names.len(), reasons.len());
    for name in names {
        assert!(
            !name.is_empty()
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte == b'_'),
            "{name}"
        );
    }
}

// 一時ファイルに持ち主とアクセス権が当たったか

const ORIGINAL: Ownership = Ownership {
    owner: 501,
    group: 20,
    mode: 0o100_640,
};

#[test]
fn a_temporary_with_the_same_owner_and_permissions_is_prepared() {
    assert_eq!(check_prepared(ORIGINAL, ORIGINAL), Ok(()));
}

#[test]
fn a_temporary_with_another_owner_is_not_prepared() {
    let prepared = Ownership {
        owner: 0,
        ..ORIGINAL
    };
    assert_eq!(
        check_prepared(ORIGINAL, prepared),
        Err(InPlaceReason::OwnerNotKept)
    );
}

#[test]
fn a_temporary_with_another_group_is_not_prepared() {
    let prepared = Ownership {
        group: 0,
        ..ORIGINAL
    };
    assert_eq!(
        check_prepared(ORIGINAL, prepared),
        Err(InPlaceReason::OwnerNotKept)
    );
}

#[test]
fn a_temporary_with_other_permissions_is_not_prepared() {
    let prepared = Ownership {
        mode: 0o100_600,
        ..ORIGINAL
    };
    assert_eq!(
        check_prepared(ORIGINAL, prepared),
        Err(InPlaceReason::PermissionsNotKept)
    );
}

/// 持ち主とアクセス権の両方が違えば、持ち主の違いを返す
#[test]
fn the_owner_is_checked_before_the_permissions() {
    let prepared = Ownership {
        owner: 0,
        group: 20,
        mode: 0o100_600,
    };
    assert_eq!(
        check_prepared(ORIGINAL, prepared),
        Err(InPlaceReason::OwnerNotKept)
    );
}

/// 比べるのはアクセス権の下位 9 ビットだけ（種類と特殊ビットは比べない）
#[test]
fn only_the_permission_bits_are_compared() {
    let prepared = Ownership {
        mode: 0o2640,
        ..ORIGINAL
    };
    assert_eq!(check_prepared(ORIGINAL, prepared), Ok(()));
}

// 失敗したあと（エラーの種類ごとに 1 つ）

const CREATE_IN_PLACE: AfterFailure = AfterFailure::InPlace(InPlaceReason::TemporaryNotCreated);
const RENAME_IN_PLACE: AfterFailure = AfterFailure::InPlace(InPlaceReason::RenameFailed);

#[test]
fn a_folder_without_permission_falls_back_to_writing_in_place() {
    assert_eq!(
        after_failure(FailedStep::CreateTemporary, ErrorKind::PermissionDenied),
        CREATE_IN_PLACE
    );
}

#[test]
fn a_read_only_file_system_falls_back_to_writing_in_place() {
    assert_eq!(
        after_failure(FailedStep::CreateTemporary, ErrorKind::ReadOnlyFilesystem),
        CREATE_IN_PLACE
    );
}

#[test]
fn an_invalid_temporary_name_falls_back_to_writing_in_place() {
    assert_eq!(
        after_failure(FailedStep::CreateTemporary, ErrorKind::InvalidFilename),
        CREATE_IN_PLACE
    );
}

#[test]
fn an_unsupported_temporary_falls_back_to_writing_in_place() {
    assert_eq!(
        after_failure(FailedStep::CreateTemporary, ErrorKind::Unsupported),
        CREATE_IN_PLACE
    );
}

#[test]
fn temporary_names_taken_after_the_retries_fall_back_to_writing_in_place() {
    assert_eq!(
        after_failure(FailedStep::CreateTemporary, ErrorKind::AlreadyExists),
        CREATE_IN_PLACE
    );
}

#[test]
fn a_missing_folder_fails_the_save() {
    assert_eq!(
        after_failure(FailedStep::CreateTemporary, ErrorKind::NotFound),
        AfterFailure::Fail
    );
}

#[test]
fn a_full_disk_while_creating_the_temporary_fails_the_save() {
    assert_eq!(
        after_failure(FailedStep::CreateTemporary, ErrorKind::StorageFull),
        AfterFailure::Fail
    );
}

/// 一時ファイルに書けないときは、どのエラーでもその場で書く保存に戻さない
#[test]
fn a_full_disk_while_writing_the_temporary_fails_the_save() {
    assert_eq!(
        after_failure(FailedStep::WriteTemporary, ErrorKind::StorageFull),
        AfterFailure::Fail
    );
}

#[test]
fn an_io_error_while_writing_the_temporary_fails_the_save() {
    assert_eq!(
        after_failure(FailedStep::WriteTemporary, ErrorKind::Other),
        AfterFailure::Fail
    );
}

#[test]
fn a_denied_permission_while_writing_the_temporary_fails_the_save() {
    assert_eq!(
        after_failure(FailedStep::WriteTemporary, ErrorKind::PermissionDenied),
        AfterFailure::Fail
    );
}

#[test]
fn a_denied_rename_falls_back_to_writing_in_place() {
    assert_eq!(
        after_failure(FailedStep::Rename, ErrorKind::PermissionDenied),
        RENAME_IN_PLACE
    );
}

#[test]
fn a_busy_rename_target_falls_back_to_writing_in_place() {
    assert_eq!(
        after_failure(FailedStep::Rename, ErrorKind::ResourceBusy),
        RENAME_IN_PLACE
    );
}

#[test]
fn a_rename_across_devices_falls_back_to_writing_in_place() {
    assert_eq!(
        after_failure(FailedStep::Rename, ErrorKind::CrossesDevices),
        RENAME_IN_PLACE
    );
}

#[test]
fn an_unsupported_rename_falls_back_to_writing_in_place() {
    assert_eq!(
        after_failure(FailedStep::Rename, ErrorKind::Unsupported),
        RENAME_IN_PLACE
    );
}

#[test]
fn an_io_error_while_renaming_fails_the_save() {
    assert_eq!(
        after_failure(FailedStep::Rename, ErrorKind::Other),
        AfterFailure::Fail
    );
}

/// 一時ファイルを作るときだけの戻し方（名前の重なり）は、名前を替えるときには当てない
#[test]
fn an_existing_name_while_renaming_fails_the_save() {
    assert_eq!(
        after_failure(FailedStep::Rename, ErrorKind::AlreadyExists),
        AfterFailure::Fail
    );
}

// 守る拡張属性（守る名前ごとに 1 つ）

#[test]
fn the_linux_acl_is_required() {
    assert_eq!(
        attribute_need(b"system.posix_acl_access"),
        AttributeNeed::Required
    );
}

#[test]
fn the_nfs_acl_is_required() {
    assert_eq!(attribute_need(b"system.nfs4_acl"), AttributeNeed::Required);
}

#[test]
fn the_selinux_context_is_required() {
    assert_eq!(attribute_need(b"security.selinux"), AttributeNeed::Required);
}

#[test]
fn the_finder_tags_are_required() {
    assert_eq!(
        attribute_need(b"com.apple.metadata:_kMDItemUserTags"),
        AttributeNeed::Required
    );
}

#[test]
fn the_finder_info_is_required() {
    assert_eq!(
        attribute_need(b"com.apple.FinderInfo"),
        AttributeNeed::Required
    );
}

#[test]
fn the_download_record_is_required() {
    assert_eq!(
        attribute_need(b"com.apple.quarantine"),
        AttributeNeed::Required
    );
}

#[test]
fn the_resource_fork_is_required() {
    assert_eq!(
        attribute_need(b"com.apple.ResourceFork"),
        AttributeNeed::Required
    );
}

#[test]
fn the_file_capabilities_are_best_effort() {
    assert_eq!(
        attribute_need(b"security.capability"),
        AttributeNeed::BestEffort
    );
}

#[test]
fn user_attributes_are_best_effort() {
    assert_eq!(
        attribute_need(b"user.xdg.origin.url"),
        AttributeNeed::BestEffort
    );
}

#[test]
fn attributes_only_the_os_can_set_are_best_effort() {
    assert_eq!(attribute_need(b"com.apple.macl"), AttributeNeed::BestEffort);
    assert_eq!(
        attribute_need(b"com.apple.provenance"),
        AttributeNeed::BestEffort
    );
}

/// 名前は全体で比べる（守る名前で始まる・守る名前の一部の名前は守らない）
#[test]
fn required_names_match_whole_names_only() {
    assert_eq!(
        attribute_need(b"com.apple.quarantine.extra"),
        AttributeNeed::BestEffort
    );
    assert_eq!(attribute_need(b"com.apple"), AttributeNeed::BestEffort);
    assert_eq!(
        attribute_need(b"system.posix_acl_default"),
        AttributeNeed::BestEffort
    );
}

// 一時ファイルの名前

fn os(name: &[u8]) -> &OsStr {
    OsStr::from_bytes(name)
}

const ID: TemporaryId = TemporaryId {
    process: 4242,
    serial: 7,
};

#[test]
fn a_temporary_name_carries_the_original_name_and_the_numbers() {
    assert_eq!(
        temporary_name(os(b"notes.md"), ID),
        OsString::from(".notes.md.zz-4242-7.tmp")
    );
}

#[test]
fn a_temporary_name_drops_the_original_name_past_255_bytes() {
    let fits = vec![b'a'; 255 - ".zz-4242-7.tmp".len() - 1];
    assert_eq!(temporary_name(os(&fits), ID).len(), 255);
    let longer = vec![b'a'; fits.len() + 1];
    assert_eq!(
        temporary_name(os(&longer), ID),
        OsString::from(".zz-4242-7.tmp")
    );
}

#[test]
fn a_temporary_name_reads_back_to_its_numbers() {
    assert_eq!(
        parse_temporary_name(os(b".notes.md.zz-4242-7.tmp")),
        Some(ID)
    );
    assert_eq!(parse_temporary_name(os(b".zz-4242-7.tmp")), Some(ID));
}

/// 元の名前に一時ファイルの形が入っていても、最後の番号を読む
#[test]
fn the_last_numbers_are_read() {
    assert_eq!(
        parse_temporary_name(os(b".a.zz-1-2.tmp.zz-4242-7.tmp")),
        Some(ID)
    );
    assert_eq!(parse_temporary_name(os(b".zz-1.zz-4242-7.tmp")), Some(ID));
}

#[test]
fn user_file_names_are_not_temporary_names() {
    for name in [
        &b"notes.md"[..],
        b".notes.md",
        b".notes.md.tmp",
        b"notes.md.zz-4242-7.tmp",
        b".notes.md.zz-4242-7.tmp.bak",
        b".notes.md.zz-4242.tmp",
        b".notes.md.zz-4242-7-1.tmp",
        b".notes.md.zz--7.tmp",
        b"..zz-4242-7.tmp",
        b".zz-4242-7",
    ] {
        assert_eq!(
            parse_temporary_name(os(name)),
            None,
            "{}",
            String::from_utf8_lossy(name)
        );
    }
}

/// 番号は `temporary_name` が書く形だけを読む（`+`・0 の頭・範囲の外は読まない）
#[test]
fn only_canonical_numbers_are_read() {
    for name in [
        &b".a.zz-+4242-7.tmp"[..],
        b".a.zz-04242-7.tmp",
        b".a.zz-4242-07.tmp",
        b".a.zz-4294967296-7.tmp",
        b".a.zz-4242- 7.tmp",
    ] {
        assert_eq!(
            parse_temporary_name(os(name)),
            None,
            "{}",
            String::from_utf8_lossy(name)
        );
    }
    assert_eq!(
        parse_temporary_name(os(b".a.zz-0-0.tmp")),
        Some(TemporaryId {
            process: 0,
            serial: 0
        })
    );
}

/// ファイルの名前に使えるバイト（`/` と NUL のほか）の並び
fn file_name() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(
        any::<u8>().prop_filter("ファイルの名前に使えるバイト", |byte| {
            *byte != b'/' && *byte != 0
        }),
        1..300,
    )
}

/// 一時ファイルの形をした名前。番号は `+`・0 の頭・空も出る（読めるものも読めないものも出る）
fn near_temporary_name() -> impl Strategy<Value = String> {
    "\\.([a-z.-]{1,4}\\.)?zz-[+0-9]{0,3}-[+0-9]{0,3}\\.tmp"
}

proptest! {
    /// 作った名前を読むと、同じ番号に戻る。作った名前はいつも 255 バイト以下で、`.` で始まり `.tmp` で終わる
    #[test]
    fn temporary_names_round_trip(original in file_name(), process: u32, serial: u64) {
        let id = TemporaryId { process, serial };
        let name = temporary_name(os(&original), id);
        prop_assert_eq!(parse_temporary_name(&name), Some(id));
        let bytes = name.as_bytes();
        prop_assert!(bytes.len() <= 255);
        prop_assert!(bytes.starts_with(b"."));
        prop_assert!(bytes.ends_with(b".tmp"));
    }

    /// 読める名前は、`temporary_name` が作る形のものだけ（番号を書き直すと同じ名前に戻る）
    #[test]
    fn only_names_of_the_temporary_form_are_read(name in near_temporary_name()) {
        if let Some(id) = parse_temporary_name(OsStr::new(&name)) {
            // 元の名前のない形そのものか、`.` と 1 バイト以上の元の名前のあとに続く
            let tail = format!(".zz-{}-{}.tmp", id.process, id.serial);
            let with_original = name.starts_with('.')
                && name.len() > tail.len() + 1
                && name.ends_with(&tail);
            prop_assert!(name == tail || with_original, "{}", name);
        }
    }

    /// ファイルの名前に使えるどんな名前を読んでも落ちない
    #[test]
    fn any_file_name_can_be_read(name in file_name()) {
        let _ = parse_temporary_name(os(&name));
    }
}

// 書いている状態

fn temporary() -> PathBuf {
    PathBuf::from("/w/.a.txt.zz-4242-7.tmp")
}

#[test]
fn a_write_starts_by_preparing() {
    assert_eq!(WritePhase::default(), WritePhase::Preparing);
}

#[test]
fn creating_the_temporary_writes_via_it() {
    let mut phase = WritePhase::default();
    assert_eq!(phase.created(temporary()), Proceed::Go);
    assert_eq!(phase, WritePhase::ViaTemporary(temporary()));
    assert_eq!(phase.may_rename(), Proceed::Go);
}

#[test]
fn a_write_can_fall_back_to_writing_in_place() {
    let mut phase = WritePhase::default();
    let _ = phase.created(temporary());
    assert_eq!(phase.enter_in_place(), Proceed::Go);
    assert_eq!(phase, WritePhase::InPlace);
    assert_eq!(phase.may_rename(), Proceed::Stop);
}

#[test]
fn a_write_can_start_in_place() {
    let mut phase = WritePhase::default();
    assert_eq!(phase.enter_in_place(), Proceed::Go);
    assert_eq!(phase, WritePhase::InPlace);
}

#[test]
fn a_write_in_place_cannot_be_abandoned() {
    let mut phase = WritePhase::InPlace;
    assert_eq!(phase.abandon(), Abandon::InPlace);
    assert_eq!(phase, WritePhase::InPlace);
}

#[test]
fn a_preparing_write_is_abandoned_without_a_temporary() {
    let mut phase = WritePhase::default();
    assert_eq!(phase.abandon(), Abandon::Abandoned { temporary: None });
    assert_eq!(phase.created(temporary()), Proceed::Stop);
    assert_eq!(phase.enter_in_place(), Proceed::Stop);
    assert_eq!(phase.may_rename(), Proceed::Stop);
}

#[test]
fn a_write_via_a_temporary_is_abandoned_with_the_temporary() {
    let mut phase = WritePhase::ViaTemporary(temporary());
    assert_eq!(
        phase.abandon(),
        Abandon::Abandoned {
            temporary: Some(temporary())
        }
    );
    assert_eq!(phase.may_rename(), Proceed::Stop);
    assert_eq!(phase.enter_in_place(), Proceed::Stop);
}

#[test]
fn abandoning_again_gives_the_same_answer() {
    let mut phase = WritePhase::ViaTemporary(temporary());
    let first = phase.abandon();
    assert_eq!(phase.abandon(), first);
}

/// その場で書き始めたあとに作った一時ファイルは使わない
#[test]
fn a_temporary_created_after_writing_in_place_is_not_used() {
    let mut phase = WritePhase::InPlace;
    assert_eq!(phase.created(temporary()), Proceed::Stop);
    assert_eq!(phase, WritePhase::InPlace);
}
