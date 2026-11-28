//! The launcher of SpelaionDB's JDBC bridge (SpelaionDB's ADR-059).
//!
//! The bridge is a Java program; what SpelaionDB starts, and pins by hash, is this small native
//! program, which carries the bridge's jar inside itself. It finds the user's Java runtime
//! ([`java`]), puts the jar where that runtime can read it and checks the jar's SHA-256 there
//! ([`jar`]), and starts the runtime on it with the settings the bridge needs ([`launch`]). From
//! then on the bridge speaks SpelaionDB's plugin protocol on the same standard input and output.
//!
//! When there is no runtime to start, the launcher serves the protocol itself ([`refusal`]):
//! every connection fails saying what is missing, which is what SpelaionDB's connection test
//! shows (ADR-032).

pub mod jar;
pub mod java;
pub mod launch;
pub mod refusal;

/// The engines the bridge serves, by the names SpelaionDB's configuration uses.
pub const ENGINES: [&str; 2] = ["h2", "hsqldb"];

/// The plugin's name, which SpelaionDB's `plugins.toml` pins.
pub const NAME: &str = "spelaiondb-plugin-jdbc";
