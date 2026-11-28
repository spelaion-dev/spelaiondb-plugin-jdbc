//! Without a Java runtime the plugin still starts and speaks the protocol, and every connection
//! fails saying what is missing: what SpelaionDB's connection test shows (ADR-032, ADR-059).
//!
//! Only on Windows, where a program started with an empty environment finds no install folder;
//! elsewhere the usual folders are fixed paths, and a machine with Java has one there.

#![cfg(windows)]

use std::io::{Read, Write};
use std::process::{Command, Stdio};

const PROGRAM: &str = env!("CARGO_BIN_EXE_spelaiondb-plugin-jdbc");

fn send(stdin: &mut impl Write, json: &str) {
    let length = (json.len() + 1) as u32;
    stdin.write_all(&length.to_le_bytes()).unwrap();
    stdin.write_all(&[1]).unwrap();
    stdin.write_all(json.as_bytes()).unwrap();
    stdin.flush().unwrap();
}

fn receive(stdout: &mut impl Read) -> String {
    let mut head = [0u8; 5];
    stdout.read_exact(&mut head).unwrap();
    let length = u32::from_le_bytes([head[0], head[1], head[2], head[3]]) as usize;
    let mut body = vec![0u8; length - 1];
    stdout.read_exact(&mut body).unwrap();
    String::from_utf8(body).unwrap()
}

#[test]
fn without_java_every_connection_says_what_is_missing() {
    let mut child = Command::new(PROGRAM)
        .env_clear()
        // Where the jar would go, were there a runtime: never reached.
        .env("LOCALAPPDATA", std::env::temp_dir())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();

    send(
        &mut stdin,
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocols":[{"major":1,"minor":4}],"host":{"name":"test","version":"0"}}}"#,
    );
    let initialized = receive(&mut stdout);
    assert!(
        initialized.contains(r#""engines":["h2","hsqldb"]"#),
        "{initialized}"
    );

    send(
        &mut stdin,
        r#"{"jsonrpc":"2.0","id":2,"method":"connect","params":{"session":1,"engine":"h2","host":"","port":0,"user":"sa","database":"jdbc:h2:file:C:/x","tls":"disable"}}"#,
    );
    let refused = receive(&mut stdout);
    assert!(refused.contains(r#""kind":"connection""#), "{refused}");
    assert!(refused.contains("needs a Java runtime"), "{refused}");

    drop(stdin);
    assert!(child.wait().unwrap().success());
}
