//! The conformance set of SpelaionDB's plugin protocol, run against this plugin's own program
//! (ADR-042), once for each engine: it starts, speaks the protocol's version, opens sessions,
//! returns results in the order the contract says, fails without hanging, obeys a cancel while a
//! statement runs and ends when its input closes. The engines' types are their own tests'.
//!
//! The program starts the user's Java runtime: these tests need one (17 or later), as the
//! build needs a JDK.

mod common;

use common::{Folder, PROGRAM, connect, new_database, params, run};
use spelaion_plugin_host::Plugin;
use spelaion_plugin_host::conformance::{Target, assert_conforms};

/// A table of 2,500 numbers, which a statement that must run for long joins with itself.
const NUMBERS: [&str; 4] = [
    "CREATE TABLE fifty (i INT)",
    "INSERT INTO fifty WITH RECURSIVE r(i) AS (SELECT 1 FROM (VALUES (0)) UNION ALL \
     SELECT i + 1 FROM r WHERE i < 50) SELECT i FROM r",
    "CREATE TABLE numbers (i INT)",
    "INSERT INTO numbers SELECT a.i * 100 + b.i FROM fifty a, fifty b",
];

async fn conforms(engine: &str, slow: &str) {
    let folder = Folder::new(&format!("conformance-{engine}"));
    let url = {
        let plugin = Plugin::new(PROGRAM);
        let url = new_database(&plugin, engine, &folder, "db").await;
        let connection = connect(&plugin, engine, &url).await;
        for sql in NUMBERS {
            run(connection.as_ref(), sql).await;
        }
        url
    };
    let target = Target {
        program: PROGRAM.into(),
        engine: engine.into(),
        params: params(engine, &url),
        one_row: "SELECT 1 FROM (VALUES (0))".into(),
        refused: "SELECT * FROM a_table_that_is_not_there".into(),
        slow: Some(slow.into()),
    };
    assert_conforms(&target).await;
}

#[tokio::test]
async fn h2_conforms() {
    // Ten billion rows: it runs until it is cancelled.
    conforms("h2", "SELECT SUM(X) FROM SYSTEM_RANGE(1, 10000000000)").await;
}

#[tokio::test]
async fn hsqldb_conforms() {
    // 15 billion combinations, read row by row: HSQLDB stops it at the next row once cancelled.
    conforms(
        "hsqldb",
        "SELECT COUNT(*) FROM numbers a, numbers b, numbers c",
    )
    .await;
}

/// `plugin.toml` is what SpelaionDB's pin says of this plugin: it must be what the program
/// says of itself.
#[tokio::test]
async fn the_manifest_is_what_the_program_says() {
    let manifest = include_str!("../plugin.toml");
    let value = |key: &str| -> String {
        manifest
            .lines()
            .find_map(|line| line.strip_prefix(&format!("{key} = ")))
            .unwrap_or_else(|| panic!("plugin.toml has no `{key}`"))
            .trim()
            .to_string()
    };
    let plugin = Plugin::new(PROGRAM);
    let info = plugin.describe().await.expect("the program starts");

    assert_eq!(value("protocol"), format!("\"{}\"", info.protocol));
    let engines: Vec<String> = info.engines.iter().map(|e| format!("\"{e}\"")).collect();
    assert_eq!(value("engines"), format!("[{}]", engines.join(", ")));
    assert_eq!(info.plugin.name, env!("CARGO_PKG_NAME"));
    assert_eq!(info.plugin.version, env!("CARGO_PKG_VERSION"));
    // Three numbers, as SpelaionDB's `plugins.toml` wants.
    let min_app = value("min_app");
    let numbers = min_app.trim_matches('"').split('.').count();
    assert_eq!(numbers, 3, "min_app = {min_app}");
    // The launcher's own protocol, when it refuses every connection, is the same version.
    assert_eq!(
        value("protocol"),
        format!("\"{}\"", spelaion_plugin_host::VERSION)
    );
}
