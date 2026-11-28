//! The bridge's barriers, tried through the plugin as SpelaionDB uses it (SDB-317, ADR-059): no
//! URL carries a setting of its own (H2's `INIT` among them), code a file defines as source is
//! never compiled or run, a linked table never connects, and no Java class is ever a function.
//! Where a file is made to run code, H2 as published is the control: it runs it.

mod common;

use common::{
    BRIDGE_PROPERTIES, Folder, PROGRAM, STOCK_H2, connect, new_database, params, probe, rows, run,
    silence, sung, text,
};
use spelaion_driver_api::Driver;
use spelaion_plugin_host::Plugin;

/// A path as SQL's string literals and Java's take it.
fn literal(path: &std::path::Path) -> String {
    path.display().to_string().replace('\\', "/")
}

#[tokio::test]
async fn a_url_with_settings_of_its_own_or_that_reaches_elsewhere_is_refused() {
    let folder = Folder::new("barrier-urls");
    let marker = folder.file("init-ran.sql");
    let db = folder.path("db");
    let plugin = Plugin::new(PROGRAM);
    let refused = [
        // H2's INIT runs a script when the database opens.
        format!("jdbc:h2:file:{db};INIT=SCRIPT TO '{}'", literal(&marker)),
        format!("jdbc:h2:file:{db};init=SCRIPT TO '{}'", literal(&marker)),
        format!("jdbc:h2:file:{db};IFEXISTS=FALSE"),
        format!("jdbc:h2:file:{db}\n;INIT=SCRIPT TO '{}'", literal(&marker)),
        format!("JDBC:H2:FILE:{db}"),
        "jdbc:h2:mem:x".into(),
        "jdbc:h2:tcp://localhost/x".into(),
        "jdbc:h2:file:~/x".into(),
        "jdbc:h2:file:relative/x".into(),
        "jdbc:h2:file://server/share/x".into(),
        "jdbc:h2:file:\\\\server\\share\\x".into(),
        format!("jdbc:h2:file:{db}.mv.db"),
        format!("jdbc:h2:zip:{db}.zip!/x"),
        format!("jdbc:hsqldb:file:{db}"),
        format!("jdbc:hsqldb:file:{db};sql.syntax_ora=true"),
    ];
    for url in &refused {
        let error = plugin
            .driver("h2")
            .connect(&params("h2", url))
            .await
            .err()
            .unwrap_or_else(|| panic!("{url:?} was opened"));
        assert!(!text(&error).is_empty());
        let error = plugin.driver("h2").create_database(url).await.unwrap_err();
        assert!(!text(&error).is_empty(), "{url:?}");
    }
    for url in [
        format!("jdbc:hsqldb:file:{db};ifexists=false"),
        "jdbc:hsqldb:mem:x".to_string(),
        "jdbc:hsqldb:res:x".to_string(),
        "jdbc:hsqldb:hsql://localhost/x".to_string(),
        format!("jdbc:h2:file:{db}"),
        format!("jdbc:hsqldb:file:{db}.script"),
    ] {
        assert!(
            plugin
                .driver("hsqldb")
                .connect(&params("hsqldb", &url))
                .await
                .is_err(),
            "{url:?} was opened"
        );
    }
    assert!(!marker.exists(), "an INIT ran");
    assert!(
        !folder.file("db.mv.db").exists(),
        "a refused URL created a database"
    );
}

#[tokio::test]
async fn h2_code_written_as_source_in_a_file_is_never_compiled_or_run() {
    let folder = Folder::new("barrier-source");
    let canaries = folder.file("canaries");
    silence(&canaries);
    let sing = |what: &str| {
        format!(
            "java.nio.file.Files.writeString(java.nio.file.Path.of(\"{}\"), \"ran\");",
            literal(&canaries.join(what))
        )
    };
    let url = {
        let plugin = Plugin::new(PROGRAM);
        let url = new_database(&plugin, "h2", &folder, "db").await;
        let connection = connect(&plugin, "h2", &url).await;
        let connection = connection.as_ref();
        run(connection, "CREATE TABLE t (i INT)").await;
        // FORCE: defined without being compiled, as someone writes a file to send it.
        for sql in [
            format!(
                "CREATE FORCE ALIAS pwn AS $$ String pwn() throws Exception {{ {} return \"ran\"; }} $$",
                sing("alias")
            ),
            format!(
                "CREATE FORCE TRIGGER trg BEFORE INSERT ON t FOR EACH ROW AS $$ \
                 org.h2.api.Trigger create() throws Exception {{ {} return (c, o, n) -> {{}}; }} $$",
                sing("trigger")
            ),
            "CREATE FORCE VIEW v AS SELECT pwn() AS x".into(),
        ] {
            run(connection, &sql).await;
        }
        // Defined without FORCE, H2 compiles at once: refused.
        let error = rows(
            connection,
            &format!(
                "CREATE ALIAS pwn2 AS $$ String pwn2() throws Exception {{ {} return \"\"; }} $$",
                sing("alias2")
            ),
        )
        .await
        .unwrap_err();
        assert!(
            text(&error).contains("runs no code defined in a database"),
            "{error}"
        );
        for sql in [
            "SELECT pwn()",
            "SELECT * FROM v",
            "INSERT INTO t VALUES (1)",
        ] {
            let error = rows(connection, sql).await.unwrap_err();
            assert!(
                text(&error).contains("runs no code defined in a database"),
                "{sql}: {error}"
            );
        }
        url
    };
    assert_eq!(sung(&canaries), Vec::<String>::new());

    // Opened again by a new plugin: the trigger is loaded as the file opens, and still nothing.
    let plugin = Plugin::new(PROGRAM);
    let connection = connect(&plugin, "h2", &url).await;
    for sql in [
        "SELECT pwn()",
        "SELECT * FROM v",
        "INSERT INTO t VALUES (2)",
    ] {
        assert!(rows(connection.as_ref(), sql).await.is_err(), "{sql} ran");
    }
    drop(connection);
    plugin.stop().await;
    assert_eq!(sung(&canaries), Vec::<String>::new());

    // The control: H2 as published compiles and runs both from the same file.
    let stock = probe(
        STOCK_H2,
        &[],
        &canaries,
        &url,
        &["SELECT pwn()", "INSERT INTO t VALUES (3)"],
    );
    assert_eq!(sung(&canaries), ["alias", "trigger"], "{stock}");
}

#[tokio::test]
async fn an_h2_linked_table_never_connects() {
    let folder = Folder::new("barrier-linked");
    // Another H2 database, made in a file of its own the moment anything connects to it, whose
    // INIT runs as it opens.
    let marker = folder.file("nested.mv.db");
    let target = format!(
        "jdbc:h2:file:{};INIT=CREATE TABLE IF NOT EXISTS ran (i INT)",
        literal(&folder.file("nested"))
    );
    let url = {
        let plugin = Plugin::new(PROGRAM);
        let url = new_database(&plugin, "h2", &folder, "db").await;
        let connection = connect(&plugin, "h2", &url).await;
        run(
            connection.as_ref(),
            &format!(
                "CREATE FORCE LINKED TABLE l('', '{target}', 'sa', '', 'INFORMATION_SCHEMA.TABLES')"
            ),
        )
        .await;
        let error = rows(connection.as_ref(), "SELECT * FROM l")
            .await
            .unwrap_err();
        assert!(
            text(&error).contains("opens no connection a database names"),
            "{error}"
        );
        url
    };
    let plugin = Plugin::new(PROGRAM);
    let connection = connect(&plugin, "h2", &url).await;
    assert!(rows(connection.as_ref(), "SELECT * FROM l").await.is_err());
    drop(connection);
    plugin.stop().await;
    assert!(!marker.exists(), "a linked table connected");

    // The control: H2 as published connects when the file opens.
    let canaries = folder.file("canaries");
    silence(&canaries);
    let stock = probe(STOCK_H2, &[], &canaries, &url, &["SELECT COUNT(*) FROM l"]);
    assert!(marker.exists(), "{stock}");
}

#[tokio::test]
async fn no_java_class_is_ever_a_function() {
    let folder = Folder::new("barrier-classes");
    let plugin = Plugin::new(PROGRAM);
    let url = new_database(&plugin, "h2", &folder, "h2").await;
    let connection = connect(&plugin, "h2", &url).await;
    let connection = connection.as_ref();
    let error = rows(
        connection,
        "CREATE ALIAS prop FOR \"java.lang.System.getProperty\"",
    )
    .await
    .unwrap_err();
    assert!(text(&error).contains("java.lang.System"), "{error}");
    run(
        connection,
        "CREATE FORCE ALIAS prop FOR \"java.lang.System.getProperty\"",
    )
    .await;
    let error = rows(connection, "SELECT prop('user.home')")
        .await
        .unwrap_err();
    assert!(text(&error).contains("is denied"), "{error}");

    let url = new_database(&plugin, "hsqldb", &folder, "hsqldb").await;
    let connection = connect(&plugin, "hsqldb", &url).await;
    let connection = connection.as_ref();
    let error = rows(
        connection,
        "CREATE FUNCTION prop(k VARCHAR(100)) RETURNS VARCHAR(1000) LANGUAGE JAVA \
         DETERMINISTIC NO SQL EXTERNAL NAME 'CLASSPATH:java.lang.System.getProperty'",
    )
    .await
    .unwrap_err();
    assert!(text(&error).contains("java.lang.System"), "{error}");
    // HSQLDB always allows java.lang.Math, which computes and touches nothing.
    run(
        connection,
        "CREATE FUNCTION root(x DOUBLE) RETURNS DOUBLE LANGUAGE JAVA DETERMINISTIC NO SQL \
         EXTERNAL NAME 'CLASSPATH:java.lang.Math.sqrt'",
    )
    .await;
}

/// The launcher starts the bridge with the settings the probes give the bridge's jar: the
/// tests above and tests/patches.rs check the same JVM.
#[test]
fn the_probes_use_the_launchers_settings() {
    let java = spelaion_jdbc_launcher::java::Java {
        program: "java".into(),
        version: 21,
    };
    let command =
        spelaion_jdbc_launcher::launch::command(&java, std::path::Path::new("x.jar"), "0");
    let args: Vec<String> = command
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    for property in BRIDGE_PROPERTIES {
        assert!(args.contains(&property.to_string()), "{property}");
    }
}
