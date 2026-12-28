use super::*;

#[test]
fn recovery_validates_complete_suffix_and_preserves_original_bytes() {
    let record = build_wtmp_record_64(7, 400, "alice", "pts/0", "host", 1_700_000_000, 0);
    let mut input = vec![b'\n'];
    input.extend_from_slice(&record);
    let original = input.clone();
    assert!(parse_wtmp(&input).is_err());
    let (offset, records) = recover_wtmp_suffix(&input).unwrap();
    assert_eq!(offset, 1);
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].user, "alice");
    assert_eq!(input, original);
    assert!(recover_wtmp_suffix(&vec![0xff; 801]).is_err());
}

#[test]
fn recovery_keeps_the_longest_validated_biarch_suffix() {
    let mut input = vec![b'\n'];
    for pid in 100..108 {
        input.extend(build_wtmp_record_32(
            6,
            pid,
            "alice",
            "ssh:notty",
            "192.0.2.1",
            1_700_000_000,
        ));
    }
    assert_eq!(input.len(), 3073);
    let (offset, records) = recover_wtmp_suffix(&input).unwrap();
    assert_eq!(offset, 1);
    assert_eq!(records.len(), 8);
    assert!(records.iter().all(|record| record.user == "alice"));
}

fn build_wtmp_record_64(
    ut_type: i32,
    ut_pid: i32,
    user: &str,
    line: &str,
    host: &str,
    tv_sec: i64,
    tv_usec: i64,
) -> Vec<u8> {
    let mut buf = vec![0u8; WTMP_SIZE_64];
    buf[0..4].copy_from_slice(&ut_type.to_le_bytes());
    buf[4..8].copy_from_slice(&ut_pid.to_le_bytes());
    let line_bytes = line.as_bytes();
    let copy_len = line_bytes.len().min(32);
    buf[8..8 + copy_len].copy_from_slice(&line_bytes[..copy_len]);
    let user_bytes = user.as_bytes();
    let copy_len = user_bytes.len().min(32);
    buf[44..44 + copy_len].copy_from_slice(&user_bytes[..copy_len]);
    let host_bytes = host.as_bytes();
    let copy_len = host_bytes.len().min(256);
    buf[76..76 + copy_len].copy_from_slice(&host_bytes[..copy_len]);
    buf[344..352].copy_from_slice(&tv_sec.to_le_bytes());
    buf[352..360].copy_from_slice(&tv_usec.to_le_bytes());
    buf
}

#[test]
fn parse_wtmp_64_login_logout() {
    let login_ts = 1_700_000_000;
    let logout_ts = 1_700_010_000;
    let mut data = Vec::new();
    data.extend(build_wtmp_record_64(
        USER_PROCESS,
        12345,
        "alice",
        "pts/0",
        "192.168.1.100",
        login_ts,
        0,
    ));
    data.extend(build_wtmp_record_64(
        DEAD_PROCESS,
        12345,
        "",
        "pts/0",
        "",
        logout_ts,
        0,
    ));
    let records = parse_wtmp(&data).expect("should parse wtmp");
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].user, "alice");
    assert_eq!(records[0].terminal, "pts/0");
    assert_eq!(records[0].host, "192.168.1.100");
    assert_eq!(records[0].pid, 12345);
    assert_eq!(records[0].login_time.unwrap().timestamp(), login_ts);
    assert_eq!(records[0].logout_time.unwrap().timestamp(), logout_ts);
}

#[test]
fn parse_wtmp_boot_record() {
    let boot_ts = 1_700_000_000;
    let data = build_wtmp_record_64(BOOT_TIME, 0, "reboot", "~", "", boot_ts, 0);
    let records = parse_wtmp(&data).expect("should parse wtmp");
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].user, "reboot");
    assert_eq!(records[0].record_type, BOOT_TIME);
}

#[test]
fn parse_wtmp_32bit_layout() {
    let mut buf = vec![0u8; WTMP_SIZE_32];
    buf[0..4].copy_from_slice(&USER_PROCESS.to_le_bytes());
    buf[4..8].copy_from_slice(&9999i32.to_le_bytes());
    buf[44..48].copy_from_slice(b"bob\0");
    buf[8..12].copy_from_slice(b"tty2");
    let login_ts = 1_700_000_000i64;
    buf[340..344].copy_from_slice(&(login_ts as i32).to_le_bytes());
    buf[344..348].copy_from_slice(&0i32.to_le_bytes());
    let records = parse_wtmp(&buf).expect("should parse 32-bit wtmp");
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].user, "bob");
}

#[test]
fn reject_empty_data() {
    assert!(parse_wtmp(&[]).is_err());
}

#[test]
fn parse_wtmp_32bit_timestamp_with_usec() {
    // 32-bit layout stores tv_sec/tv_usec as separate 4-byte fields; a
    // non-zero usec must not bleed into tv_sec's high bytes.
    let mut buf = vec![0u8; WTMP_SIZE_32];
    buf[0..4].copy_from_slice(&USER_PROCESS.to_le_bytes());
    buf[4..8].copy_from_slice(&4242i32.to_le_bytes());
    buf[8..13].copy_from_slice(b"pts/3");
    buf[44..49].copy_from_slice(b"carol");
    let login_ts = 1_700_000_000i32;
    buf[340..344].copy_from_slice(&login_ts.to_le_bytes());
    buf[344..348].copy_from_slice(&500_000i32.to_le_bytes());
    let records = parse_wtmp(&buf).expect("should parse 32-bit wtmp");
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].user, "carol");
    assert_eq!(
        records[0].login_time.expect("login timestamp").timestamp(),
        1_700_000_000
    );
}

#[test]
fn reject_non_wtmp_content() {
    // 1000 bytes of ASCII text is >= one 400-byte record but must not be
    // accepted as wtmp just because of its length.
    let data = b"the quick brown fox jumps over the lazy dog\n".repeat(25);
    assert!(parse_wtmp(&data).is_err());
}

#[test]
fn tolerate_truncated_trailing_record() {
    let mut data = build_wtmp_record_64(USER_PROCESS, 777, "dave", "pts/4", "", 1_700_000_000, 0);
    data.extend_from_slice(&[0xAAu8; 150]); // partial trailing record
    let records = parse_wtmp(&data).expect("should parse with truncated tail");
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].user, "dave");
    assert_eq!(
        records[0].login_time.expect("login timestamp").timestamp(),
        1_700_000_000
    );
}

#[test]
fn runlevel_record_unpacks_packed_pid() {
    // RUN_LVL packs the current runlevel char in the low byte of ut_pid and
    // the previous runlevel in the second byte (e.g. 0x5335 = '5'/'S').
    let packed = ((b'S' as i32) << 8) | b'5' as i32;
    let data = build_wtmp_record_64(RUN_LVL, packed, "runlevel", "~", "", 1_700_000_000, 0);
    let records = parse_wtmp(&data).expect("should parse runlevel record");
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].user, "runlevel-5");
}

fn build_wtmp_record_32(
    ut_type: i32,
    ut_pid: i32,
    user: &str,
    line: &str,
    host: &str,
    tv_sec: i32,
) -> Vec<u8> {
    let mut buf = vec![0u8; WTMP_SIZE_32];
    buf[0..4].copy_from_slice(&ut_type.to_le_bytes());
    buf[4..8].copy_from_slice(&ut_pid.to_le_bytes());
    let line_bytes = line.as_bytes();
    let copy_len = line_bytes.len().min(32);
    buf[8..8 + copy_len].copy_from_slice(&line_bytes[..copy_len]);
    let user_bytes = user.as_bytes();
    let copy_len = user_bytes.len().min(32);
    buf[44..44 + copy_len].copy_from_slice(&user_bytes[..copy_len]);
    let host_bytes = host.as_bytes();
    let copy_len = host_bytes.len().min(256);
    buf[76..76 + copy_len].copy_from_slice(&host_bytes[..copy_len]);
    buf[340..344].copy_from_slice(&tv_sec.to_le_bytes());
    buf[344..348].copy_from_slice(&0i32.to_le_bytes());
    buf
}

#[test]
fn detect_layout_prefers_exact_divisor_384() {
    // Real CentOS 7 wtmp semantics: 384-byte records, file length an exact
    // multiple of 384 but not of 400. The 400 layout must not win just
    // because it is declared first.
    let mut data = Vec::new();
    data.extend(build_wtmp_record_32(
        BOOT_TIME,
        0,
        "reboot",
        "~",
        "3.10.0-1160.el7.x86_64",
        1_700_000_000,
    ));
    data.extend(build_wtmp_record_32(
        USER_PROCESS,
        1234,
        "root",
        "pts/0",
        "192.168.56.1",
        1_700_000_100,
    ));
    data.extend(build_wtmp_record_32(
        USER_PROCESS,
        2345,
        "alice",
        "pts/1",
        "10.0.0.2",
        1_700_000_200,
    ));
    assert!(data.len().is_multiple_of(WTMP_SIZE_32));
    assert!(!data.len().is_multiple_of(WTMP_SIZE_64));

    let records = parse_wtmp(&data).expect("should parse 384-byte wtmp");
    assert_eq!(records.len(), 3);
    assert_eq!(records[0].user, "reboot");
    assert_eq!(records[0].record_type, BOOT_TIME);
    assert_eq!(records[1].user, "root");
    assert_eq!(records[1].terminal, "pts/0");
    assert_eq!(records[1].host, "192.168.56.1");
    assert_eq!(
        records[1].login_time.expect("login timestamp").timestamp(),
        1_700_000_100
    );
    assert_eq!(records[2].user, "alice");
}

#[test]
fn padding_records_are_neutral_during_layout_detection() {
    // Interleaved all-zero records must not count for or against a layout;
    // the real records alone validate it.
    let mut data = Vec::new();
    data.extend(build_wtmp_record_32(
        USER_PROCESS,
        111,
        "bob",
        "tty1",
        "",
        1_700_000_300,
    ));
    data.extend(vec![0u8; WTMP_SIZE_32]);
    data.extend(build_wtmp_record_32(
        USER_PROCESS,
        222,
        "carol",
        "tty2",
        "",
        1_700_000_400,
    ));
    data.extend(vec![0u8; WTMP_SIZE_32]);

    let records = parse_wtmp(&data).expect("should parse with padding records");
    assert_eq!(records.len(), 2);
    assert_eq!(records[0].user, "bob");
    assert_eq!(records[1].user, "carol");
}

#[test]
fn divisible_tie_breaks_on_plausible_record_count() {
    // 19200 bytes divides both 384 (50 records) and 400 (48 records): the
    // layout yielding more plausible non-empty records must win.
    let mut data = Vec::new();
    for index in 0..50i32 {
        data.extend(build_wtmp_record_32(
            USER_PROCESS,
            1000 + index,
            "operator",
            "pts/0",
            "10.1.1.1",
            1_700_000_000 + index * 60,
        ));
    }
    assert_eq!(data.len(), 19200);
    assert!(data.len().is_multiple_of(WTMP_SIZE_32));
    assert!(data.len().is_multiple_of(WTMP_SIZE_64));

    let records = parse_wtmp(&data).expect("should parse 50-record wtmp");
    assert_eq!(records.len(), 50);
    assert!(
        records.iter().all(|record| record.user == "operator"),
        "every record must decode under the 384-byte layout"
    );
}

#[test]
fn truncated_384_file_prefers_biarch_layout() {
    // One complete 384-byte record plus a partial tail: no layout divides the
    // length, so the fallback decides. x86_64 glibc uses the 384-byte biarch
    // layout, so the 384 candidate must win over the 400 one.
    let mut data = build_wtmp_record_32(
        USER_PROCESS,
        4711,
        "eve",
        "pts/5",
        "10.2.3.4",
        1_700_000_500,
    );
    data.extend_from_slice(&[0xBBu8; 100]); // partial trailing record
    assert!(!data.len().is_multiple_of(WTMP_SIZE_32));
    assert!(!data.len().is_multiple_of(WTMP_SIZE_64));
    assert!(!data.len().is_multiple_of(WTMP_SIZE_MUSL));

    let records = parse_wtmp(&data).expect("should parse truncated 384-byte wtmp");
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].user, "eve");
    assert_eq!(records[0].terminal, "pts/5");
    assert_eq!(
        records[0].login_time.expect("login timestamp").timestamp(),
        1_700_000_500,
        "the 384-byte layout must decode the timestamp at offset 340"
    );
}

#[test]
fn truncated_400_file_still_prefers_400_layout() {
    // The reverse case: a truncated aarch64-style 400-byte record must not be
    // mis-sliced at 384 — a USER_PROCESS sampled at 384 yields tv_sec == 0
    // and fails plausibility, so the 400-byte candidate still wins.
    let mut data = build_wtmp_record_64(USER_PROCESS, 888, "frank", "pts/6", "", 1_700_000_600, 0);
    data.extend_from_slice(&[0xCCu8; 100]); // partial trailing record
    assert!(!data.len().is_multiple_of(WTMP_SIZE_32));
    assert!(!data.len().is_multiple_of(WTMP_SIZE_64));

    let records = parse_wtmp(&data).expect("should parse truncated 400-byte wtmp");
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].user, "frank");
    assert_eq!(
        records[0].login_time.expect("login timestamp").timestamp(),
        1_700_000_600,
        "the 400-byte layout must decode the timestamp at offset 344"
    );
}

#[test]
fn repeated_pid_and_terminal_close_in_input_order_and_preserve_extra_logout() {
    let mut bytes = Vec::new();
    for (index, user) in ["alice", "bob", "", "", ""].into_iter().enumerate() {
        let kind = if user.is_empty() {
            DEAD_PROCESS
        } else {
            USER_PROCESS
        };
        bytes.extend(build_wtmp_record_32(
            kind,
            87,
            user,
            "pts/9",
            "",
            1_700_000_000 + index as i32,
        ));
    }
    let rows = parse_wtmp(&bytes).unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].user, "alice");
    assert_eq!(rows[1].user, "bob");
    assert_eq!(rows[2].record_type, DEAD_PROCESS);
    assert!(rows[2].login_time.is_none());
    for (index, row) in rows.iter().enumerate() {
        assert_eq!(
            row.logout_time.unwrap().timestamp(),
            1_700_000_002 + index as i64
        );
    }
}

#[test]
fn logout_matches_pid_and_terminal_on_pid_reuse() {
    // After PID reuse the tty (ut_line) is the reliable pairing key, as in
    // last(1): the DEAD_PROCESS on pts/0 must close bob's session, not the
    // earlier alice session that happened to hold the same pid.
    let mut data = Vec::new();
    data.extend(build_wtmp_record_32(
        USER_PROCESS,
        4242,
        "alice",
        "tty1",
        "",
        1_700_010_000,
    ));
    data.extend(build_wtmp_record_32(
        USER_PROCESS,
        4242,
        "bob",
        "pts/0",
        "10.9.8.7",
        1_700_020_000,
    ));
    data.extend(build_wtmp_record_32(
        DEAD_PROCESS,
        4242,
        "",
        "pts/0",
        "",
        1_700_030_000,
    ));

    let records = parse_wtmp(&data).expect("should parse wtmp with pid reuse");
    assert_eq!(records.len(), 2);
    assert_eq!(records[0].user, "alice");
    assert!(
        records[0].logout_time.is_none(),
        "alice's session on tty1 must stay open: the DEAD_PROCESS was on pts/0"
    );
    assert_eq!(records[1].user, "bob");
    assert_eq!(
        records[1].logout_time.expect("bob logout").timestamp(),
        1_700_030_000
    );
}

#[test]
fn logout_with_unmatched_terminal_becomes_standalone_record() {
    // Same pid but a terminal that no pending login owns: the DEAD_PROCESS
    // must not be attached to the tty2 session and stays its own record.
    let mut data = Vec::new();
    data.extend(build_wtmp_record_32(
        USER_PROCESS,
        555,
        "carol",
        "tty2",
        "",
        1_700_010_000,
    ));
    data.extend(build_wtmp_record_32(
        DEAD_PROCESS,
        555,
        "",
        "pts/9",
        "",
        1_700_020_000,
    ));

    let records = parse_wtmp(&data).expect("should parse wtmp");
    assert_eq!(records.len(), 2);
    assert_eq!(records[0].user, "carol");
    assert!(records[0].logout_time.is_none());
    assert_eq!(records[1].record_type, DEAD_PROCESS);
    assert_eq!(records[1].terminal, "pts/9");
    assert!(records[1].login_time.is_none());
    assert_eq!(
        records[1]
            .logout_time
            .expect("standalone logout")
            .timestamp(),
        1_700_020_000
    );
}
