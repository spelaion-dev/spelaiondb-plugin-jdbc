//! What the tests share: the program, a database of their own, and the plugin's sessions.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use futures_util::StreamExt;
use spelaion_driver_api::{
    ConnectParams, Connection, Driver, DriverError, ExecEvent, ExecOptions, Value,
};
use spelaion_plugin_host::Plugin;

pub const PROGRAM: &str = env!("CARGO_BIN_EXE_spelaiondb-plugin-jdbc");

/// A folder of the test's own, emptied first and removed when dropped.
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new(name: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("spelaion-jdbc-{name}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Folder(path)
    }

    /// A path in the folder, with forward slashes, as a JDBC URL takes it.
    pub fn path(&self, name: &str) -> String {
        self.0.join(name).display().to_string().replace('\\', "/")
    }

    pub fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The URL the core writes for a file of `engine` at `path` (no extension).
pub fn url(engine: &str, path: &str) -> String {
    format!("jdbc:{engine}:file:{path}")
}

pub fn params(engine: &str, database: &str) -> ConnectParams {
    let user = if engine == "h2" { "sa" } else { "SA" };
    ConnectParams {
        user: user.into(),
        database: database.into(),
        ..Default::default()
    }
}

/// A new, empty database of `engine` in `folder`, created through the plugin; its URL.
pub async fn new_database(plugin: &Plugin, engine: &str, folder: &Folder, name: &str) -> String {
    let url = url(engine, &folder.path(name));
    plugin
        .driver(engine)
        .create_database(&url)
        .await
        .unwrap_or_else(|e| panic!("creating {url}: {e}"));
    url
}

pub async fn connect(plugin: &Plugin, engine: &str, url: &str) -> Box<dyn Connection> {
    plugin
        .driver(engine)
        .connect(&params(engine, url))
        .await
        .unwrap_or_else(|e| panic!("connecting to {url}: {e}"))
}

/// Every row of `sql`'s results, as values; the error if it failed.
pub async fn rows(connection: &dyn Connection, sql: &str) -> Result<Vec<Vec<Value>>, DriverError> {
    let mut events = connection.execute(sql, &ExecOptions::default()).await?;
    let mut columns = None;
    let mut out = Vec::new();
    while let Some(event) = events.next().await {
        match event? {
            ExecEvent::Columns(schema) => columns = Some(schema),
            ExecEvent::Batch(batch) => {
                let schema = columns.as_ref().expect("columns before rows");
                for row in 0..batch.num_rows() {
                    out.push(
                        schema
                            .columns
                            .iter()
                            .enumerate()
                            .map(|(i, c)| {
                                Value::from_array(batch.column(i).as_ref(), row, c.logical)
                                    .expect("the column's Arrow type is its logical type's")
                            })
                            .collect(),
                    );
                }
            }
            ExecEvent::Notice(_) | ExecEvent::Done { .. } => {}
        }
    }
    Ok(out)
}

/// Runs statements that must succeed.
pub async fn run(connection: &dyn Connection, sql: &str) {
    rows(connection, sql)
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"));
}

/// The text of a refusal, for asserting on.
pub fn text(error: &DriverError) -> String {
    error.to_string()
}

pub fn exists(path: &Path) -> bool {
    path.exists()
}

/// The drivers' own jars, as published: what the bridge's barriers are checked against.
pub const STOCK_H2: &str = env!("SPELAION_STOCK_H2_JAR");
pub const STOCK_HSQLDB: &str = env!("SPELAION_STOCK_HSQLDB_JAR");
/// The bridge's jar, as the launcher carries it.
pub const BRIDGE: &str = env!("SPELAION_BRIDGE_JAR");

/// The JDK's `java`, next to the `javac` the build used.
pub fn java() -> PathBuf {
    let javac = Path::new(env!("SPELAION_JAVAC"));
    let name = if cfg!(windows) { "java.exe" } else { "java" };
    match javac.parent() {
        Some(bin) if !bin.as_os_str().is_empty() => bin.join(name),
        _ => PathBuf::from(name),
    }
}

/// `tests/probe` compiled against the stock drivers, once per test program.
pub fn probe_classes() -> PathBuf {
    static CLASSES: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    CLASSES
        .get_or_init(|| {
            let out =
                std::env::temp_dir().join(format!("spelaion-jdbc-probe-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&out);
            std::fs::create_dir_all(&out).unwrap();
            let sources = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/probe");
            let mut command = std::process::Command::new(env!("SPELAION_JAVAC"));
            command
                .args(["--release", "17", "-nowarn", "-d"])
                .arg(&out)
                .arg("-cp")
                .arg(classpath(&[STOCK_H2, STOCK_HSQLDB]));
            for entry in std::fs::read_dir(&sources).unwrap() {
                command.arg(entry.unwrap().path());
            }
            let output = command.output().expect("javac starts");
            assert!(
                output.status.success(),
                "the probe does not compile: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            out
        })
        .clone()
}

pub fn classpath(parts: &[&str]) -> String {
    parts.join(if cfg!(windows) { ";" } else { ":" })
}

/// Runs the probe on `url` with `jar` (the bridge's, or a stock driver) and the canaries on the
/// class path, the JVM given `properties`; the canaries sing into `canaries`. Its report.
pub fn probe(
    jar: &str,
    properties: &[&str],
    canaries: &Path,
    url: &str,
    statements: &[&str],
) -> String {
    let classes = probe_classes();
    let output = std::process::Command::new(java())
        .args(properties)
        .arg(format!("-Dcanary.dir={}", canaries.display()))
        .arg("-cp")
        .arg(classpath(&[jar, &classes.display().to_string()]))
        .arg("Probe")
        .arg(url)
        .args(statements)
        .output()
        .expect("java starts");
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// The JVM settings the launcher starts the bridge with (src/launch.rs).
pub const BRIDGE_PROPERTIES: [&str; 3] = [
    "-Dh2.allowedClasses=",
    "-Dhsqldb.method_class_names=",
    "-Dtextdb.allow_full_path=false",
];

/// What sang in `canaries`, sorted.
pub fn sung(canaries: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(canaries)
        .map(|entries| {
            entries
                .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned()))
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

pub fn silence(canaries: &Path) {
    let _ = std::fs::remove_dir_all(canaries);
    std::fs::create_dir_all(canaries).unwrap();
}
