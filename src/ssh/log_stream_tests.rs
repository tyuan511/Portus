use base64::Engine as _;
use super::*;

fn drained(a: &mut LogStreamAssembler) -> String {
    let mut out = String::new();
    while let Some(text) = a.drain() {
        out.push_str(&text);
    }
    out
}

#[test]
fn direct_stream_emits_text_and_exit_marker_code() {
    let mut a = LogStreamAssembler::new(false);
    a.feed(b"hello ");
    assert_eq!(drained(&mut a), "hello ");
    a.feed(b"world\n");
    assert_eq!(drained(&mut a), "world\n");
    // Exit marker split across chunks still yields the code.
    a.feed(b"line\n\n__BWK_STREA");
    assert_eq!(drained(&mut a), "line\n\n");
    a.feed(b"M_E__0\n");
    assert_eq!(drained(&mut a), "");
    assert!(a.finished);
    assert_eq!(a.take_end_code(), Some(0));
}

#[test]
fn relay_stream_skips_text_before_begin_marker() {
    let mut a = LogStreamAssembler::new(true);
    a.feed(b"Last login: ... \r\nsome-junk\r\n__BWK_LO");
    assert_eq!(drained(&mut a), "");
    assert!(!a.started);
    a.feed(b"G_B__\r\n2026-01-01 boot\r\n");
    assert_eq!(drained(&mut a), "2026-01-01 boot\r\n");
    a.feed(b"more\r\n\r\n__BWK_STREAM_E__");
    assert_eq!(drained(&mut a), "more\r\n\r\n");
    a.feed(b"127\n");
    assert_eq!(drained(&mut a), "");
    assert!(a.finished);
    assert_eq!(a.take_end_code(), Some(127));
}

#[test]
fn ansi_escapes_split_across_chunks_are_stripped() {
    let mut a = LogStreamAssembler::new(false);
    a.feed(b"\x1b[31m");
    assert_eq!(drained(&mut a), "");
    a.feed(b"red\x1b[0m done\n");
    assert_eq!(drained(&mut a), "red done\n");
}

#[test]
fn utf8_split_across_chunks_survives() {
    let word = "容器\n";
    let bytes = word.as_bytes();
    let (head, tail) = bytes.split_at(4); // splits the first 3-byte char
    let mut a = LogStreamAssembler::new(false);
    a.feed(head);
    assert_eq!(drained(&mut a), "容"); // first char was already complete
    a.feed(tail);
    assert_eq!(drained(&mut a), "器\n");
}

#[test]
fn flush_emits_buffer_without_waiting_for_more_chunks() {
    let mut a = LogStreamAssembler::new(false);
    a.feed(b"partial line with __");
    // "__" could be the start of the end marker, so it stays held back.
    assert_eq!(drained(&mut a), "partial line with ");
    a.feed(b" prefix\n");
    assert_eq!(drained(&mut a), "__ prefix\n");
    assert_eq!(a.flush(), None);

    let mut a = LogStreamAssembler::new(false);
    a.feed(b"ends with __");
    let _ = drained(&mut a);
    assert_eq!(a.flush().as_deref(), Some("__"));
    assert!(a.finished);
}

#[test]
fn relay_frame_parser_handles_exact_output_exit_code_and_truncation() {
    // Output with trailing newline + indentation + CRLF + prompt before begin marker.
    let mut p = RelayFrameParser::new("deadbeef", 1024);
    assert!(p.push("admin@ai2:~$ __PORTUS_BEGIN_dead").is_none());
    assert!(p.push("beef__\r\n  line1\r\nline2\r\n\r\n__PORTUS_END_dead").is_none());
    let res = p.push("beef__:0\r\n").expect("frame should complete");
    assert_eq!(res.exit_code, Some(0));
    assert_eq!(res.output, "  line1\nline2\n");

    // Output without trailing newline.
    let mut p = RelayFrameParser::new("1122", 1024);
    let res = p
        .push("\n__PORTUS_BEGIN_1122__\nno-newline\n__PORTUS_END_1122__:42\n")
        .expect("frame should complete");
    assert_eq!(res.exit_code, Some(42));
    assert_eq!(res.output, "no-newline");

    // Empty output.
    let mut p = RelayFrameParser::new("3344", 1024);
    let res = p
        .push("__PORTUS_BEGIN_3344__\n\n__PORTUS_END_3344__:0\n")
        .expect("frame should complete");
    assert_eq!(res.exit_code, Some(0));
    assert_eq!(res.output, "");

    // Truncated output still finds end marker and preserves exit code.
    let mut p = RelayFrameParser::new("5566", 16);
    assert!(p.push("__PORTUS_BEGIN_5566__\n").is_none());
    for _ in 0..20 {
        assert!(p.push("0123456789abcdef\n").is_none());
    }
    let res = p
        .push("\n__PORTUS_END_5566__:7\n")
        .expect("truncated frame should still complete");
    assert_eq!(res.exit_code, Some(7));
    assert_eq!(res.output.len(), 16);
}

#[cfg(unix)]
#[test]
fn relay_exec_payload_runs_cleanly_in_posix_sh_and_isolates_exit() {
    let nonce = "a1b2c3d4";
    let cmd = "printf '  hello \"world\"\\n'; echo 'second line' >&2; exit 7";
    let payload = build_relay_exec_payload(cmd, nonce).replace('\r', "\n");
    let script = format!("{payload}\necho STILL_ALIVE\n");
    let out = std::process::Command::new("/bin/sh")
        .arg("-c")
        .arg(&script)
        .output()
        .expect("sh should execute");
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(combined.contains("STILL_ALIVE"), "subshell exit must not kill parent shell: {combined}");
    let mut parser = RelayFrameParser::new(nonce, 4096);
    let parsed = parser.push(&combined).expect("should parse sh output");
    assert_eq!(parsed.exit_code, Some(7));
    assert_eq!(parsed.output, "  hello \"world\"\nsecond line\n");
}

#[test]
fn relay_exec_payload_large_command_uses_heredoc_and_runs() {
    let nonce = "f0e1d2c3";
    let padding = "# ".to_owned() + &"x".repeat(2400) + "\n";
    let cmd = format!("{padding}echo LARGE_OK");
    let payload = build_relay_exec_payload(&cmd, nonce);
    assert!(payload.contains("__PORTUS_EOF_f0e1d2c3__"));
    assert!(payload.split('\r').all(|line| line.len() < 512));

    #[cfg(unix)]
    {
        let script = payload.replace('\r', "\n");
        let out = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(&script)
            .output()
            .expect("sh should execute large payload");
        let combined = String::from_utf8_lossy(&out.stdout).into_owned();
        let mut parser = RelayFrameParser::new(nonce, 4096);
        let parsed = parser.push(&combined).expect("should parse large sh output");
        assert_eq!(parsed.exit_code, Some(0));
        assert_eq!(parsed.output, "LARGE_OK\n");
    }
}

#[test]
fn host_key_and_ssh_failure_detectors_match_expected_prompts() {
    assert!(is_host_key_prompt(
        "The authenticity of host 'hw-sh3-ai2' can't be established.\nAre you sure you want to continue connecting (yes/no/[fingerprint])?"
    ));
    assert!(is_ssh_connect_failure(
        "ssh: Could not resolve hostname hw-sh3-ai99: Name or service not known"
    ));
    assert!(is_ssh_connect_failure("ssh: connect to host 10.0.0.2 port 22: Connection refused"));
    assert!(!is_ssh_connect_failure("Welcome to Ubuntu 22.04 LTS"));
}

#[test]
fn relay_dir_listing_parses_json_and_tsv_and_runs_locally() {
    let parsed_json = parse_relay_dir_listing(
        r#"JSON:[{"name":"alpha","is_dir":true,"size":4096,"permissions":16877},{"name":"a.txt","is_dir":false,"size":12,"permissions":33188}]"#,
    )
    .expect("json listing should parse");
    assert_eq!(parsed_json.len(), 2);
    assert!(parsed_json[0].is_dir);
    assert_eq!(parsed_json[0].permissions, Some(16877));
    assert_eq!(parsed_json[1].name, "a.txt");
    assert_eq!(parsed_json[1].size, 12);

    let parsed_tsv = parse_relay_dir_listing("TSV:1\t4096\t41ed\tsub dir\nTSV:0\t7\tnone\tfile.txt\n")
        .expect("tsv listing should parse");
    assert_eq!(parsed_tsv.len(), 2);
    assert_eq!(parsed_tsv[0].name, "sub dir");
    assert!(parsed_tsv[0].is_dir);
    assert_eq!(parsed_tsv[0].permissions, Some(0x41ed));
    assert_eq!(parsed_tsv[1].name, "file.txt");
    assert_eq!(parsed_tsv[1].permissions, None);

    // Execute list_dir, write_file, read_file payloads end-to-end against local /bin/sh.
    #[cfg(unix)]
    {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(dir.path().join("nested")).unwrap();
        let file_path = dir.path().join("hello world.txt");
        let file_str = file_path.to_str().unwrap();

        // 1. Write content with CRLF, quotes, unicode, and special chars.
        let sample = "line1\r\n  'quoted' \"$VAR\" 中文\n".as_bytes();
        let w_nonce = "w12345";
        let w_script =
            build_relay_write_file_payload(file_str, sample, w_nonce).replace('\r', "\n");
        let w_out = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(&w_script)
            .output()
            .expect("write sh should run");
        let mut wp = RelayFrameParser::new(w_nonce, 4096);
        let w_res = wp
            .push(&String::from_utf8_lossy(&w_out.stdout))
            .expect("write frame should parse");
        assert_eq!(w_res.exit_code, Some(0), "write error: {}", w_res.output);
        assert_eq!(std::fs::read(&file_path).unwrap(), sample);

        // 2. Read content back via base64 read_file command.
        let r_nonce = "r12345";
        let r_cmd = build_relay_read_file_command(file_str, 1024);
        let r_script = build_relay_exec_payload(&r_cmd, r_nonce).replace('\r', "\n");
        let r_out = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(&r_script)
            .output()
            .expect("read sh should run");
        let mut rp = RelayFrameParser::new(r_nonce, 8192);
        let r_res = rp
            .push(&String::from_utf8_lossy(&r_out.stdout))
            .expect("read frame should parse");
        assert_eq!(r_res.exit_code, Some(0));
        let cleaned: String = r_res
            .output
            .chars()
            .filter(|c| !c.is_ascii_whitespace())
            .collect();
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(cleaned.as_bytes())
            .expect("base64 decode");
        assert_eq!(decoded, sample);

        // 3. List directory via list_dir command.
        let l_nonce = "l12345";
        let l_cmd = build_relay_list_dir_command(dir.path().to_str().unwrap());
        let l_script = build_relay_exec_payload(&l_cmd, l_nonce).replace('\r', "\n");
        let l_out = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(&l_script)
            .output()
            .expect("list sh should run");
        let mut lp = RelayFrameParser::new(l_nonce, 16384);
        let l_res = lp
            .push(&String::from_utf8_lossy(&l_out.stdout))
            .expect("list frame should parse");
        assert_eq!(l_res.exit_code, Some(0), "list error: {}", l_res.output);
        let entries = parse_relay_dir_listing(&l_res.output).expect("parse dir");
        assert!(entries.iter().any(|e| e.name == "nested" && e.is_dir));
        assert!(
            entries
                .iter()
                .any(|e| e.name == "hello world.txt" && !e.is_dir && e.size == sample.len() as u64)
        );

        // 4. Write empty file.
        let e_nonce = "e12345";
        let e_script =
            build_relay_write_file_payload(file_str, b"", e_nonce).replace('\r', "\n");
        let e_out = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(&e_script)
            .output()
            .expect("empty write sh should run");
        let mut ep = RelayFrameParser::new(e_nonce, 4096);
        let e_res = ep
            .push(&String::from_utf8_lossy(&e_out.stdout))
            .expect("empty write frame should parse");
        assert_eq!(e_res.exit_code, Some(0));
        assert_eq!(std::fs::read(&file_path).unwrap(), b"");
    }
}
