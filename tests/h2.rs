//! An H2 file opens, browses and queries through the bridge (SDB-317's "done when"), each of
//! H2's types arrives as the logical type SpelaionDB reads it as, no rows are imported
//! (SpelaionDB's ADR-079, point 5), and what a session wrote is in the file after the plugin
//! ends.

mod common;

use common::{Folder, PROGRAM, connect, new_database, rows, run, text};
use spelaion_driver_api::{
    Connection, ConstraintKind, Driver, InsertTarget, NameFilter, ObjectKind, TextRows, Value,
};
use spelaion_plugin_host::Plugin;

async fn shop(plugin: &Plugin, folder: &Folder) -> (String, Box<dyn Connection>) {
    let url = new_database(plugin, "h2", folder, "shop").await;
    let connection = connect(plugin, "h2", &url).await;
    for sql in [
        "CREATE SCHEMA sales",
        "CREATE TABLE sales.customers (id INT PRIMARY KEY, email VARCHAR(80) NOT NULL UNIQUE, \
         note CHARACTER LARGE OBJECT)",
        "COMMENT ON TABLE sales.customers IS 'who buys'",
        "CREATE TABLE sales.orders (id BIGINT AUTO_INCREMENT PRIMARY KEY, customer INT NOT NULL \
         REFERENCES sales.customers(id), total NUMERIC(12, 2) DEFAULT 0, placed DATE)",
        "CREATE INDEX orders_placed ON sales.orders (placed DESC)",
        "CREATE VIEW sales.big AS SELECT * FROM sales.orders WHERE total > 100",
        "INSERT INTO sales.customers VALUES (1, 'ana@example.com', 'first'), (2, 'bo@example.com', NULL)",
        "INSERT INTO sales.orders (customer, total, placed) VALUES (1, 250.50, DATE '2026-11-28'), \
         (2, 12.00, NULL)",
    ] {
        run(connection.as_ref(), sql).await;
    }
    (url, connection)
}

#[tokio::test]
async fn an_h2_file_opens_browses_and_queries() {
    let folder = Folder::new("h2-browse");
    let plugin = Plugin::new(PROGRAM);
    let (_url, connection) = shop(&plugin, &folder).await;
    let connection = connection.as_ref();

    assert!(
        connection
            .server_version()
            .await
            .unwrap()
            .starts_with("H2 2.")
    );

    let schemas = connection.list_schemas().await.unwrap();
    let sales = schemas
        .iter()
        .find(|s| s.name == "SALES")
        .expect("SALES is listed");
    assert!(!sales.system);
    assert!(
        schemas
            .iter()
            .any(|s| s.name == "INFORMATION_SCHEMA" && s.system)
    );
    let filtered = connection
        .list_schemas_matching(&NameFilter {
            include: vec!["sal*".into()],
            exclude: vec![],
        })
        .await
        .unwrap();
    assert_eq!(
        filtered.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
        ["SALES"]
    );

    let objects = connection.list_objects("SALES").await.unwrap();
    let names: Vec<_> = objects.iter().map(|o| (o.name.as_str(), o.kind)).collect();
    assert_eq!(
        names,
        [
            ("BIG", ObjectKind::View),
            ("CUSTOMERS", ObjectKind::Table),
            ("ORDERS", ObjectKind::Table)
        ]
    );
    let customers = objects.iter().find(|o| o.name == "CUSTOMERS").unwrap();
    assert_eq!(customers.comment.as_deref(), Some("who buys"));

    let orders = connection.describe_table("SALES", "ORDERS").await.unwrap();
    let columns: Vec<_> = orders
        .columns
        .iter()
        .map(|c| (c.name.as_str(), c.native_type.as_str(), c.nullable))
        .collect();
    assert_eq!(
        columns,
        [
            ("ID", "BIGINT", false),
            ("CUSTOMER", "INTEGER", false),
            ("TOTAL", "NUMERIC(12, 2)", true),
            ("PLACED", "DATE", true),
        ]
    );
    assert_eq!(orders.columns[2].default.as_deref(), Some("0"));
    assert_eq!(orders.primary_key, ["ID"]);
    let key = &orders.foreign_keys[0];
    assert_eq!(key.columns, ["CUSTOMER"]);
    assert_eq!(
        (
            key.referenced_schema.as_str(),
            key.referenced_table.as_str()
        ),
        ("SALES", "CUSTOMERS")
    );
    assert_eq!(key.referenced_columns, ["ID"]);
    let placed = orders
        .indexes
        .iter()
        .find(|i| i.name == "ORDERS_PLACED")
        .expect("the index is listed");
    assert!(!placed.unique && !placed.primary);
    assert_eq!(
        placed.definition,
        r#"CREATE INDEX "ORDERS_PLACED" ON "SALES"."ORDERS" ("PLACED" DESC)"#
    );
    assert!(orders.indexes.iter().any(|i| i.primary));

    let customers = connection
        .describe_table("SALES", "CUSTOMERS")
        .await
        .unwrap();
    let kinds: Vec<_> = customers
        .constraints
        .iter()
        .map(|c| (c.kind, c.columns.clone()))
        .collect();
    assert!(
        kinds.contains(&(ConstraintKind::PrimaryKey, vec!["ID".to_string()])),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(ConstraintKind::Unique, vec!["EMAIL".to_string()])),
        "{kinds:?}"
    );

    let referencing = connection
        .list_referencing_keys("SALES", "CUSTOMERS")
        .await
        .unwrap();
    assert_eq!(referencing.len(), 1);
    assert_eq!(
        (
            referencing[0].table.as_str(),
            referencing[0].columns.clone()
        ),
        ("ORDERS", vec!["CUSTOMER".to_string()])
    );

    let columns = connection.list_columns("SALES").await.unwrap();
    assert!(
        columns
            .iter()
            .any(|c| c.table == "ORDERS" && c.name == "TOTAL")
    );

    let rows = rows(
        connection,
        "SELECT c.email, o.total, o.placed FROM sales.orders o JOIN \
                                 sales.customers c ON c.id = o.customer ORDER BY o.id",
    )
    .await
    .unwrap();
    assert_eq!(
        rows,
        [
            vec![
                Value::Text("ana@example.com".into()),
                Value::Decimal("250.50".into()),
                Value::Date(20_785)
            ],
            vec![
                Value::Text("bo@example.com".into()),
                Value::Decimal("12.00".into()),
                Value::Null
            ],
        ]
    );

    let error = common::rows(connection, "SELECT * FROM sales.nothing")
        .await
        .unwrap_err();
    assert!(text(&error).contains("NOTHING"), "{error}");
}

#[tokio::test]
async fn h2s_types_arrive_as_their_logical_types() {
    let folder = Folder::new("h2-types");
    let plugin = Plugin::new(PROGRAM);
    let url = new_database(&plugin, "h2", &folder, "types").await;
    let connection = connect(&plugin, "h2", &url).await;
    let values = rows(
        connection.as_ref(),
        "SELECT TRUE, CAST(7 AS TINYINT), 9007199254740993, CAST(1.5 AS DOUBLE PRECISION), \
         CAST(2.25 AS REAL), 123456789012345678901234567890.123, 'text', X'cafe', \
         DATE '2026-11-28', TIME '13:14:15.123456', TIMESTAMP '2026-11-28 13:14:15.5', \
         TIMESTAMP WITH TIME ZONE '2026-11-28 13:14:15+02:00', \
         CAST('6f9619ff-8b86-d011-b42d-00cf4fc964ff' AS UUID), JSON '{\"a\":1}', ARRAY[1, 2], \
         INTERVAL '3' DAY, CAST(NULL AS INT)",
    )
    .await
    .unwrap();
    assert_eq!(values.len(), 1);
    let row = &values[0];
    assert_eq!(row[0], Value::Bool(true));
    assert_eq!(row[1], Value::Int(7));
    assert_eq!(row[2], Value::Int(9_007_199_254_740_993));
    assert_eq!(row[3], Value::Float(1.5));
    assert_eq!(row[4], Value::Float(2.25));
    assert_eq!(
        row[5],
        Value::Decimal("123456789012345678901234567890.123".into())
    );
    assert_eq!(row[6], Value::Text("text".into()));
    assert_eq!(row[7], Value::Bytes(vec![0xca, 0xfe]));
    assert_eq!(row[8], Value::Date(20_785));
    assert_eq!(
        row[9],
        Value::Time((13 * 3600 + 14 * 60 + 15) * 1_000_000 + 123_456)
    );
    assert_eq!(row[10], Value::Timestamp(1_795_871_655_500_000));
    // 13:14:15 at +02:00 is 11:14:15 UTC.
    assert_eq!(
        row[11],
        Value::TimestampTz(1_795_871_655_000_000 - 2 * 3_600_000_000)
    );
    assert_eq!(
        row[12],
        Value::Uuid("6f9619ff-8b86-d011-b42d-00cf4fc964ff".into())
    );
    assert_eq!(row[13], Value::Json(r#"{"a":1}"#.into()));
    assert!(
        matches!(&row[14], Value::Array(a) if a.contains('1') && a.contains('2')),
        "{:?}",
        row[14]
    );
    assert!(
        matches!(&row[15], Value::Interval(i) if i.contains('3')),
        "{:?}",
        row[15]
    );
    assert_eq!(row[16], Value::Null);
}

#[tokio::test]
async fn no_rows_are_imported_and_what_a_session_wrote_is_in_the_file_after_the_plugin_ends() {
    let folder = Folder::new("h2-import");
    let url = {
        let plugin = Plugin::new(PROGRAM);
        let url = new_database(&plugin, "h2", &folder, "import").await;
        let connection = connect(&plugin, "h2", &url).await;
        run(
            connection.as_ref(),
            "CREATE TABLE people (id INT, name VARCHAR(20), born DATE)",
        )
        .await;
        // SpelaionDB reads H2 as standard SQL and imports nothing into it (ADR-079, point 5).
        assert!(!connection.capabilities().insert_rows);
        let rows = TextRows::from_rows(
            3,
            &[
                vec![
                    Some("1".into()),
                    Some("Ana".into()),
                    Some("1990-01-02".into()),
                ],
                vec![Some("2".into()), None, Some("2000-12-31".into())],
            ],
        )
        .unwrap();
        let target = InsertTarget {
            schema: "PUBLIC".into(),
            table: "PEOPLE".into(),
            columns: vec!["ID".into(), "NAME".into(), "BORN".into()],
        };
        assert!(connection.insert_rows(&target, rows).await.is_err());
        run(
            connection.as_ref(),
            "INSERT INTO people VALUES (1, 'Ana', DATE '1990-01-02'), (2, NULL, DATE '2000-12-31')",
        )
        .await;
        // The plugin ends: its sessions close and H2 writes the file.
        drop(connection);
        plugin.stop().await;
        url
    };
    assert!(
        !folder.file("import.lock.db").exists(),
        "H2 still holds its lock"
    );
    let plugin = Plugin::new(PROGRAM);
    let connection = connect(&plugin, "h2", &url).await;
    let rows = rows(
        connection.as_ref(),
        "SELECT id, name, born FROM people ORDER BY id",
    )
    .await
    .unwrap();
    assert_eq!(
        rows,
        [
            vec![Value::Int(1), Value::Text("Ana".into()), Value::Date(7306)],
            vec![Value::Int(2), Value::Null, Value::Date(11_322)],
        ]
    );
}

#[tokio::test]
async fn a_database_is_created_only_where_none_is_and_opened_only_where_one_is() {
    let folder = Folder::new("h2-create");
    let plugin = Plugin::new(PROGRAM);
    let url = new_database(&plugin, "h2", &folder, "once").await;
    assert!(folder.file("once.mv.db").exists());
    let again = plugin.driver("h2").create_database(&url).await.unwrap_err();
    assert!(text(&again).contains("already there"), "{again}");

    let missing = common::url("h2", &folder.path("missing"));
    let error = plugin
        .driver("h2")
        .connect(&common::params("h2", &missing))
        .await
        .err()
        .expect("no database is there");
    assert!(text(&error).contains("not found"), "{error}");
    assert!(
        !folder.file("missing.mv.db").exists(),
        "opening never creates one"
    );
}
