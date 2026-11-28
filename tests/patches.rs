//! The bridge's barriers against code a database file names by class, tried with canaries: Java
//! classes that leave a file behind when they load, are made or run (`tests/probe`). Each file is
//! written with the driver as published, which runs the canaries (the control: the file really
//! would run code), then opened and used with the bridge's jar and the settings the launcher
//! gives it, which must run none of them.

mod common;

use common::{
    BRIDGE, BRIDGE_PROPERTIES, Folder, STOCK_H2, STOCK_HSQLDB, probe, silence, sung, url,
};

#[test]
fn h2_triggers_and_functions_named_by_class_never_run_in_the_bridge() {
    let folder = Folder::new("patch-h2");
    let canaries = folder.file("canaries");
    silence(&canaries);
    let url = url("h2", &folder.path("db"));

    let made = probe(
        STOCK_H2,
        &[],
        &canaries,
        &url,
        &[
            "CREATE TABLE t (i INT)",
            "CREATE TRIGGER trg BEFORE INSERT ON t FOR EACH ROW CALL \"CanaryH2Trigger\"",
            "CREATE ALIAS sing FOR \"Canary.function\"",
            "CREATE VIEW v AS SELECT sing() AS x",
            "CREATE AGGREGATE agg FOR \"CanaryAggregate\"",
        ],
    );
    assert!(
        !made.contains("refused") && !made.contains("not opened"),
        "{made}"
    );
    assert!(
        sung(&canaries).contains(&"h2-trigger-loaded".to_string()),
        "{made}"
    );

    let uses = [
        "INSERT INTO t VALUES (1)",
        "SELECT sing()",
        "SELECT * FROM v",
        "SELECT agg(i) FROM t",
    ];
    silence(&canaries);
    let bridge = probe(BRIDGE, &BRIDGE_PROPERTIES, &canaries, &url, &uses);
    assert_eq!(
        sung(&canaries),
        Vec::<String>::new(),
        "the bridge ran code: {bridge}"
    );
    assert!(bridge.contains("refused: SELECT sing()"), "{bridge}");

    // The control: H2 as published runs every one of them from the same file.
    silence(&canaries);
    let stock = probe(STOCK_H2, &[], &canaries, &url, &uses);
    let sang = sung(&canaries);
    for canary in [
        "function",
        "h2-aggregate-added",
        "h2-trigger-fired",
        "h2-trigger-loaded",
    ] {
        assert!(
            sang.contains(&canary.to_string()),
            "{canary} did not sing: {stock}"
        );
    }
}

#[test]
fn hsqldb_triggers_named_by_class_are_never_loaded_in_the_bridge() {
    let folder = Folder::new("patch-hsqldb-trigger");
    let canaries = folder.file("canaries");
    silence(&canaries);
    let url = format!("{};shutdown=true", url("hsqldb", &folder.path("db")));

    let made = probe(
        STOCK_HSQLDB,
        &[],
        &canaries,
        &url,
        &[
            "CREATE TABLE t (i INT)",
            "CREATE TRIGGER trg BEFORE INSERT ON t FOR EACH ROW CALL \"CanaryHsqlTrigger\"",
        ],
    );
    assert!(
        !made.contains("refused") && !made.contains("not opened"),
        "{made}"
    );
    assert!(
        sung(&canaries).contains(&"hsqldb-trigger-made".to_string()),
        "{made}"
    );

    let uses = ["INSERT INTO t VALUES (1)", "SELECT * FROM t"];
    silence(&canaries);
    let bridge = probe(BRIDGE, &BRIDGE_PROPERTIES, &canaries, &url, &uses);
    assert_eq!(
        sung(&canaries),
        Vec::<String>::new(),
        "the bridge ran code: {bridge}"
    );
    assert!(
        bridge.contains("ok: INSERT INTO t VALUES (1)"),
        "the table still works: {bridge}"
    );

    silence(&canaries);
    let stock = probe(STOCK_HSQLDB, &[], &canaries, &url, &uses);
    let sang = sung(&canaries);
    for canary in [
        "hsqldb-trigger-fired",
        "hsqldb-trigger-loaded",
        "hsqldb-trigger-made",
    ] {
        assert!(
            sang.contains(&canary.to_string()),
            "{canary} did not sing: {stock}"
        );
    }
}

#[test]
fn hsqldb_java_routines_never_run_in_the_bridge() {
    let folder = Folder::new("patch-hsqldb-routine");
    let canaries = folder.file("canaries");
    silence(&canaries);
    let url = format!("{};shutdown=true", url("hsqldb", &folder.path("db")));
    // HSQLDB as published runs the routine where its system property allows the class: the
    // file is written by a JVM that allowed it, as someone could write one to send.
    let allowed = ["-Dhsqldb.method_class_names=Canary.*"];

    let made = probe(
        STOCK_HSQLDB,
        &allowed,
        &canaries,
        &url,
        &[
            "CREATE FUNCTION sing() RETURNS VARCHAR(10) LANGUAGE JAVA NO SQL \
         EXTERNAL NAME 'CLASSPATH:Canary.function'",
            "CREATE VIEW v AS SELECT sing() AS x FROM (VALUES (0))",
        ],
    );
    assert!(
        !made.contains("refused") && !made.contains("not opened"),
        "{made}"
    );

    let uses = ["SELECT sing() FROM (VALUES (0))", "SELECT * FROM v"];
    silence(&canaries);
    let bridge = probe(BRIDGE, &BRIDGE_PROPERTIES, &canaries, &url, &uses);
    assert_eq!(
        sung(&canaries),
        Vec::<String>::new(),
        "the bridge ran code: {bridge}"
    );

    silence(&canaries);
    let stock = probe(STOCK_HSQLDB, &allowed, &canaries, &url, &uses);
    assert!(sung(&canaries).contains(&"function".to_string()), "{stock}");
}
