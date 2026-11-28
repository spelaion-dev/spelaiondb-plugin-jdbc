//! Builds the bridge's jar, which the launcher carries inside itself (SpelaionDB's ADR-059: the
//! pin of the launcher covers the bridge's code).
//!
//! 1. Downloads the jars `java/deps.lock` names from Maven Central, each refused unless it has
//!    the SHA-256 written there, into this build's own folder (once).
//! 2. Compiles `java/bridge` and `java/patches` with a JDK's `javac` (17 or later), for Java 17.
//! 3. Writes one jar: the bridge's classes, the patched classes in place of the drivers' own,
//!    and every dependency's classes, without their signatures, their `module-info` or their
//!    `java.sql.Driver` service files (no driver is found through `DriverManager`: a database
//!    cannot name one to be loaded), with each dependency's licence
//!    and notice kept under `META-INF/licenses/`. Entries are sorted and dated 1980, so the same
//!    inputs give the same jar.
//! 4. Tells the launcher where the jar is and its SHA-256.
//!
//! The JDK is found through `SPELAION_JDK`, `JAVA_HOME`, any `JAVA_HOME_<version>_<arch>`
//! (GitHub's runners set those) and `javac` on `PATH`, the first of version 17 or later.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipArchive, ZipWriter};

const MAVEN: &str = "https://repo1.maven.org/maven2/";
const MAIN_CLASS: &str = "dev.spelaion.jdbc.Main";
const LOWEST_JDK: u32 = 17;

fn main() {
    println!("cargo:rerun-if-changed=java");
    println!("cargo:rerun-if-changed=build.rs");
    for variable in ["SPELAION_JDK", "JAVA_HOME", "PATH"] {
        println!("cargo:rerun-if-env-changed={variable}");
    }
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets it"));
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets it"));

    let deps = download(&root.join("java/deps.lock"), &out.join("deps"));
    let javac = javac();
    let classes = compile(&javac, &root, &out, &deps);
    let jar = out.join("bridge.jar");
    assemble(&classes, &deps, &jar);

    let bytes = fs::read(&jar).expect("the jar was just written");
    let hash = hex(&Sha256::digest(&bytes));
    println!("cargo:rustc-env=SPELAION_BRIDGE_JAR={}", jar.display());
    println!("cargo:rustc-env=SPELAION_BRIDGE_JAR_SHA256={hash}");
    // For the tests that try to get around the barriers: the drivers as published, which run
    // what the bridge does not (the control), and the JDK that compiles their canaries.
    for (variable, prefix) in [
        ("SPELAION_STOCK_H2_JAR", "h2-"),
        ("SPELAION_STOCK_HSQLDB_JAR", "hsqldb-"),
    ] {
        let stock = deps
            .iter()
            .find(|d| {
                d.file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with(prefix))
            })
            .unwrap_or_else(|| fail(format!("java/deps.lock has no {prefix}… jar")));
        println!("cargo:rustc-env={variable}={}", stock.display());
    }
    println!("cargo:rustc-env=SPELAION_JAVAC={}", javac.display());
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn fail(message: impl std::fmt::Display) -> ! {
    panic!("building the JDBC bridge's jar: {message}");
}

/// Each pinned jar, downloaded once and checked every time.
fn download(lock: &Path, folder: &Path) -> Vec<PathBuf> {
    let text =
        fs::read_to_string(lock).unwrap_or_else(|e| fail(format!("{}: {e}", lock.display())));
    fs::create_dir_all(folder).unwrap_or_else(|e| fail(format!("{}: {e}", folder.display())));
    let mut jars = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let (Some(path), Some(sha), None) = (parts.next(), parts.next(), parts.next()) else {
            fail(format!("java/deps.lock: not `<path> <sha256>`: {line}"));
        };
        if path.contains("..") || !path.ends_with(".jar") {
            fail(format!(
                "java/deps.lock: not a jar's path on Maven Central: {path}"
            ));
        }
        let name = path.rsplit('/').next().expect("a path has a last part");
        let file = folder.join(name);
        let good =
            |file: &Path| fs::read(file).is_ok_and(|bytes| hex(&Sha256::digest(&bytes)) == sha);
        if !good(&file) {
            let partial = folder.join(format!("{name}.part"));
            let _ = fs::remove_file(&partial);
            let status = Command::new("curl")
                .args([
                    "--fail",
                    "--silent",
                    "--show-error",
                    "--location",
                    "--retry",
                    "3",
                ])
                .args(["--proto", "=https", "--output"])
                .arg(&partial)
                .arg(format!("{MAVEN}{path}"))
                .status()
                .unwrap_or_else(|e| fail(format!("curl could not be started: {e}")));
            if !status.success() {
                fail(format!("downloading {MAVEN}{path} failed ({status})"));
            }
            if !good(&partial) {
                let _ = fs::remove_file(&partial);
                fail(format!(
                    "{path} does not have the SHA-256 java/deps.lock pins"
                ));
            }
            fs::rename(&partial, &file)
                .unwrap_or_else(|e| fail(format!("{}: {e}", file.display())));
        }
        jars.push(file);
    }
    jars
}

/// The JDK's major version, from what `javac -version` prints (`javac 21.0.8`, `javac 1.8.0_402`).
fn javac_version(javac: &Path) -> Option<u32> {
    let output = Command::new(javac).arg("-version").output().ok()?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let version = text.split_whitespace().nth(1)?;
    let mut numbers = version.split(['.', '_', '-', '+']);
    let first: u32 = numbers.next()?.parse().ok()?;
    if first == 1 {
        numbers.next()?.parse().ok()
    } else {
        Some(first)
    }
}

fn javac() -> PathBuf {
    let exe = if cfg!(windows) { "javac.exe" } else { "javac" };
    let mut homes: Vec<(String, PathBuf)> = Vec::new();
    for name in ["SPELAION_JDK", "JAVA_HOME"] {
        if let Some(home) = std::env::var_os(name) {
            homes.push((name.into(), PathBuf::from(home)));
        }
    }
    let mut numbered: Vec<(u32, String, PathBuf)> = std::env::vars_os()
        .filter_map(|(name, value)| {
            let name = name.into_string().ok()?;
            let rest = name.strip_prefix("JAVA_HOME_")?;
            let version: u32 = rest.split('_').next()?.parse().ok()?;
            Some((version, name, PathBuf::from(value)))
        })
        .collect();
    numbered.sort_by_key(|a| std::cmp::Reverse(a.0));
    homes.extend(numbered.into_iter().map(|(_, name, home)| (name, home)));

    let mut tried = Vec::new();
    for (name, home) in homes {
        let javac = home.join("bin").join(exe);
        match javac_version(&javac) {
            Some(version) if version >= LOWEST_JDK => return javac,
            Some(version) => tried.push(format!("{name}: JDK {version}")),
            None => tried.push(format!("{name}: no javac at {}", javac.display())),
        }
    }
    let on_path = PathBuf::from(exe);
    match javac_version(&on_path) {
        Some(version) if version >= LOWEST_JDK => return on_path,
        Some(version) => tried.push(format!("PATH: JDK {version}")),
        None => tried.push("PATH: no javac".into()),
    }
    fail(format!(
        "no JDK {LOWEST_JDK} or later was found ({}); set SPELAION_JDK or JAVA_HOME to one",
        tried.join("; ")
    ));
}

/// A path as javac's argument files read it: forward slashes, in double quotes.
fn quoted(path: &Path) -> String {
    format!("\"{}\"", path.display().to_string().replace('\\', "/"))
}

fn sources(folder: &Path, into: &mut Vec<PathBuf>) {
    let entries =
        fs::read_dir(folder).unwrap_or_else(|e| fail(format!("{}: {e}", folder.display())));
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            sources(&path, into);
        } else if path.extension().is_some_and(|e| e == "java") {
            into.push(path);
        }
    }
}

fn compile(javac: &Path, root: &Path, out: &Path, deps: &[PathBuf]) -> PathBuf {
    let classes = out.join("classes");
    let _ = fs::remove_dir_all(&classes);
    fs::create_dir_all(&classes).unwrap_or_else(|e| fail(format!("{}: {e}", classes.display())));
    let mut files = Vec::new();
    sources(&root.join("java/bridge"), &mut files);
    sources(&root.join("java/patches"), &mut files);
    let separator = if cfg!(windows) { ";" } else { ":" };
    let classpath = deps
        .iter()
        .map(|d| d.display().to_string().replace('\\', "/"))
        .collect::<Vec<_>>()
        .join(separator);
    let mut args = vec![
        "--release".to_string(),
        LOWEST_JDK.to_string(),
        "-encoding".into(),
        "UTF-8".into(),
        "-nowarn".into(),
        "-Xlint:none".into(),
        "-d".into(),
        quoted(&classes),
        "-cp".into(),
        format!("\"{classpath}\""),
    ];
    args.extend(files.iter().map(|f| quoted(f)));
    let argfile = out.join("javac-args.txt");
    fs::write(&argfile, args.join("\n"))
        .unwrap_or_else(|e| fail(format!("{}: {e}", argfile.display())));
    let output = Command::new(javac)
        .arg(format!("@{}", argfile.display()))
        .output()
        .unwrap_or_else(|e| fail(format!("{} could not be started: {e}", javac.display())));
    if !output.status.success() {
        fail(format!(
            "javac failed:\n{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    classes
}

/// Whether a dependency's entry stays out of the bridge's jar.
fn left_out(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    name.ends_with('/')
        || name.ends_with("module-info.class")
        || upper == "META-INF/MANIFEST.MF"
        || upper == "META-INF/SERVICES/JAVA.SQL.DRIVER"
        || upper.starts_with("META-INF/MAVEN/")
        || upper.ends_with(".SF")
        || upper.ends_with(".RSA")
        || upper.ends_with(".DSA")
        || upper.ends_with(".EC")
        || upper.starts_with("META-INF/INDEX.LIST")
}

/// A dependency's licence or notice, kept under its own name.
fn licence(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    upper.starts_with("META-INF/")
        && !upper["META-INF/".len()..].contains('/')
        && (upper.contains("LICENSE") || upper.contains("NOTICE") || upper.contains("LICENCE"))
}

fn files(folder: &Path, prefix: &str, into: &mut BTreeMap<String, Vec<u8>>) {
    let entries =
        fs::read_dir(folder).unwrap_or_else(|e| fail(format!("{}: {e}", folder.display())));
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
        if path.is_dir() {
            files(&path, &format!("{name}/"), into);
        } else {
            let bytes =
                fs::read(&path).unwrap_or_else(|e| fail(format!("{}: {e}", path.display())));
            into.insert(name, bytes);
        }
    }
}

fn assemble(classes: &Path, deps: &[PathBuf], jar: &Path) {
    // The bridge's own classes and the patches first: a dependency's class of the same name is
    // left out, so the patched one is the one in the jar.
    let mut entries: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    files(classes, "", &mut entries);
    // A replaced class's nested classes from the driver are left out too (H2's SourceCompiler
    // has a file manager and a class loader of its own): nothing of the original stays.
    let replaced: Vec<String> = entries
        .keys()
        .filter(|name| !name.starts_with("dev/") && !name.contains('$'))
        .filter_map(|name| name.strip_suffix(".class"))
        .map(|stem| format!("{stem}$"))
        .collect();
    for dep in deps {
        let file = fs::File::open(dep).unwrap_or_else(|e| fail(format!("{}: {e}", dep.display())));
        let mut archive =
            ZipArchive::new(file).unwrap_or_else(|e| fail(format!("{}: {e}", dep.display())));
        let stem = dep
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        for i in 0..archive.len() {
            let mut entry = archive
                .by_index(i)
                .unwrap_or_else(|e| fail(format!("{}: {e}", dep.display())));
            let name = entry
                .name()
                .unwrap_or_else(|e| fail(format!("{}: {e}", dep.display())))
                .to_string();
            let target = if licence(&name) {
                format!("META-INF/licenses/{stem}/{}", &name["META-INF/".len()..])
            } else if left_out(&name) || replaced.iter().any(|stem| name.starts_with(stem.as_str()))
            {
                continue;
            } else {
                name
            };
            if entries.contains_key(&target) {
                continue;
            }
            let mut bytes = Vec::new();
            entry
                .read_to_end(&mut bytes)
                .unwrap_or_else(|e| fail(format!("{}: {e}", dep.display())));
            entries.insert(target, bytes);
        }
    }
    let manifest = format!(
        "Manifest-Version: 1.0\r\nMain-Class: {MAIN_CLASS}\r\nMulti-Release: true\r\nCreated-By: spelaiondb-plugin-jdbc build.rs\r\n\r\n"
    );
    let file = fs::File::create(jar).unwrap_or_else(|e| fail(format!("{}: {e}", jar.display())));
    let mut writer = ZipWriter::new(file);
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(DateTime::default());
    writer
        .start_file("META-INF/MANIFEST.MF", options)
        .and_then(|()| writer.write_all(manifest.as_bytes()).map_err(Into::into))
        .unwrap_or_else(|e| fail(format!("{}: {e}", jar.display())));
    for (name, bytes) in &entries {
        writer
            .start_file(name.as_str(), options)
            .and_then(|()| writer.write_all(bytes).map_err(Into::into))
            .unwrap_or_else(|e| fail(format!("{}: {e}", jar.display())));
    }
    writer
        .finish()
        .unwrap_or_else(|e| fail(format!("{}: {e}", jar.display())));
}
