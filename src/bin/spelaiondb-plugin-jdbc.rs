//! The plugin's program: the launcher of SpelaionDB's JDBC bridge (ADR-059). It finds the user's
//! Java runtime, checks the bridge's jar and starts the runtime on it; the bridge then speaks the
//! plugin protocol on this program's standard input and output. Without a runtime it serves the
//! protocol itself, refusing every connection with the reason.
//!
//! Standard output is the protocol: nothing here ever prints to it.

use spelaion_jdbc_launcher::{jar, java, launch, refusal};

fn main() {
    let reason = match java::find() {
        Ok(java) => match jar::place() {
            Ok(jar) => {
                let error = launch::run(&java, &jar, env!("CARGO_PKG_VERSION"));
                format!(
                    "the JDBC bridge could not start Java {} ({}): {error}",
                    java.version,
                    java.program.display()
                )
            }
            Err(e) => format!("the JDBC bridge's jar could not be put in place: {e}"),
        },
        Err(missing) => missing.0,
    };
    eprintln!("spelaiondb-plugin-jdbc: {reason}");
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("a runtime for the protocol")
        .block_on(refusal::serve(reason))
}
