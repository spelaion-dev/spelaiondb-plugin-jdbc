//! The user's Java runtime, found as SpelaionDB finds the backup tools (its ADR-049): where the
//! user points (`JAVA_HOME`), then `java` on `PATH`, then the folders the usual installers use,
//! newest version first. A runtime older than [`LOWEST`] is passed over, and named when nothing
//! newer is found.

use std::cmp::Reverse;
use std::path::{Path, PathBuf};

/// The oldest Java the bridge runs on: it is compiled for 17, and Arrow's library needs 11.
pub const LOWEST: u32 = 17;

/// A Java runtime that can start the bridge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Java {
    /// Its `java` program.
    pub program: PathBuf,
    /// Its major version (`21`).
    pub version: u32,
}

/// Why no runtime was found: said by the connection test.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Missing(pub String);

impl std::fmt::Display for Missing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn program_name() -> &'static str {
    if cfg!(windows) { "java.exe" } else { "java" }
}

/// The major version a runtime's `release` file names: `JAVA_VERSION="21.0.8"` is 21,
/// `JAVA_VERSION="1.8.0_402"` is 8.
pub fn release_version(release: &str) -> Option<u32> {
    let line = release
        .lines()
        .find_map(|line| line.trim().strip_prefix("JAVA_VERSION="))?;
    let version = line.trim().trim_matches('"');
    let mut numbers = version.split(['.', '_', '-', '+']);
    let first: u32 = numbers.next()?.parse().ok()?;
    if first == 1 {
        numbers.next()?.parse().ok()
    } else {
        Some(first)
    }
}

/// The runtime at `home`, if it is one: its `java` program and the version its `release` file
/// says.
pub fn at(home: &Path) -> Option<Java> {
    let program = home.join("bin").join(program_name());
    if !program.is_file() {
        return None;
    }
    let release = std::fs::read_to_string(home.join("release")).ok()?;
    Some(Java {
        program,
        version: release_version(&release)?,
    })
}

/// The runtime whose `java` is first on `PATH`, through the links an installer leaves there.
fn on_path() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(program_name()))
        .find(|program| program.is_file())
        .and_then(|program| std::fs::canonicalize(program).ok())
        .and_then(|program| Some(program.parent()?.parent()?.to_path_buf()))
}

/// The folders under which the usual installers put one runtime each.
fn install_folders() -> Vec<PathBuf> {
    let mut folders = Vec::new();
    if cfg!(windows) {
        for base in ["ProgramFiles", "ProgramW6432", "LOCALAPPDATA"] {
            let Some(base) = std::env::var_os(base).map(PathBuf::from) else {
                continue;
            };
            let base = if base.ends_with("Local") {
                base.join("Programs")
            } else {
                base
            };
            for vendor in [
                "Eclipse Adoptium",
                "Java",
                "Microsoft",
                "Zulu",
                "Amazon Corretto",
                "BellSoft",
                "Semeru",
                "OpenJDK",
                "RedHat",
            ] {
                folders.push(base.join(vendor));
            }
        }
    } else if cfg!(target_os = "macos") {
        folders.push(PathBuf::from("/Library/Java/JavaVirtualMachines"));
        if let Some(home) = std::env::var_os("HOME") {
            folders.push(PathBuf::from(home).join("Library/Java/JavaVirtualMachines"));
        }
        folders.push(PathBuf::from("/opt/homebrew/opt"));
        folders.push(PathBuf::from("/usr/local/opt"));
    } else {
        folders.push(PathBuf::from("/usr/lib/jvm"));
        folders.push(PathBuf::from("/usr/java"));
        folders.push(PathBuf::from("/opt/java"));
        if let Some(home) = std::env::var_os("HOME") {
            folders.push(PathBuf::from(home).join(".sdkman/candidates/java"));
        }
    }
    folders
}

/// The runtimes in one install folder: each entry is a runtime's home, or holds one where macOS
/// and Homebrew put it.
fn installed_in(folder: &Path) -> Vec<Java> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        for home in [
            path.clone(),
            path.join("Contents/Home"),
            path.join("libexec/openjdk.jdk/Contents/Home"),
        ] {
            if let Some(java) = at(&home) {
                found.push(java);
                break;
            }
        }
    }
    found
}

/// Where to look, in order: `JAVA_HOME`, `java` on `PATH`, the runtimes the variables
/// `JAVA_HOME_<version>_<arch>` name (some tools and CI runners set them), then the install
/// folders, newest first.
fn candidates() -> Vec<(String, Java)> {
    let mut found = Vec::new();
    if let Some(home) = std::env::var_os("JAVA_HOME")
        && let Some(java) = at(Path::new(&home))
    {
        found.push(("JAVA_HOME".to_string(), java));
    }
    if let Some(home) = on_path()
        && let Some(java) = at(&home)
    {
        found.push(("PATH".to_string(), java));
    }
    let mut rest: Vec<(String, Java)> = std::env::vars_os()
        .filter_map(|(name, value)| {
            let name = name.into_string().ok()?;
            name.strip_prefix("JAVA_HOME_")?;
            Some((name, at(Path::new(&value))?))
        })
        .collect();
    for folder in install_folders() {
        for java in installed_in(&folder) {
            rest.push((folder.display().to_string(), java));
        }
    }
    rest.sort_by_key(|(_, java)| Reverse(java.version));
    found.extend(rest);
    found
}

/// The runtime the bridge starts on, or what the connection test says instead.
pub fn find() -> Result<Java, Missing> {
    let candidates = candidates();
    if let Some((_, java)) = candidates.iter().find(|(_, java)| java.version >= LOWEST) {
        return Ok(java.clone());
    }
    match candidates.first() {
        Some((_, java)) => Err(Missing(format!(
            "the JDBC bridge needs Java {LOWEST} or later, and the newest Java found is {} ({}): \
             install a newer one, for example Eclipse Temurin from adoptium.net, or point \
             JAVA_HOME at one",
            java.version,
            java.program.display()
        ))),
        None => Err(Missing(format!(
            "the JDBC bridge needs a Java runtime ({LOWEST} or later) and none was found in \
             JAVA_HOME, on PATH or in the usual install folders: install one, for example \
             Eclipse Temurin from adoptium.net, or point JAVA_HOME at one"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_release_file_names_the_major_version() {
        assert_eq!(
            release_version("IMPLEMENTOR=\"Eclipse Adoptium\"\nJAVA_VERSION=\"21.0.8\"\n"),
            Some(21)
        );
        assert_eq!(release_version("JAVA_VERSION=\"1.8.0_402\""), Some(8));
        assert_eq!(release_version("JAVA_VERSION=\"17\""), Some(17));
        assert_eq!(release_version("JAVA_VERSION=\"25-ea\""), Some(25));
        assert_eq!(release_version("JAVA_RUNTIME_VERSION=\"21\""), None);
        assert_eq!(release_version(""), None);
    }

    #[test]
    fn a_folder_without_a_release_file_is_not_a_runtime() {
        let folder = std::env::temp_dir().join(format!("spelaion-java-{}", std::process::id()));
        let bin = folder.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join(program_name()), b"").unwrap();
        assert_eq!(at(&folder), None);
        std::fs::write(folder.join("release"), "JAVA_VERSION=\"11.0.2\"\n").unwrap();
        assert_eq!(at(&folder).map(|j| j.version), Some(11));
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
