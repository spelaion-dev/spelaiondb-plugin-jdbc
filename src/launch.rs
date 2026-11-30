//! Starting the user's Java runtime on the bridge's jar, on the launcher's own standard input,
//! output and error, so the bridge speaks the protocol to SpelaionDB directly.
//!
//! On Unix the launcher becomes the runtime (`exec`): SpelaionDB's process is the JVM, and
//! closing its input or killing it reaches the JVM itself. On Windows, where a program cannot
//! become another, the runtime runs in a job that ends it when the launcher ends, however it
//! ends, and the launcher exits with the runtime's code.

use std::path::Path;
use std::process::Command;

use crate::java::Java;

/// Variables that would put options of their own into the runtime (an agent, a class path,
/// something printed to standard output): the bridge's runtime takes only the launcher's.
const DROPPED_VARIABLES: [&str; 4] = [
    "JAVA_TOOL_OPTIONS",
    "JDK_JAVA_OPTIONS",
    "_JAVA_OPTIONS",
    "CLASSPATH",
];

/// The command that starts the bridge.
pub fn command(java: &Java, jar: &Path, version: &str) -> Command {
    let mut command = Command::new(&java.program);
    for variable in DROPPED_VARIABLES {
        command.env_remove(variable);
    }
    command.args([
        // What a database file can make the drivers load or run, turned off (Hardening.java
        // sets them again and refuses to start without them).
        "-Dh2.allowedClasses=",
        "-Dhsqldb.method_class_names=",
        "-Dtextdb.allow_full_path=false",
        "-Dhsqldb.reconfig_logging=false",
        // Arrow's memory, through sun.misc.Unsafe and java.nio's internals.
        "-Darrow.allocation.manager.type=Unsafe",
        "--add-opens=java.base/java.nio=ALL-UNNAMED",
        "-Djava.awt.headless=true",
        "-Dfile.encoding=UTF-8",
        "-Dstdout.encoding=UTF-8",
        "-Dstderr.encoding=UTF-8",
        // One process serves every session: a small collector suits it.
        "-XX:+UseSerialGC",
    ]);
    if java.version >= 23 {
        // Java 23 and later warn about sun.misc.Unsafe's memory methods unless allowed.
        command.arg("--sun-misc-unsafe-memory-access=allow");
    }
    command
        .arg("-cp")
        .arg(jar)
        .arg("dev.spelaion.jdbc.Main")
        .arg(version);
    command
}

/// Runs the bridge. Returns only when it could not be started (on Unix), or with the runtime's
/// exit code (on Windows).
pub fn run(java: &Java, jar: &Path, version: &str) -> std::io::Error {
    let mut command = command(java, jar, version);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.exec()
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // SpelaionDB starts plugins without a console window; neither does the runtime get one.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
        let job = kill_on_close();
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(e) => return e,
        };
        if let Some(job) = &job {
            use std::os::windows::io::AsRawHandle;
            if let Err(e) = job.assign_process(child.as_raw_handle() as isize) {
                eprintln!("spelaiondb-plugin-jdbc: the runtime is not in the launcher's job: {e}");
            }
        }
        let code = match child.wait() {
            Ok(status) => status.code().unwrap_or(1),
            Err(e) => return e,
        };
        drop(job);
        std::process::exit(code)
    }
}

/// A job whose processes end when its last handle closes: the launcher's, when it ends.
#[cfg(windows)]
fn kill_on_close() -> Option<win32job::Job> {
    let job = win32job::Job::create().ok()?;
    let mut limits = job.query_extended_limit_info().ok()?;
    limits.limit_kill_on_job_close();
    job.set_extended_limit_info(&limits).ok()?;
    Some(job)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_runtime_gets_the_bridges_settings_and_none_of_the_environments() {
        let java = Java {
            program: "java".into(),
            version: 21,
        };
        let command = command(&java, Path::new("bridge.jar"), "0.1.0");
        let args: Vec<String> = command
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(args.contains(&"-Dh2.allowedClasses=".to_string()));
        assert!(args.contains(&"-Dhsqldb.method_class_names=".to_string()));
        assert!(
            !args.iter().any(|a| a.starts_with("--sun-misc")),
            "not before 23"
        );
        assert_eq!(&args[args.len() - 2..], ["dev.spelaion.jdbc.Main", "0.1.0"]);
        for variable in DROPPED_VARIABLES {
            assert!(
                command
                    .get_envs()
                    .any(|(name, value)| name == variable && value.is_none()),
                "{variable} is removed"
            );
        }
        let newer = Java {
            program: "java".into(),
            version: 25,
        };
        assert!(
            command_args(&newer).contains(&"--sun-misc-unsafe-memory-access=allow".to_string())
        );
    }

    fn command_args(java: &Java) -> Vec<String> {
        command(java, Path::new("bridge.jar"), "0.1.0")
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }
}
