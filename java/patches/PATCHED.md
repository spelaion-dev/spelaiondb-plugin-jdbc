# The drivers' classes the bridge replaces

Each file here takes the place of the driver's class of the same name in the bridge's jar
(`build.rs` puts the compiled patch in and leaves the driver's class, and its nested classes,
out). They exist so a database file someone sent runs no code (SpelaionDB's ADR-059) and reaches
no file or address outside its folder through H2's own functions (ADR-093). The bridge
refuses to start unless each is the one loaded (`Hardening.check`, through the field
`SPELAION_PATCHED`).

| File | Replaces | Why |
|---|---|---|
| `org/h2/util/SourceCompiler.java` | H2 2.5.252's class, **written for the bridge** (Apache-2.0) | H2 compiles a function's or a trigger's source (`AS $$ … $$`) with the JDK's compiler, a `javac` process or a script engine, and runs it; a trigger is loaded when the file opens. This one compiles nothing: every method that would refuses with H2's "access denied to class". |
| `org/h2/table/TableLinkConnection.java` | H2 2.5.252's class, **written for the bridge** (Apache-2.0) | A linked table connects to any JDBC URL when the file opens; another H2 URL can carry an `INIT`. This one never connects: `open` refuses. |
| `org/hsqldb/TriggerDef.java` | HSQLDB 2.7.4's own source, **patched** (BSD, its licence kept at the top) | HSQLDB loads, initialises and instantiates a Java trigger's class when the file opens. The patch, marked `SPELAION PATCH`, keeps the trigger as one whose class was not found: listed, firing nothing. |
| `org/h2/expression/function/FileFunction.java` | H2 2.5.252's class, **written for the bridge** (Apache-2.0) | `FILE_READ` reads any file or URL and `FILE_WRITE` writes any path, from a view, a default, a check or a generated column. This one keeps both functions' names and types, so a view naming them still compiles, and refuses when evaluated. |
| `org/h2/expression/function/CSVWriteFunction.java` | H2 2.5.252's class, **written for the bridge** (Apache-2.0) | `CSVWRITE` writes a query's rows to any path. This one keeps its type and refuses when evaluated. |
| `org/h2/expression/function/table/CSVReadFunction.java` | H2 2.5.252's class, **written for the bridge** (Apache-2.0) | `CSVREAD` reads any file or URL, already when a view naming it is compiled as the file opens. This one refuses before reading anything, also when H2 asks for its columns. |
| `org/h2/expression/function/table/LinkSchemaFunction.java` | H2 2.5.252's class, **written for the bridge** (Apache-2.0) | `LINK_SCHEMA` connects to any JDBC URL (another H2 URL can carry an `INIT`) and links its tables. This one refuses, as a linked table never connects. |

## When a driver moves to a new version

1. Read the new version's class for each file above (`javap -cp <jar> <class>` and its source):
   the replacement must have every method the driver calls on it, with the same signature
   (`grep` the driver's sources for the class name).
2. For `TriggerDef.java`, take the new version's source and apply the patch again: the
   constructor that took `triggerClassName` loads nothing.
3. `cargo test`: `tests/barriers.rs`, `tests/patches.rs` and `tests/stored_functions.rs` open
   files that would run code or reach a file or an address with the published driver (their
   control) and must do none of it through the bridge.
4. Look for new functions or stored objects that reach files or the network (the new version's
   function list and changelog): one that a view, a default or a check can call is closed here
   too, with its test.
