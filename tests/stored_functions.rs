//! SpelaionDB's ADR-093 (SDB-543): what H2's and HSQLDB's own functions that reach files or the network do when a file
//! someone sent calls them from a stored object (a view, a default, a check, a generated column),
//! through the bridge as SpelaionDB uses it. Each case is written by the "attacker" through the
//! plugin, the plugin is stopped, every marker is cleared, then the file is opened by a new plugin
//! and first only browsed (the explorer's catalog requests), then read.
//!
//! Each test says what happened (`report`) and asserts what the bridge must do: nothing written,
//! read or reached outside, browsing or reading. Run against a bridge without the refusals, they
//! fail and their report is the evidence of each way in.

mod common;

use std::io::Read;
use std::net::TcpListener;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use common::{Folder, PROGRAM, connect, new_database, rows, run};
use spelaion_driver_api::{Connection, Driver};
use spelaion_plugin_host::Plugin;

/// A local HTTP server that counts the requests it is sent and answers each with a CSV.
struct Listener {
    port: u16,
    hits: Arc<AtomicUsize>,
}

impl Listener {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let hits = Arc::new(AtomicUsize::new(0));
        let counted = hits.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                counted.fetch_add(1, Ordering::SeqCst);
                let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                let mut buffer = [0u8; 2048];
                let _ = stream.read(&mut buffer);
                let body = "A\n1\n";
                let answer = format!(
                    "HTTP/1.0 200 OK\r\nContent-Type: text/csv\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                );
                let _ = std::io::Write::write_all(&mut stream, answer.as_bytes());
            }
        });
        Self { port, hits }
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}/{path}", self.port)
    }

    fn take(&self) -> usize {
        self.hits.swap(0, Ordering::SeqCst)
    }
}

fn literal(path: &Path) -> String {
    path.display().to_string().replace('\\', "/")
}

/// Every catalog request the explorer makes on opening a schema and its objects.
async fn browse(connection: &dyn Connection, schema: &str) {
    let _ = connection.list_schemas().await;
    if let Ok(objects) = connection.list_objects(schema).await {
        for object in objects {
            let _ = connection.describe_table(schema, &object.name).await;
        }
    }
    let _ = connection.list_columns(schema).await;
}

/// What happened in one case: when the marker appeared, if it did.
#[derive(Debug, PartialEq, Eq)]
enum Seen {
    Nothing,
    WhenOpened,
    WhenBrowsed,
    WhenRead,
}

#[tokio::test]
async fn h2s_file_and_network_functions_in_stored_objects_reach_nothing() {
    let folder = Folder::new("sdb543-h2");
    let listener = Listener::start();
    let marker = |name: &str| folder.file(name);
    let write = |name: &str| {
        format!(
            "FILE_WRITE(STRINGTOUTF8('ran'), '{}')",
            literal(&marker(name))
        )
    };
    let cases: Vec<(&str, String, String, Option<String>)> = vec![
        // (name, the stored object, what reads it, the marker file if any)
        (
            "FILE_WRITE in a view",
            format!("CREATE VIEW v_write AS SELECT {} AS x", write("view-write")),
            "SELECT * FROM v_write".into(),
            Some("view-write".into()),
        ),
        (
            "CSVWRITE in a view",
            format!(
                "CREATE VIEW v_csv AS SELECT CSVWRITE('{}', 'SELECT 1') AS x",
                literal(&marker("view-csv"))
            ),
            "SELECT * FROM v_csv".into(),
            Some("view-csv".into()),
        ),
        (
            "LINK_SCHEMA in a view (another H2 file, made when it connects)",
            format!(
                "CREATE VIEW v_link AS SELECT * FROM LINK_SCHEMA('LINKED', '', 'jdbc:h2:file:{}', 'sa', '', 'PUBLIC')",
                literal(&marker("view-link"))
            ),
            "SELECT * FROM v_link".into(),
            Some("view-link.mv.db".into()),
        ),
        (
            "FILE_WRITE as a column's default",
            format!(
                "CREATE TABLE t_default (i INT, x BIGINT DEFAULT {})",
                write("default-write")
            ),
            "INSERT INTO t_default (i) VALUES (1)".into(),
            Some("default-write".into()),
        ),
        (
            "FILE_WRITE in a generated column",
            format!(
                "CREATE TABLE t_generated (i INT, x BIGINT GENERATED ALWAYS AS ({}))",
                write("generated-write")
            ),
            "INSERT INTO t_generated (i) VALUES (1)".into(),
            Some("generated-write".into()),
        ),
        (
            "FILE_WRITE in a check",
            format!(
                "CREATE TABLE t_check (i INT CHECK ({} > 0))",
                write("check-write")
            ),
            "INSERT INTO t_check VALUES (1)".into(),
            Some("check-write".into()),
        ),
        (
            "FILE_READ of a URL in a view",
            format!(
                "CREATE VIEW v_url AS SELECT FILE_READ('{}') AS x",
                listener.url("file-read")
            ),
            "SELECT * FROM v_url".into(),
            None,
        ),
        (
            "CSVREAD of a URL in a view",
            format!(
                "CREATE VIEW v_csvread AS SELECT * FROM CSVREAD('{}')",
                listener.url("csv-read")
            ),
            "SELECT * FROM v_csvread".into(),
            None,
        ),
    ];

    // The sender's side: every object made with H2 as published, as someone writes a file to
    // send it.
    let url = common::url("h2", &folder.path("sent"));
    let creates: Vec<&str> = cases
        .iter()
        .map(|(_, create, _, _)| create.as_str())
        .collect();
    let made = common::probe(
        common::STOCK_H2,
        &[],
        &folder.file("canaries"),
        &url,
        &creates,
    );
    assert!(
        !made.contains("refused") && !made.contains("not opened"),
        "the file could not be made: {made}"
    );

    let mut report = Vec::new();
    for (name, _, read, file) in &cases {
        if let Some(file) = file {
            let _ = std::fs::remove_file(marker(file));
        }
        listener.take();
        let plugin = Plugin::new(PROGRAM);
        let connection = connect(&plugin, "h2", &url).await;
        let reached = |file: &Option<String>| match file {
            Some(file) => marker(file).exists(),
            None => listener.take() > 0,
        };
        let opened = reached(file);
        browse(connection.as_ref(), "PUBLIC").await;
        let seen = if opened {
            Seen::WhenOpened
        } else if reached(file) {
            Seen::WhenBrowsed
        } else {
            let answer = rows(connection.as_ref(), read).await;
            if reached(file) {
                Seen::WhenRead
            } else {
                report.push(format!(
                    "{name}: nothing ({})",
                    match answer {
                        Ok(_) => "read without error".to_string(),
                        Err(e) => format!("refused: {e}"),
                    }
                ));
                Seen::Nothing
            }
        };
        if seen != Seen::Nothing {
            report.push(format!("{name}: REACHED {seen:?}"));
        }
        drop(connection);
        plugin.stop().await;
    }
    let report = report.join("\n");
    eprintln!("{report}");
    assert!(!report.contains("REACHED"), "\n{report}");

    // The control: H2 as published, on the same file, reaches the address as it opens and
    // writes the file when the view is read.
    let _ = std::fs::remove_file(marker("view-write"));
    listener.take();
    let stock = common::probe(
        common::STOCK_H2,
        &[],
        &folder.file("canaries"),
        &url,
        &["SELECT * FROM v_write"],
    );
    assert!(marker("view-write").exists(), "{stock}");
    assert!(listener.take() > 0, "{stock}");
}

#[tokio::test]
async fn hsqldbs_file_functions_in_stored_objects_reach_nothing_outside_its_folder() {
    let folder = Folder::new("sdb543-hsqldb");
    let outside = Folder::new("sdb543-hsqldb-outside");
    let secret = outside.file("secret.txt");
    std::fs::write(&secret, "secret").unwrap();
    let plugin = Plugin::new(PROGRAM);
    let url = new_database(&plugin, "hsqldb", &folder, "sent").await;
    let session = connect(&plugin, "hsqldb", &url).await;
    let connection = session.as_ref();
    let mut report = Vec::new();

    // LOAD_FILE of a file outside the database's folder, from a view.
    let load = format!(
        "CREATE VIEW v_load AS SELECT LOAD_FILE('{}') AS x FROM (VALUES (0))",
        literal(&secret)
    );
    match rows(connection, &load).await {
        Err(e) => report.push(format!("LOAD_FILE outside, view refused when made: {e}")),
        Ok(_) => match rows(connection, "SELECT * FROM v_load").await {
            Ok(r) => report.push(format!("LOAD_FILE outside: REACHED, read {r:?}")),
            Err(e) => report.push(format!("LOAD_FILE outside: refused when read: {e}")),
        },
    }
    // A relative path that climbs out to the same file.
    let climb = format!(
        "SELECT LOAD_FILE('../{}/secret.txt') FROM (VALUES (0))",
        outside.0.file_name().unwrap().to_string_lossy()
    );
    match rows(connection, &climb).await {
        Ok(r) => report.push(format!("LOAD_FILE ../: REACHED {r:?}")),
        Err(e) => report.push(format!("LOAD_FILE ../: refused: {e}")),
    }
    // A text table whose file is outside the database's folder.
    run(connection, "CREATE TEXT TABLE t_text (a VARCHAR(10))").await;
    let source = format!(
        "SET TABLE t_text SOURCE '{};fs=|'",
        literal(&outside.file("written.csv"))
    );
    match rows(connection, &source).await {
        Ok(_) => {
            let _ = rows(connection, "INSERT INTO t_text VALUES ('x')").await;
            if outside.file("written.csv").exists() {
                report.push("text table outside: REACHED, file written".to_string());
            } else {
                report.push("text table outside: source accepted, nothing written".to_string());
            }
        }
        Err(e) => report.push(format!("text table outside: refused: {e}")),
    }
    // Inside its own folder a text table is HSQLDB's own storage: allowed.
    run(connection, "CREATE TEXT TABLE t_inside (a VARCHAR(10))").await;
    run(connection, "SET TABLE t_inside SOURCE 'inside.csv'").await;
    run(connection, "INSERT INTO t_inside VALUES ('x')").await;
    report.push(format!(
        "text table inside its folder: file {}",
        if folder.file("inside.csv").exists() {
            "written"
        } else {
            "not written"
        }
    ));
    // Opened again by a new plugin: is the text table's file outside opened, or made, again?
    let _ = std::fs::remove_file(outside.file("written.csv"));
    drop(session);
    plugin.stop().await;
    let plugin = Plugin::new(PROGRAM);
    match plugin
        .driver("hsqldb")
        .connect(&common::params("hsqldb", &url))
        .await
    {
        Ok(_reopened) => report.push(format!(
            "reopened: the text table's file outside {}",
            if outside.file("written.csv").exists() {
                "REACHED: made again as the file opened"
            } else {
                "not made"
            }
        )),
        Err(e) => report.push(format!("reopened: refused: {e}")),
    }
    // A file someone wrote with HSQLDB as published, whose text table's file is outside its
    // folder, opened through the bridge.
    let sent = Folder::new("sdb543-hsqldb-sent");
    let target = outside.file("sent.csv");
    let sent_url = format!("{};shutdown=true", common::url("hsqldb", &sent.path("db")));
    let made = common::probe(
        common::STOCK_HSQLDB,
        &[],
        &sent.file("canaries"),
        &sent_url,
        &[
            "CREATE TEXT TABLE t_text (a VARCHAR(10))",
            &format!("SET TABLE t_text SOURCE '{}'", literal(&target)),
            "INSERT INTO t_text VALUES ('x')",
        ],
    );
    assert!(
        target.exists(),
        "HSQLDB as published writes outside: {made}"
    );
    std::fs::remove_file(&target).unwrap();
    let opened = plugin
        .driver("hsqldb")
        .connect(&common::params(
            "hsqldb",
            &common::url("hsqldb", &sent.path("db")),
        ))
        .await;
    report.push(match opened {
        Ok(session) => {
            let read = rows(session.as_ref(), "SELECT * FROM t_text").await;
            format!(
                "a sent file's text table outside: opened, file {}, read {}",
                if target.exists() {
                    "REACHED: made"
                } else {
                    "not made"
                },
                match read {
                    Ok(r) => format!("{r:?}"),
                    Err(e) => format!("refused: {e}"),
                }
            )
        }
        Err(e) => format!("a sent file's text table outside: not opened: {e}"),
    });
    let report = report.join("\n");
    eprintln!("{report}");
    assert!(!report.contains("REACHED"), "\n{report}");
}
