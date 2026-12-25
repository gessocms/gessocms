use super::*;
use serde_json::{json, Value};

/// A module in the text format. It keeps `answer` at 8, and gives out memory
/// from 65536 on.
pub(in crate::addons) fn program(functions: &str, answer: &str) -> Vec<u8> {
    let quoted = answer.replace('\\', "\\\\").replace('"', "\\\"");
    let text = format!(
        r#"(module
            (memory (export "memory") 2)
            (data (i32.const 8) "{quoted}")
            (global $next (mut i32) (i32.const 65536))
            (func (export "gesso_alloc") (param i32) (result i32)
                (global.get $next)
                (global.set $next (i32.add (global.get $next) (local.get 0))))
            {functions})"#
    );
    wat::parse_str(text).unwrap()
}

/// A function that gives the answer.
pub(in crate::addons) fn says(name: &str, answer: &str) -> Vec<u8> {
    let packed = (8_u64 << 32) | answer.len() as u64;
    let function =
        format!(r#"(func (export "{name}") (param i32 i32) (result i64) (i64.const {packed}))"#);
    program(&function, answer)
}

fn run(wasm: &[u8]) -> Result<Value, Broken> {
    Machine::read(wasm, &["run"])?.call("run", &json!({"a": 1}), Limits::SHORT)
}

#[test]
fn a_text_goes_in_and_a_text_comes_out() {
    assert_eq!(run(&says("run", r#"{"ok":[1,2]}"#)), Ok(json!([1, 2])));
    // The input is where it was put.
    let echo = r#"(func (export "run") (param i32 i32) (result i64)
        (i64.or (i64.shl (i64.extend_i32_u (local.get 0)) (i64.const 32))
                (i64.extend_i32_u (local.get 1))))"#;
    let echo = Machine::read(&program(echo, ""), &["run"]).unwrap();
    let back: Value = echo
        .call("run", &json!({"ok": "é"}), Limits::SHORT)
        .unwrap();
    assert_eq!(back, "é");
}

#[test]
fn a_program_that_asks_for_something_does_not_run() {
    let wasm = wat::parse_str(
        r#"(module (import "wasi_snapshot_preview1" "fd_write" (func))
            (memory (export "memory") 1))"#,
    );
    let refused = Machine::read(&wasm.unwrap(), &["run"]).err().unwrap();
    assert!(refused.to_string().contains("fd_write"), "{refused}");
    let without = Machine::read(&says("other", "{}"), &["run"]).err().unwrap();
    assert!(
        without.to_string().contains("does not export run"),
        "{without}"
    );
    assert!(Machine::read(b"\0asm", &[]).is_err());
    let starts = wat::parse_str("(module (func $f) (start $f))").unwrap();
    assert!(Machine::read(&starts, &[]).is_err());
}

#[test]
fn a_program_stops_at_its_limits() {
    let endless =
        r#"(func (export "run") (param i32 i32) (result i64) (loop (br 0)) (i64.const 0))"#;
    let began = Instant::now();
    assert_eq!(run(&program(endless, "")), Err(Broken::TooLong));
    assert!(began.elapsed() < Duration::from_secs(5));

    let deep = r#"(func $run (export "run") (param i32 i32) (result i64)
        (call $run (local.get 0) (local.get 1)))"#;
    assert_eq!(run(&program(deep, "")), Err(Broken::Failed));

    // 2000 pages of 64 KB are more than it can have: it gets -1.
    let large = r#"(func (export "run") (param i32 i32) (result i64)
        (if (i32.ne (memory.grow (i32.const 2000)) (i32.const -1)) (then (unreachable)))
        (i64.const 34359738379))"#;
    assert_eq!(run(&program(large, r#"{"ok":true}"#)), Ok(json!(true)));
}

#[test]
fn an_answer_that_makes_no_sense_is_none() {
    let outside = |value: u64| {
        format!(r#"(func (export "run") (param i32 i32) (result i64) (i64.const {value}))"#)
    };
    for value in [u64::MAX, (131_072 << 32) | 4, 0xffff_ffff_0000_0010] {
        let answer = run(&program(&outside(value), ""));
        assert_eq!(answer, Err(Broken::Answer), "{value:x}");
    }
    assert_eq!(run(&says("run", "{}")), Err(Broken::Answer));
    assert_eq!(run(&says("run", "<p>")), Err(Broken::Answer));
    let own = run(&says("run", r#"{"error":"No price"}"#)).unwrap_err();
    assert_eq!(own.to_string(), "The program says: No price");
    let trap = r#"(func (export "run") (param i32 i32) (result i64) (unreachable))"#;
    assert_eq!(run(&program(trap, "")), Err(Broken::Failed));
    let lost = wat::parse_str(
        r#"(module (memory (export "memory") 1)
            (func (export "gesso_alloc") (param i32) (result i32) (i32.const -8))
            (func (export "run") (param i32 i32) (result i64) (i64.const 0)))"#,
    );
    assert_eq!(run(&lost.unwrap()), Err(Broken::Failed));
}

#[test]
fn nothing_stays_from_one_call_to_the_next() {
    let counts = r#"(global $n (mut i32) (i32.const 0))
        (func (export "run") (param i32 i32) (result i64)
            (global.set $n (i32.add (global.get $n) (i32.const 1)))
            (i32.store8 (i32.const 15) (i32.add (global.get $n) (i32.const 48)))
            (i64.const 34359738377))"#;
    let machine = Machine::read(&program(counts, r#"{"ok": 0}"#), &["run"]).unwrap();
    for _ in 0..3 {
        let n: Value = machine.call("run", &json!({}), Limits::SHORT).unwrap();
        assert_eq!(n, 1);
    }
}
