# spelaiondb-plugin-jdbc

A JDBC bridge for [SpelaionDB](https://github.com/spelaion-dev/spelaiondb), served as a plugin:
databases whose files only Java can open, through their own JDBC drivers, in your Java runtime
(SpelaionDB's ADR-059). License: Apache-2.0.

**Engines:** H2 (`engine = "h2"`) and HSQLDB (`engine = "hsqldb"`), files on this machine. Their
drivers are inside the bridge (H2 2.5.252, MPL-2.0 or EPL-1.0; HSQLDB 2.7.4, BSD); their licences
and notices are in the jar, under `META-INF/licenses/`.

**What you need:** a Java runtime, 17 or later (for example Eclipse Temurin, from
adoptium.net). The plugin finds it through `JAVA_HOME`, `java` on `PATH` or the usual install
folders; without one, SpelaionDB's connection test says so.

## How it works

SpelaionDB starts `spelaiondb-plugin-jdbc`, a small native program it pins by hash. The program
carries the bridge's jar, puts it in your cache folder (`%LOCALAPPDATA%\SpelaionDB\jdbc-bridge`,
`~/Library/Caches/SpelaionDB/jdbc-bridge` or `~/.cache/spelaiondb/jdbc-bridge`), checks its
SHA-256 there every time, and starts your Java runtime on it. The bridge then speaks
[SpelaionDB's plugin protocol](https://github.com/spelaion-dev/spelaiondb/blob/dev/docs/plugin-protocol.md)
(version 1.4): JSON-RPC for control, rows as Arrow through Arrow's Java library.

What an engine has through the bridge is what JDBC's metadata gives: schemas, tables and views,
their columns, keys and indexes, results, cancel, imports. **No read-only mode and no agents.**

## What a database file cannot make it run

A file someone sends you can define code that its engine runs when the file opens or when a
query reads it. In the bridge none of it runs:

- **H2's `INIT`** and every other setting in a URL: SpelaionDB writes the URL from the form's
  fields, and the bridge refuses one with settings of its own, another subprotocol or a path
  that is not absolute and on this machine.
- **Java functions, triggers and aggregates** named by class (H2's `CREATE ALIAS … FOR`,
  `CREATE TRIGGER … CALL`, HSQLDB's `EXTERNAL NAME 'CLASSPATH:…'`): no class may be loaded for
  them (HSQLDB always allows `java.lang.Math`).
- **Functions and triggers written as source code** (H2's `AS $$ … $$`): never compiled.
- **H2's linked tables**: never connect.
- **HSQLDB's Java triggers**: their classes are never loaded.

So H2's full-text search, which is Java triggers and functions, does not work through the bridge.

The tests try to get around each of these, with H2 and HSQLDB as published as their control:
the same files run the code there.

### What it does not stop

Some of H2's and HSQLDB's own functions read or write files or connect to other databases
(H2's `FILE_WRITE`, `CSVWRITE`, `LINK_SCHEMA`; HSQLDB's text tables). Typed by you, they do what
you ask. **Called from a view, a default or a check in a file someone sent, they run when you
read it**: open files you do not trust with that in mind. This is tracked in SpelaionDB's
tracker (SDB-317's notes).

## Working on it

```bash
cargo test
```

builds the jar (it needs a JDK 17 or later, `curl` and the network the first time), and runs
the conformance set, the engines' tests and the barriers' tests against the real program. To
try the plugin with SpelaionDB, point a development build of it at the program
(`SPELAION_DEV_PLUGIN_H2` and `SPELAION_DEV_PLUGIN_HSQLDB`, in SpelaionDB's repository; a release
build ignores them).

`AGENTS.md` has the rules. Reports and questions go to
[SpelaionDB's issues](https://github.com/spelaion-dev/spelaiondb/issues).
