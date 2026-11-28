//! An HSQLDB file opens, browses and queries through the bridge, its types arrive as the logical
//! types SpelaionDB reads them as, and what a session wrote is in the files after the plugin ends.

mod common;

use common::{Folder, PROGRAM, connect, new_database, rows, run};
use spelaion_driver_api::{ObjectKind, Value};
use spelaion_plugin_host::Plugin;

#[tokio::test]
async fn an_hsqldb_file_opens_browses_queries_and_keeps_what_was_written() {
    let folder = Folder::new("hsqldb");
    let url = {
        let plugin = Plugin::new(PROGRAM);
        let url = new_database(&plugin, "hsqldb", &folder, "shop").await;
        let connection = connect(&plugin, "hsqldb", &url).await;
        for sql in [
            "CREATE TABLE customers (id INT PRIMARY KEY, email VARCHAR(80) NOT NULL UNIQUE)",
            "CREATE TABLE orders (id INT PRIMARY KEY, customer INT REFERENCES customers(id), \
             total DECIMAL(10, 2), placed TIMESTAMP)",
            "CREATE VIEW big AS SELECT * FROM orders WHERE total > 100",
            "INSERT INTO customers VALUES (1, 'ana@example.com')",
            "INSERT INTO orders VALUES (10, 1, 250.50, TIMESTAMP '2026-11-28 13:14:15')",
        ] {
            run(connection.as_ref(), sql).await;
        }
        // The plugin ends: HSQLDB shuts the database down with its last session.
        drop(connection);
        plugin.stop().await;
        url
    };
    assert!(folder.file("shop.script").exists());
    // Closed whole, even though its session's close and the end of the plugin's input came
    // one right after the other: HSQLDB let go of its lock.
    assert!(
        !folder.file("shop.lck").exists(),
        "HSQLDB still holds its lock"
    );

    let plugin = Plugin::new(PROGRAM);
    let connection = connect(&plugin, "hsqldb", &url).await;
    let connection = connection.as_ref();
    assert!(
        connection
            .server_version()
            .await
            .unwrap()
            .starts_with("HSQL Database Engine 2.")
    );

    let schemas = connection.list_schemas().await.unwrap();
    assert!(schemas.iter().any(|s| s.name == "PUBLIC" && !s.system));
    assert!(
        schemas
            .iter()
            .any(|s| s.name == "INFORMATION_SCHEMA" && s.system)
    );

    let objects = connection.list_objects("PUBLIC").await.unwrap();
    let names: Vec<_> = objects.iter().map(|o| (o.name.as_str(), o.kind)).collect();
    assert_eq!(
        names,
        [
            ("BIG", ObjectKind::View),
            ("CUSTOMERS", ObjectKind::Table),
            ("ORDERS", ObjectKind::Table)
        ]
    );
    let orders = connection.describe_table("PUBLIC", "ORDERS").await.unwrap();
    let columns: Vec<_> = orders
        .columns
        .iter()
        .map(|c| (c.name.as_str(), c.native_type.as_str()))
        .collect();
    assert_eq!(
        columns,
        [
            ("ID", "INTEGER"),
            ("CUSTOMER", "INTEGER"),
            ("TOTAL", "DECIMAL(10, 2)"),
            ("PLACED", "TIMESTAMP")
        ]
    );
    assert_eq!(orders.primary_key, ["ID"]);
    assert_eq!(orders.foreign_keys[0].referenced_table, "CUSTOMERS");

    let rows = rows(
        connection,
        "SELECT c.email, o.total, o.placed, TRUE, CAST(1.5 AS DOUBLE), X'00ff', DATE '2026-11-28' \
         FROM orders o JOIN customers c ON c.id = o.customer",
    )
    .await
    .unwrap();
    assert_eq!(
        rows,
        [vec![
            Value::Text("ana@example.com".into()),
            Value::Decimal("250.50".into()),
            Value::Timestamp(1_795_871_655_000_000),
            Value::Bool(true),
            Value::Float(1.5),
            Value::Bytes(vec![0, 255]),
            Value::Date(20_785),
        ]]
    );
}

/// A session closed and another opened at once on the same file, in the same plugin: the new
/// one waits for the file to be let go of (HSQLDB refuses a connection while it shuts down).
#[tokio::test]
async fn a_file_opens_again_right_after_its_last_session_closed() {
    let folder = Folder::new("hsqldb-reopen");
    let plugin = Plugin::new(PROGRAM);
    let url = new_database(&plugin, "hsqldb", &folder, "again").await;
    for round in 0..3 {
        let connection = connect(&plugin, "hsqldb", &url).await;
        if round == 0 {
            run(connection.as_ref(), "CREATE TABLE t (i INT)").await;
        }
        run(
            connection.as_ref(),
            &format!("INSERT INTO t VALUES ({round})"),
        )
        .await;
        let count = rows(connection.as_ref(), "SELECT COUNT(*) FROM t")
            .await
            .unwrap();
        assert_eq!(count, [vec![Value::Int(round + 1)]]);
        // Dropped: the core closes the session, and the next round opens the file at once.
    }
}
