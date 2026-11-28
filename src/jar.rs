//! The bridge's jar: carried inside the launcher, put in the user's cache folder for the Java
//! runtime to read, and checked there against the SHA-256 it was built with, every time, before
//! the runtime starts (SpelaionDB's ADR-059: "a small native launcher that checks the hash of the
//! bridge's own jar before it starts the JVM, so the pin still covers our code").

use std::io::Write;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// The jar build.rs built.
pub const JAR: &[u8] = include_bytes!(env!("SPELAION_BRIDGE_JAR"));
/// Its SHA-256, in lowercase hexadecimal.
pub const JAR_SHA256: &str = env!("SPELAION_BRIDGE_JAR_SHA256");

/// Why the jar could not be put in place: said by the connection test.
#[derive(Debug)]
pub struct NotPlaced(pub String);

impl std::fmt::Display for NotPlaced {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The SHA-256 of a file, in lowercase hexadecimal.
pub fn file_hash(path: &Path) -> std::io::Result<String> {
    Ok(hex(&Sha256::digest(std::fs::read(path)?)))
}

/// The user's cache folder for the bridge: `%LOCALAPPDATA%\SpelaionDB\jdbc-bridge` on Windows,
/// `~/Library/Caches/SpelaionDB/jdbc-bridge` on macOS, `$XDG_CACHE_HOME/spelaiondb/jdbc-bridge`
/// (or `~/.cache/…`) elsewhere.
pub fn cache_folder() -> Option<PathBuf> {
    let var = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if cfg!(windows) {
        Some(var("LOCALAPPDATA")?.join("SpelaionDB").join("jdbc-bridge"))
    } else if cfg!(target_os = "macos") {
        Some(var("HOME")?.join("Library/Caches/SpelaionDB/jdbc-bridge"))
    } else {
        let cache = var("XDG_CACHE_HOME").or_else(|| Some(var("HOME")?.join(".cache")))?;
        Some(cache.join("spelaiondb").join("jdbc-bridge"))
    }
}

/// A folder only this user can read and write (on Unix; on Windows a user's local application
/// data already is).
fn private_folder(folder: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(folder)
}

/// Puts `jar`, whose SHA-256 is `sha256`, in `folder`, and returns its path once the file there
/// has that hash. A file already there with the hash is used as it is; one with another is
/// replaced, and refused if it still does not match.
pub fn place_in(folder: &Path, jar: &[u8], sha256: &str) -> Result<PathBuf, NotPlaced> {
    let failed = |what: &str, e: std::io::Error| NotPlaced(format!("{what}: {e}"));
    private_folder(folder).map_err(|e| failed(&format!("{}", folder.display()), e))?;
    let path = folder.join(format!("bridge-{}.jar", &sha256[..16.min(sha256.len())]));
    if file_hash(&path).is_ok_and(|hash| hash == sha256) {
        return Ok(path);
    }
    let partial = folder.join(format!(
        "bridge-{}.{}.part",
        &sha256[..16.min(sha256.len())],
        std::process::id()
    ));
    {
        let mut file = std::fs::File::create(&partial)
            .map_err(|e| failed(&format!("{}", partial.display()), e))?;
        file.write_all(jar)
            .and_then(|()| file.sync_all())
            .map_err(|e| failed(&format!("{}", partial.display()), e))?;
    }
    if let Err(e) = std::fs::rename(&partial, &path) {
        let _ = std::fs::remove_file(&partial);
        // Another launcher may have put the same jar there meanwhile (Windows refuses to
        // replace a file a runtime has open): what counts is the hash of what is there.
        if !file_hash(&path).is_ok_and(|hash| hash == sha256) {
            return Err(failed(&format!("{}", path.display()), e));
        }
    }
    match file_hash(&path) {
        Ok(hash) if hash == sha256 => Ok(path),
        Ok(hash) => Err(NotPlaced(format!(
            "the bridge's jar at {} has the SHA-256 {hash}, not {sha256}: it was changed",
            path.display()
        ))),
        Err(e) => Err(failed(&format!("{}", path.display()), e)),
    }
}

/// The bridge's jar, in place and checked.
pub fn place() -> Result<PathBuf, NotPlaced> {
    let folder = cache_folder()
        .ok_or_else(|| NotPlaced("no cache folder: neither LOCALAPPDATA nor HOME is set".into()))?;
    place_in(&folder, JAR, JAR_SHA256)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("spelaion-jar-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        folder
    }

    #[test]
    fn the_jar_carried_has_the_hash_it_was_built_with() {
        assert_eq!(hex(&Sha256::digest(JAR)), JAR_SHA256);
    }

    #[test]
    fn a_changed_jar_is_replaced_and_a_good_one_kept() {
        let folder = folder("replace");
        let jar = b"the bridge";
        let sha = hex(&Sha256::digest(jar));
        let path = place_in(&folder, jar, &sha).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), jar);

        // Someone changes it: the next start writes it again.
        std::fs::write(&path, b"something else").unwrap();
        let again = place_in(&folder, jar, &sha).unwrap();
        assert_eq!(again, path);
        assert_eq!(std::fs::read(&path).unwrap(), jar);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn bytes_that_do_not_have_the_hash_are_refused() {
        let folder = folder("refuse");
        let wrong = "0".repeat(64);
        let error = place_in(&folder, b"the bridge", &wrong).unwrap_err();
        assert!(error.0.contains("it was changed"), "{error}");
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
