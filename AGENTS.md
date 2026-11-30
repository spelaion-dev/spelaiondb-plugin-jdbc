# SpelaionDB's JDBC bridge — rules for agents

A JDBC bridge for [SpelaionDB](https://github.com/spelaion-dev/spelaiondb): engines whose files
only Java can open (H2 and HSQLDB first), through their own JDBC drivers, in the user's Java
runtime, served to SpelaionDB over its plugin protocol. Apache-2.0.

**All the code is written by an agent and nobody reviews it line by line**: the compiler, the
tests and CI are the only reviewer. Write accordingly. SpelaionDB's own `AGENTS.md` and its
ADRs rule here too (above all ADR-059, which decided this bridge, ADR-041, ADR-042, and
`docs/plugin-protocol.md`); this file says only what is different in this repository.

## Map
- **The launcher** (Rust): what SpelaionDB starts and pins by hash. It carries the bridge's jar
  inside itself.
  - `src/java.rs`: the user's Java runtime, found as SpelaionDB finds the backup tools
    (ADR-049): `JAVA_HOME`, `java` on `PATH`, `JAVA_HOME_<version>_<arch>`, the usual install
    folders, newest first; 17 or later, read from the runtime's `release` file.
  - `src/jar.rs`: the jar put in the user's cache folder and **checked against its SHA-256
    every time, before the runtime starts** (ADR-059).
  - `src/launch.rs`: the runtime's command line (the drivers' class settings, Arrow's memory)
    and its start: `exec` on Unix; on Windows a child in a job that ends with the launcher.
    `JAVA_TOOL_OPTIONS`, `JDK_JAVA_OPTIONS`, `_JAVA_OPTIONS` and `CLASSPATH` are removed.
  - `src/refusal.rs`: without a runtime (or a jar in place), the launcher serves the protocol
    itself and refuses every connection with the reason: what the connection test shows.
- **The bridge** (Java, `java/bridge/dev/spelaion/jdbc`): the plugin protocol over standard
  input and output (`Server.java`: frames, JSON-RPC through Jackson, sessions, credit, cancel),
  rows as Arrow through Arrow's Java library (`Columns.java`: each JDBC type as the logical type
  the core reads, in exactly the Arrow type it expects), the catalog from `DatabaseMetaData`
  (`Catalog.java`), and the engines (`Engine.java`). **No imports** (`insert_rows` is declared
  false and not answered), nor row editing, bound values, plans or transactions: SpelaionDB
  reads H2 and HSQLDB as standard SQL and does none of them there (its ADR-079, point 5), and
  its core ignores them if a plugin declares them anyway.
- **The patches** (`java/patches`, `java/patches/PATCHED.md`): seven driver classes replaced in
  the jar so a database file runs no code and reaches no file or address.
- `java/deps.lock`: every jar the bridge is built from, by path on Maven Central and SHA-256.
- `build.rs`: downloads and checks those jars, compiles the bridge and the patches with the
  JDK's `javac`, and writes the jar the launcher carries.
- `tests/`: the conformance set for each engine (`conformance.rs`), H2 and HSQLDB through the
  plugin (`h2.rs`, `hsqldb.rs`), the barriers tried through the plugin (`barriers.rs`) and with
  canaries against the drivers as published (`patches.rs`, `tests/probe`), H2's and HSQLDB's
  file and network functions called from stored objects (`stored_functions.rs`), and the launcher
  without Java (`no_java.rs`).

## What a database file must never run (ADR-059)
The core builds every JDBC URL from the form's fields: the engine's `file:` prefix and an
absolute path, nothing else. `Hardening.java` lists every setting that would run code and where
it is closed:

- **A URL with settings** (after a `;`: H2's `INIT`, HSQLDB's properties), another subprotocol
  (`mem:`, `tcp:`, `zip:`…), a relative path, `~`, a shared folder or a control character:
  refused by `Engine.path` before any driver sees it. The bridge appends its own settings
  (`IFEXISTS`, HSQLDB's `shutdown`).
- **Classes a file names** (H2's `CREATE ALIAS … FOR`, triggers, aggregates, table engines,
  serializers; HSQLDB's Java routines): `h2.allowedClasses` and `hsqldb.method_class_names`
  set to none, on the runtime's command line and again in `Hardening.apply`.
- **Code a file holds as source** (H2's `AS $$ … $$`, Java or a script engine's language):
  H2's `SourceCompiler` replaced by one that compiles nothing.
- **H2's linked tables**, which connect when the file opens: `TableLinkConnection` replaced by
  one that never connects.
- **HSQLDB's Java triggers**, loaded when the file opens: `TriggerDef` patched to load no class.
- **H2's file and network functions** (`FILE_READ`, `FILE_WRITE`, `CSVREAD`, `CSVWRITE`,
  `LINK_SCHEMA`), callable from a view, a default, a check or a generated column (ADR-093):
  their four classes replaced by ones that refuse, typed or stored.
- **HSQLDB's `LOAD_FILE` and text tables**: `textdb.allow_full_path` set to false, on the
  command line and in `Hardening.apply`, keeps them inside the database's folder.

The bridge refuses to start if a patched class is not the one in the jar (`Hardening.check`).
**Any change to these needs a test that tries to get around it** in `barriers.rs`,
`patches.rs` or `stored_functions.rs`, with H2 or HSQLDB as published as its control (the file really would run code).
What is left to commands the user types is said in `README.md` ("What it does not stop").

## A plugin is the wire, not the rules
SpelaionDB's core splits, classifies and guards statements, keeps secrets, opens routes and
writes the audit. The bridge connects, runs what it is sent, cancels and introspects. So, and
these are not negotiable (`docs/plugin-protocol.md` in SpelaionDB's repository):

- **Standard output is the protocol and nothing else.** `System.out` is standard error in the
  bridge; frames go only through `Frames.Writer`. The launcher never prints to standard output.
- **The password arrives in `connect` and is written nowhere**: not to a log, an error, a
  file or the environment.
- **It runs what it is sent.** It never decides whether a statement is a read.
- **Nothing is run again** after a connection is lost.
- **It ends when its standard input closes**: sessions closed (a database file writes what it
  holds), then exit, after at most 25 seconds whatever happens.
- **No read-only mode and no agents** (ADR-059): `read_only` in `connect` is refused.

## Java and the build
- The bridge is compiled for **Java 17**; the build needs a **JDK 17 or later** (`SPELAION_JDK`,
  `JAVA_HOME`, `JAVA_HOME_<n>_<arch>` or `javac` on `PATH`), `curl` and the network the first
  time (Maven Central). The tests need a Java runtime too: they start the real program.
- **A dependency moves only through `java/deps.lock`**: its path and its SHA-256 together, the
  hash checked against Maven Central's own. A driver's version moves with a look at the
  patches: each replaced class must still have every method the driver calls on it (javap the
  driver's class, read `PATCHED.md`).
- Arrow's Java library must write what SpelaionDB's Arrow (Rust, 60) reads: the conformance set
  and the type tests are the check.

## The contract comes from SpelaionDB, by tag
`spelaion-driver-api`, `spelaion-plugin-sdk` and, for the tests, `spelaion-plugin-host` are git
dependencies on a tag of SpelaionDB's repository (`plugin-sdk-vX.Y.Z`). The bridge speaks the
protocol version of that tag (`Server.MAJOR`, `Server.MINOR`), as the launcher's refusal does;
`tests/conformance.rs` fails if `plugin.toml`, the bridge and the tag disagree.

## Releases
Pushing a tag `vX.Y.Z` (the version in `Cargo.toml`) runs the release every plugin shares
(the template's repository, called by commit). **Nothing is signed and no secret lives here**:
a release reaches users only when SpelaionDB's repository pins its hashes (ADR-042 there).

## Branches
`main` is protected: it changes only through pull requests whose CI is green. A pull request
that touches a file in `.github/CODEOWNERS` (the patches, the launcher's jar check and command
line, the URL checks, the build and the pinned jars among them) waits for an owner. The work is
tracked in SpelaionDB's tracker (Plane, project `SDB`): write the item's identifier in the pull
request's description, never in a commit subject.

## Before calling something done
- `cargo fmt --all`, `cargo clippy --all-targets -- -D warnings`, `cargo test` (with a Java
  runtime: without one the plugin's tests fail, they are not skipped).
- `cargo deny check` if Rust dependencies change.
- A change to how values are laid out is checked against SpelaionDB too: build this program
  and run SpelaionDB's tests through it (`SPELAION_DEV_PLUGIN_H2` and `SPELAION_DEV_PLUGIN_HSQLDB`, each `=<this program>`, with a
  development build there).
