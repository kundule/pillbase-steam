use std::io::Read;

use super::*;

#[test]
fn ids_accept_numbers_and_strings() {
    let request = json!({"ids": ["3151551777", 3434394957_u64, "x12", -1, null]});
    assert_eq!(ids_of(&request), vec![3_151_551_777, 3_434_394_957]);
    assert!(ids_of(&json!({})).is_empty());
}

#[test]
fn preset_dependency_from_project_json() {
    let dir = std::env::temp_dir().join(format!("ricelin-steam-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let folder = dir.to_string_lossy().into_owned();

    std::fs::write(dir.join("project.json"), r#"{"title":"gndiego","dependency":"3151551777"}"#).unwrap();
    assert_eq!(project_dependency(&folder), Some(3_151_551_777));

    std::fs::write(dir.join("project.json"), r#"{"dependency":3151551777}"#).unwrap();
    assert_eq!(project_dependency(&folder), Some(3_151_551_777));

    std::fs::write(dir.join("project.json"), r#"{"title":"plain scene"}"#).unwrap();
    assert_eq!(project_dependency(&folder), None);

    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(project_dependency(&folder), None);
}

fn error_of(line: &str) -> (Value, String) {
    let (req, command) = parse_request(line);
    (req, command.expect_err("the line should be refused"))
}

#[test]
fn malformed_lines_are_refused() {
    let nested = "[".repeat(100_000);
    for line in ["", "   ", "{", "nonsense", r#"{"req":1,"cmd":"status""#, r#"{"cmd":"status"} x"#, nested.as_str()] {
        let (req, error) = error_of(line);
        assert_eq!(req, Value::Null);
        assert!(error.starts_with("bad request: "), "{error}");
    }
}

#[test]
fn non_object_lines_are_refused() {
    for line in ["null", "true", "7", r#""quit""#, "[]", r#"["cmd","quit"]"#, r#"[{"cmd":"quit"}]"#, "{}"] {
        assert_eq!(error_of(line), (Value::Null, r#"unknown command """#.into()), "{line}");
    }
}

#[test]
fn unknown_commands_are_named_and_keep_their_req() {
    assert_eq!(error_of(r#"{"req":4,"cmd":"explode"}"#), (json!(4), r#"unknown command "explode""#.into()));
    assert_eq!(error_of(r#"{"req":"a","cmd":"Status"}"#), (json!("a"), r#"unknown command "Status""#.into()));
    assert_eq!(error_of(r#"{"req":[1],"cmd":5}"#), (json!([1]), r#"unknown command """#.into()));
    assert_eq!(error_of(r#"{"req":{"n":1}}"#), (json!({"n": 1}), r#"unknown command """#.into()));
}

#[test]
fn commands_are_recognised() {
    let parsed = |line| parse_request(line).1;
    assert_eq!(parsed(r#"{"cmd":"status"}"#), Ok(Command::Status));
    assert_eq!(parsed(r#"{"cmd":"details"}"#), Ok(Command::Details(vec![])));
    assert_eq!(parsed(r#"{"cmd":"inventory","ids":["7"]}"#), Ok(Command::Inventory(vec![7])));
    assert_eq!(parsed(r#"{"cmd":"subscribe","ids":[7]}"#), Ok(Command::Subscribe(vec![7])));
    assert_eq!(parsed(r#"{"cmd":"unsubscribe","ids":[7]}"#), Ok(Command::Unsubscribe(vec![7])));
    assert_eq!(parsed(r#"{"cmd":"quit"}"#), Ok(Command::Quit));
}

#[test]
fn a_very_long_line_is_read_whole() {
    let query = "x".repeat(2_000_000);
    let input = format!("{}\n{}\n", json!({"req": 1, "cmd": "search", "query": query}), r#"{"cmd":"quit"}"#);
    let (sender, receiver) = channel();
    read_lines(input.as_bytes(), &sender);
    let line = receiver.recv().unwrap().unwrap();
    let (req, command) = parse_request(&line);
    assert_eq!(req, json!(1));
    assert!(matches!(command, Ok(Command::Search(params)) if params.query == query));
    assert_eq!(receiver.recv().unwrap().as_deref(), Some(r#"{"cmd":"quit"}"#));
}

#[test]
fn ids_that_are_no_workshop_ids_are_dropped() {
    let request = json!({"ids": [
        -5, "-5", 1.0, 1.5, "1.5", "18446744073709551616", "", " 7", "7 ", "7x", "0x7", "７", true, [7], {"id": 7}
    ]});
    assert_eq!(ids_of(&request), [] as [u64; 0]);
    // a number too large for u64 becomes a float in serde_json
    let request: Value = serde_json::from_str(r#"{"ids":[18446744073709551616, 1e3]}"#).unwrap();
    assert_eq!(ids_of(&request), [] as [u64; 0]);
    for ids in [json!(7), json!("7"), json!({"0": 7}), Value::Null] {
        assert_eq!(ids_of(&json!({"ids": ids})), [] as [u64; 0]);
    }
    // the largest id fits; 0 is passed on for Steam to refuse
    assert_eq!(ids_of(&json!({"ids": [u64::MAX, "18446744073709551615", 0, "0"]})), vec![u64::MAX, u64::MAX, 0, 0]);
}

#[test]
fn account_changes_need_a_usable_id() {
    for ids in ["[]", "[-1]", r#"["abc",1.5]"#, "7", "null"] {
        for command in ["subscribe", "unsubscribe"] {
            let line = format!(r#"{{"req":2,"cmd":"{command}","ids":{ids}}}"#);
            assert_eq!(error_of(&line), (json!(2), format!("{command} needs ids")));
        }
    }
}

fn downloading(started: Instant) -> Download {
    Download {
        required_by: None,
        stage: Stage::Downloading { idle_since: None, last: (0, 0), reported: -1 },
        started,
    }
}

#[test]
fn progress_is_reported_once_per_percent() {
    let start = Instant::now();
    let mut download = downloading(start);
    assert_eq!(download.step(start, true, (0, 0)), Step::Progress(0));
    assert_eq!(download.step(start, true, (1, 1000)), Step::Quiet);
    assert_eq!(download.step(start, true, (500, 1000)), Step::Progress(50));
    assert_eq!(download.step(start, true, (500, 1000)), Step::Quiet);
    assert_eq!(download.step(start, true, (1000, 1000)), Step::Progress(100));
}

#[test]
fn a_download_steam_never_starts_fails() {
    let start = Instant::now();
    let mut download = downloading(start);
    assert_eq!(download.step(start, false, (0, 0)), Step::Progress(0));
    assert_eq!(download.step(start + IDLE_LIMIT, false, (0, 0)), Step::Quiet);
    let step = download.step(start + IDLE_LIMIT + TICK, false, (0, 0));
    assert!(matches!(step, Step::Failed(error) if error.contains("did not start the download")), "{step:?}");
}

#[test]
fn an_interrupted_download_gets_a_fresh_idle_wait() {
    let start = Instant::now();
    let at = |seconds| start + Duration::from_secs(seconds);
    let mut download = downloading(start);
    assert_eq!(download.step(at(0), false, (0, 0)), Step::Progress(0));
    // Steam picks it up just in time, then drops it: the wait starts over
    assert_eq!(download.step(at(14), true, (40, 100)), Step::Progress(40));
    assert_eq!(download.step(at(20), false, (0, 0)), Step::Progress(0));
    assert_eq!(download.step(at(35), false, (0, 0)), Step::Quiet);
    assert!(matches!(download.step(at(36), false, (0, 0)), Step::Failed(_)));
}

#[test]
fn a_stuck_download_ends_after_the_time_limit() {
    let start = Instant::now();
    let mut download = downloading(start);
    assert_eq!(download.step(start + DOWNLOAD_LIMIT, true, (40, 100)), Step::Progress(40));
    assert_eq!(
        download.step(start + DOWNLOAD_LIMIT + TICK, true, (40, 100)),
        Step::Failed("download timed out after 30 minutes")
    );
}

#[test]
fn closed_stdin_ends_the_session_after_the_last_line() {
    let (sender, receiver) = channel();
    let mut seen = Vec::new();
    assert!(drain_input(&receiver, |_| true), "nothing typed yet: keep running");

    // blank lines are skipped, a last line without a newline still counts
    read_lines("one\n\n  \r\ntwo\r\nthree".as_bytes(), &sender);
    assert!(!drain_input(&receiver, |line| {
        seen.push(line.to_string());
        true
    }));
    assert_eq!(seen, ["one", "two", "three"]);

    drop(sender);
    assert!(!drain_input(&receiver, |_| true), "the reader thread is gone");
}

#[test]
fn quit_ends_the_session_at_once() {
    let (sender, receiver) = channel();
    read_lines("one\nquit\nnever\n".as_bytes(), &sender);
    let mut seen = Vec::new();
    assert!(!drain_input(&receiver, |line| {
        seen.push(line.to_string());
        line != "quit"
    }));
    assert_eq!(seen, ["one", "quit"]);
}

#[test]
fn the_reader_stops_when_the_session_is_gone() {
    let (sender, receiver) = channel();
    drop(receiver);
    // endless input: returns only because nobody listens any more
    read_lines(std::io::BufReader::new(std::io::repeat(b'\n').take(10).chain("x\n".as_bytes()).chain(Endless)), &sender);
}

struct Endless;

impl std::io::Read for Endless {
    fn read(&mut self, _buffer: &mut [u8]) -> std::io::Result<usize> {
        panic!("read on after the session was gone")
    }
}

#[test]
fn a_line_that_is_not_utf8_does_not_end_the_session() {
    let (sender, receiver) = channel();
    read_lines(&b"\xff\xfe\n{\"req\":1,\"cmd\":\"status\"}\r\n"[..], &sender);
    let bad = receiver.recv().unwrap().expect("the bad line is passed on");
    assert!(error_of(&bad).1.starts_with("bad request: "));
    let next = receiver.recv().unwrap().expect("the next line is still read");
    assert_eq!(parse_request(&next), (json!(1), Ok(Command::Status)));
    assert_eq!(receiver.recv().unwrap(), None);
}

#[test]
fn a_subscribe_steam_never_answers_fails() {
    let start = Instant::now();
    let mut download = Download { required_by: None, stage: Stage::Subscribing, started: start };
    assert_eq!(download.step(start + Duration::from_secs(20), false, (0, 0)), Step::Quiet);
    // the shell offers to restart Steam for exactly this message
    assert_eq!(
        download.step(start + Duration::from_secs(21), false, (0, 0)),
        Step::Failed("subscribe failed: Timeout")
    );
}
