package dev.spelaion.jdbc;

import com.fasterxml.jackson.databind.JsonNode;
import com.fasterxml.jackson.databind.ObjectMapper;
import com.fasterxml.jackson.databind.node.JsonNodeFactory;
import com.fasterxml.jackson.databind.node.ObjectNode;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.nio.channels.Channels;
import java.sql.Connection;
import java.sql.ResultSet;
import java.sql.SQLException;
import java.sql.SQLWarning;
import java.sql.Statement;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.Semaphore;
import java.util.concurrent.TimeUnit;
import org.apache.arrow.memory.BufferAllocator;
import org.apache.arrow.memory.RootAllocator;
import org.apache.arrow.vector.FieldVector;
import org.apache.arrow.vector.VectorSchemaRoot;
import org.apache.arrow.vector.ipc.ArrowStreamWriter;
import org.apache.arrow.vector.types.pojo.Field;
import org.apache.arrow.vector.types.pojo.Schema;

/**
 * SpelaionDB's plugin protocol ({@code docs/plugin-protocol.md}) over standard input and
 * output: JSON-RPC 2.0 messages for control, Arrow IPC for rows, in frames.
 *
 * <p>One thread reads the input. What must keep the order it was read in is done there: a
 * session's place when its {@code connect} arrives (so a {@code close} that follows finds it), a
 * statement becoming its session's current one, a {@code cancel}, credit and drops. Everything
 * else runs on threads of its own, and each request is answered when it is done.
 */
final class Server {
    /** The protocol version this bridge speaks: SpelaionDB's plugin SDK 0.5.0's. */
    static final int MAJOR = 1;
    static final int MINOR = 4;
    /** Record batches a stream may have sent without credit given back. */
    static final int CREDIT = 8;
    /** A batch is sent once it holds about this many bytes, even with fewer rows than asked. */
    static final long BATCH_BYTES = 16L << 20;
    /** How long ending may take before the bridge exits anyway (the protocol's 30 seconds). */
    static final long END_SECONDS = 25;

    private static final JsonNodeFactory JSON = JsonNodeFactory.instance;
    private final ObjectMapper mapper = new ObjectMapper();
    private final InputStream in;
    private final Frames.Writer out;
    private final String version;
    private final BufferAllocator allocator = new RootAllocator();
    private final ExecutorService pool = Executors.newCachedThreadPool(runnable -> {
        Thread thread = new Thread(runnable, "spelaion-request");
        thread.setDaemon(true);
        return thread;
    });

    /** Each session, by the id the core chose: a place taken at {@code connect}. */
    private final Map<Long, Slot> sessions = new ConcurrentHashMap<>();
    /** The result streams being sent, by id. */
    private final Map<Long, Outgoing> streams = new ConcurrentHashMap<>();
    /** The rows of an import, arrived before their {@code insert_rows}, by stream. */
    private final Map<Long, ByteArrayOutputStream> incoming = new ConcurrentHashMap<>();

    /** Sessions being closed: ending waits for them, so a database file is let go of whole. */
    private final java.util.Set<Thread> closing = ConcurrentHashMap.newKeySet();

    private volatile boolean stopping;

    Server(InputStream in, Frames.Writer out, String version) {
        this.in = in;
        this.out = out;
        this.version = version;
    }

    /** A session's place: still connecting, open, or closed by the core. */
    private static final class Slot {
        volatile Session session;
        volatile boolean closed;
    }

    /** A stream being sent: its credit, and whether the core dropped it. */
    static final class Outgoing {
        final Semaphore credit = new Semaphore(CREDIT);
        volatile boolean dropped;

        void drop() {
            dropped = true;
            credit.release(Integer.MAX_VALUE / 2);
        }
    }

    /** Serves until the input closes, then ends as the protocol says. */
    void run() {
        try {
            while (true) {
                Frames.Frame frame = Frames.read(in);
                if (frame == null) {
                    break;
                }
                switch (frame.kind()) {
                    case Frames.MESSAGE -> message(frame.payload());
                    case Frames.DATA -> data(frame.payload());
                    default -> throw new IOException("a frame of kind " + frame.kind());
                }
            }
        } catch (IOException e) {
            Log.line("the input is not the protocol any more: " + e.getMessage());
        }
        end();
    }

    // ---- What the input brings ----

    private void data(byte[] payload) throws IOException {
        if (payload.length < 9) {
            throw new IOException("a data frame without its stream");
        }
        long stream = 0;
        for (int i = 7; i >= 0; i--) {
            stream = stream << 8 | (payload[i] & 0xff);
        }
        boolean start = (payload[8] & Frames.START) != 0;
        ByteArrayOutputStream rows = start
                ? incoming.compute(stream, (k, v) -> new ByteArrayOutputStream())
                : incoming.computeIfAbsent(stream, k -> new ByteArrayOutputStream());
        synchronized (rows) {
            rows.write(payload, 9, payload.length - 9);
        }
    }

    private void message(byte[] payload) {
        JsonNode message;
        try {
            message = mapper.readTree(payload);
        } catch (IOException e) {
            Log.line("a message that is not JSON: " + e.getMessage());
            return;
        }
        String method = message.path("method").asText(null);
        JsonNode params = message.path("params");
        if (method == null) {
            // A response: the core sends none to plugins.
            return;
        }
        if (!message.hasNonNull("id")) {
            notification(method, params);
            return;
        }
        long id = message.get("id").asLong();
        switch (method) {
            case "initialize" -> reply(id, initialize(params));
            case "connect" -> connect(id, params);
            case "close" -> close(id, params);
            case "execute" -> execute(id, params);
            case "cancel" -> cancel(id, params);
            case "create_database" -> later(id, () -> createDatabase(params));
            case "insert_rows" -> later(id, () -> insertRows(params));
            default -> {
                Request request = catalogRequest(method, params);
                if (request == null) {
                    error(id, -32601, "unknown method: " + method, null);
                } else {
                    later(id, request);
                }
            }
        }
    }

    private void notification(String method, JsonNode params) {
        Outgoing stream = streams.get(params.path("stream").asLong(-1));
        if (stream == null) {
            return;
        }
        switch (method) {
            case "stream.credit" -> stream.credit.release(Math.max(0, params.path("batches").asInt(0)));
            case "stream.drop" -> stream.drop();
            default -> {}
        }
    }

    private ObjectNode initialize(JsonNode params) {
        int chosen = -1;
        for (JsonNode offered : params.path("protocols")) {
            if (offered.path("major").asInt(-1) == MAJOR) {
                chosen = Math.max(chosen, Math.min(offered.path("minor").asInt(0), MINOR));
            }
        }
        if (chosen < 0) {
            return null;
        }
        ObjectNode result = JSON.objectNode();
        result.putObject("protocol").put("major", MAJOR).put("minor", chosen);
        result.putObject("plugin").put("name", "spelaiondb-plugin-jdbc").put("version", version);
        Engine.names().forEach(result.putArray("engines")::add);
        result.put("credit", CREDIT);
        return result;
    }

    // ---- Answers ----

    private void send(ObjectNode message) {
        if (stopping) {
            return;
        }
        message.put("jsonrpc", "2.0");
        try {
            out.message(mapper.writeValueAsBytes(message));
        } catch (IOException e) {
            Log.line("a message could not be written: " + e.getMessage());
        }
    }

    private void reply(long id, ObjectNode result) {
        if (result == null) {
            ObjectNode data = JSON.objectNode();
            data.putArray("protocols").addObject().put("major", MAJOR).put("minor", MINOR);
            error(id, -32001, "this plugin speaks protocol " + MAJOR + "." + MINOR, data);
            return;
        }
        ObjectNode message = JSON.objectNode();
        message.put("id", id);
        message.set("result", result);
        send(message);
    }

    private void error(long id, long code, String text, ObjectNode data) {
        ObjectNode message = JSON.objectNode();
        message.put("id", id);
        ObjectNode error = message.putObject("error");
        error.put("code", code);
        error.put("message", text);
        if (data != null) {
            error.set("data", data);
        }
        send(message);
    }

    private void fail(long id, DriverError e) {
        error(id, -32000, e.getMessage() == null ? e.kind.wire : e.getMessage(), e.data());
    }

    private void notify(String method, ObjectNode params) {
        ObjectNode message = JSON.objectNode();
        message.put("method", method);
        message.set("params", params);
        send(message);
    }

    /** A request whose answer is a JSON object, or a driver's error. */
    @FunctionalInterface
    private interface Request {
        ObjectNode answer() throws SQLException, DriverError;
    }

    private void later(long id, Request request) {
        pool.execute(() -> {
            try {
                reply(id, request.answer());
            } catch (DriverError e) {
                fail(id, e);
            } catch (SQLException e) {
                fail(id, DriverError.database(e));
            } catch (RuntimeException | OutOfMemoryError e) {
                // Answered even when something breaks: the core never waits for ever.
                Log.line("a request failed: " + e);
                fail(id, DriverError.other("the JDBC bridge failed: " + e));
            }
        });
    }

    private Session session(JsonNode params) throws DriverError {
        long id = params.path("session").asLong(-1);
        Slot slot = sessions.get(id);
        if (slot == null || slot.session == null) {
            throw DriverError.connection("session " + id + " is not open");
        }
        return slot.session;
    }

    // ---- Sessions ----

    private void connect(long id, JsonNode params) {
        long session = params.path("session").asLong(-1);
        Slot slot = new Slot();
        if (sessions.putIfAbsent(session, slot) != null) {
            error(id, -32600, "session " + session + " is already open", null);
            return;
        }
        pool.execute(() -> {
            Connection connection = null;
            try {
                Engine engine = Engine.named(params.path("engine").asText());
                JsonNode options = params.path("options");
                if (options.isObject() && options.size() > 0) {
                    throw DriverError.other(engine.wire + " has no setting called "
                            + options.fieldNames().next());
                }
                if (params.path("read_only").asBoolean(false)) {
                    throw DriverError.other(engine.wire + " through the JDBC bridge has no read-only mode");
                }
                String url = engine.connectUrl(params.path("database").asText(null));
                // A session closed just before may still be writing its file and letting go of
                // it (HSQLDB refuses a connection while it does): opening waits for it.
                for (Thread closing : List.copyOf(this.closing)) {
                    try {
                        closing.join(TimeUnit.SECONDS.toMillis(END_SECONDS));
                    } catch (InterruptedException e) {
                        Thread.currentThread().interrupt();
                        break;
                    }
                }
                try {
                    connection = engine.open(url, params.path("user").asText(""),
                            params.path("password").isNull() ? null : params.path("password").asText(null));
                } catch (SQLException e) {
                    throw DriverError.connecting(e);
                }
                if (slot.closed) {
                    // The core gave up on it: closed here, never handed out.
                    connection.close();
                    return;
                }
                slot.session = new Session(session, engine, connection);
                if (slot.closed) {
                    closeLater(slot.session);
                    return;
                }
                ObjectNode result = JSON.objectNode();
                ObjectNode capabilities = result.putObject("capabilities");
                capabilities.put("transactions", false);
                capabilities.put("cancel", true);
                capabilities.put("explain", false);
                capabilities.put("editable_results", false);
                capabilities.put("schemas", true);
                capabilities.put("insert_rows", true);
                capabilities.put("bound_params", false);
                capabilities.put("insert_bytes", false);
                reply(id, result);
            } catch (DriverError e) {
                sessions.remove(session, slot);
                fail(id, e);
            } catch (SQLException | RuntimeException e) {
                sessions.remove(session, slot);
                fail(id, DriverError.connection(String.valueOf(e.getMessage())));
            }
        });
    }

    private void close(long id, JsonNode params) {
        Slot slot = sessions.remove(params.path("session").asLong(-1));
        if (slot != null) {
            slot.closed = true;
            Session session = slot.session;
            if (session != null) {
                closeLater(session);
            }
        }
        reply(id, JSON.objectNode());
    }

    /**
     * Closes a session on a thread of its own, which ending waits for: closing the last session
     * of an H2 or HSQLDB file is when it writes what it holds and lets go of its lock.
     */
    private void closeLater(Session session) {
        Thread thread = new Thread(() -> {
            try {
                session.close();
            } finally {
                closing.remove(Thread.currentThread());
            }
        }, "spelaion-close");
        closing.add(thread);
        thread.start();
    }

    private ObjectNode createDatabase(JsonNode params) throws DriverError {
        Engine engine = Engine.named(params.path("engine").asText());
        String url = engine.createUrl(params.path("database").asText(null));
        try (Connection connection = engine.open(url, engine.creator, "")) {
            connection.getMetaData();
        } catch (SQLException e) {
            throw DriverError.other("the database could not be created: " + e.getMessage());
        }
        return JSON.objectNode();
    }

    // ---- Statements ----

    private void execute(long id, JsonNode params) {
        long stream = params.path("stream").asLong(-1);
        Session session;
        try {
            session = session(params);
        } catch (DriverError e) {
            fail(id, e);
            return;
        }
        // Its turn is taken now, as it is read: a cancel read after it is for it.
        Session.Run run = session.begin();
        Outgoing outgoing = new Outgoing();
        streams.put(stream, outgoing);
        pool.execute(() -> runStatement(id, session, run, stream, outgoing, params));
    }

    private void cancel(long id, JsonNode params) {
        try {
            Session.Run run = session(params).current();
            if (run != null) {
                run.cancel();
            }
            reply(id, JSON.objectNode());
        } catch (DriverError e) {
            fail(id, e);
        }
    }

    private void runStatement(long id, Session session, Session.Run run, long stream,
            Outgoing outgoing, JsonNode params) {
        String kind = params.path("run").path("kind").asText("statement");
        String refused = switch (kind) {
            case "statement" -> null;
            case "bound" -> "this connection cannot bind parameters";
            case "plan" -> "this engine has no multi-batch plan protocol";
            case "request" -> "this engine does not run requests: it is queried with SQL";
            default -> "a statement cannot run as " + kind;
        };
        if (refused != null) {
            run.end();
            streams.remove(stream);
            fail(id, DriverError.other(refused));
            return;
        }
        String sql = params.path("sql").asText("");
        int batchSize = Math.max(1, params.path("batch_size").asInt(10_000));
        Statement statement;
        try {
            statement = run.start(session.connection);
        } catch (DriverError e) {
            run.end();
            streams.remove(stream);
            fail(id, e);
            return;
        } catch (SQLException e) {
            run.end();
            streams.remove(stream);
            fail(id, DriverError.running(e, false));
            return;
        }
        reply(id, JSON.objectNode());
        try (statement) {
            Long rowsAffected = null;
            boolean isResult = statement.execute(sql);
            boolean dropped = false;
            while (true) {
                notices(stream, statement.getWarnings());
                statement.clearWarnings();
                if (isResult) {
                    try (ResultSet rs = statement.getResultSet()) {
                        if (!sendResult(rs, stream, outgoing, batchSize)) {
                            dropped = true;
                            break;
                        }
                    }
                } else {
                    int count = statement.getUpdateCount();
                    if (count < 0) {
                        break;
                    }
                    rowsAffected = (rowsAffected == null ? 0 : rowsAffected) + count;
                }
                isResult = statement.getMoreResults();
            }
            if (!dropped) {
                if (run.cancelled()) {
                    streamError(stream, DriverError.cancelled());
                } else {
                    ObjectNode done = JSON.objectNode().put("stream", stream);
                    if (rowsAffected == null) {
                        done.putNull("rows_affected");
                    } else {
                        done.put("rows_affected", rowsAffected);
                    }
                    notify("stream.done", done);
                }
            }
        } catch (SQLException e) {
            streamError(stream, DriverError.running(e, run.cancelled()));
        } catch (DriverError e) {
            streamError(stream, e);
        } catch (IOException e) {
            // Arrow's writer, into memory: only a bug gets here.
            streamError(stream, DriverError.other("the rows could not be encoded: " + e.getMessage()));
        } catch (RuntimeException | OutOfMemoryError e) {
            Log.line("a statement failed: " + e);
            streamError(stream, DriverError.other("the JDBC bridge failed: " + e));
        } finally {
            run.end();
            streams.remove(stream);
            notify("stream.end", JSON.objectNode().put("stream", stream));
        }
    }

    private void streamError(long stream, DriverError e) {
        ObjectNode params = JSON.objectNode().put("stream", stream);
        params.set("error", e.data());
        notify("stream.error", params);
    }

    private void notices(long stream, SQLWarning warning) {
        for (; warning != null; warning = warning.getNextWarning()) {
            notify("stream.notice", JSON.objectNode()
                    .put("stream", stream)
                    .put("severity", "WARNING")
                    .put("message", String.valueOf(warning.getMessage())));
        }
    }

    /**
     * One result set: its schema, then its rows in record batches, each sent only with credit.
     * Returns false when the core dropped the stream.
     */
    private boolean sendResult(ResultSet rs, long stream, Outgoing outgoing, int batchSize)
            throws SQLException, DriverError, IOException {
        List<Columns.Column> columns = Columns.of(rs.getMetaData());
        List<Field> fields = new ArrayList<>();
        for (Columns.Column column : columns) {
            fields.add(column.field());
        }
        try (BufferAllocator results = allocator.newChildAllocator("result", 0, Long.MAX_VALUE);
                VectorSchemaRoot root = VectorSchemaRoot.create(new Schema(fields), results)) {
            ByteArrayOutputStream bytes = new ByteArrayOutputStream();
            ArrowStreamWriter writer = new ArrowStreamWriter(root, null, Channels.newChannel(bytes));
            writer.start();
            out.data(stream, true, bytes.toByteArray());
            bytes.reset();
            List<FieldVector> vectors = root.getFieldVectors();
            boolean more = true;
            while (more) {
                // Waits for credit before reading more from the database.
                try {
                    outgoing.credit.acquire();
                } catch (InterruptedException e) {
                    Thread.currentThread().interrupt();
                    return false;
                }
                if (outgoing.dropped) {
                    return false;
                }
                root.allocateNew();
                int rows = 0;
                long size = 0;
                while (rows < batchSize && size < BATCH_BYTES) {
                    if (!rs.next()) {
                        more = false;
                        break;
                    }
                    for (int i = 0; i < columns.size(); i++) {
                        size += Columns.read(rs, i + 1, columns.get(i), vectors.get(i), rows);
                    }
                    rows++;
                }
                if (rows == 0) {
                    outgoing.credit.release();
                    break;
                }
                root.setRowCount(rows);
                writer.writeBatch();
                out.data(stream, false, bytes.toByteArray());
                bytes.reset();
            }
        }
        return true;
    }

    // ---- Importing rows ----

    private ObjectNode insertRows(JsonNode params) throws SQLException, DriverError {
        Session session = session(params);
        long stream = params.path("stream").asLong(-1);
        ByteArrayOutputStream rows = incoming.remove(stream);
        if (rows == null) {
            throw DriverError.other("no rows arrived on stream " + stream);
        }
        byte[] bytes;
        synchronized (rows) {
            bytes = rows.toByteArray();
        }
        return JSON.objectNode().put("rows", Insert.rows(session, params.path("target"), bytes, allocator));
    }

    // ---- The catalog ----

    private static final ObjectNode NO_DATABASE = JSON.objectNode().putNull("database");

    private Request catalogRequest(String method, JsonNode params) {
        return switch (method) {
            case "server_version" -> () -> new Catalog(session(params)).serverVersion();
            case "keep_alive" -> () -> {
                Session session = session(params);
                if (!session.connection.isValid(5)) {
                    throw DriverError.connection("the database is closed");
                }
                return JSON.objectNode().put("state", session.connection.getAutoCommit() ? "alive" : "in-transaction");
            };
            case "transaction_state" -> () -> JSON.objectNode()
                    .put("state", session(params).connection.getAutoCommit() ? "idle" : "open");
            case "database_context" -> () -> {
                session(params);
                return NO_DATABASE.deepCopy();
            };
            case "current_database", "select_database", "list_databases" -> () -> {
                session(params);
                throw DriverError.other("changing database is not supported");
            };
            case "list_schemas" -> () -> {
                ObjectNode result = JSON.objectNode();
                result.set("schemas", new Catalog(session(params)).schemas(params.get("filter")));
                return result;
            };
            case "list_objects" -> () -> {
                ObjectNode result = JSON.objectNode();
                result.set("objects", new Catalog(session(params))
                        .objects(needs(params, "schema"), params.get("filter")));
                return result;
            };
            case "describe_table" -> () -> {
                ObjectNode result = JSON.objectNode();
                result.set("table", new Catalog(session(params))
                        .table(needs(params, "schema"), needs(params, "name")));
                return result;
            };
            case "describe_tables" -> () -> {
                session(params);
                return JSON.objectNode().putNull("tables");
            };
            case "list_referencing_keys" -> () -> {
                ObjectNode result = JSON.objectNode();
                result.set("keys", new Catalog(session(params))
                        .referencingKeys(needs(params, "schema"), needs(params, "name")));
                return result;
            };
            case "list_columns" -> () -> {
                ObjectNode result = JSON.objectNode();
                result.set("columns", new Catalog(session(params)).columns(needs(params, "schema")));
                return result;
            };
            case "list_schema_objects", "list_server_objects" -> () -> {
                session(params);
                ObjectNode result = JSON.objectNode();
                result.putArray("objects");
                return result;
            };
            case "object_properties" -> () -> {
                session(params);
                ObjectNode result = JSON.objectNode();
                result.putArray("properties");
                return result;
            };
            case "table_partitions" -> () -> {
                session(params);
                return JSON.objectNode().putNull("partitioning");
            };
            case "object_dependencies" -> () -> {
                session(params);
                return JSON.objectNode().putNull("dependencies");
            };
            case "object_definition" -> refusal(params, "this engine has no object definitions");
            case "relation_definition" -> refusal(params, "this engine has no table definitions");
            case "procedure_call" -> refusal(params, "this engine has no procedures");
            case "server_object_definition" ->
                refusal(params, "this engine has no definitions for objects outside a schema");
            default -> null;
        };
    }

    private Request refusal(JsonNode params, String message) {
        return () -> {
            session(params);
            throw DriverError.other(message);
        };
    }

    private static String needs(JsonNode params, String name) throws DriverError {
        JsonNode value = params.get(name);
        if (value == null || !value.isTextual()) {
            throw DriverError.other("the request has no " + name);
        }
        return value.asText();
    }

    // ---- Ending ----

    /**
     * The input closed: nothing more is read or answered, every session's statement is stopped
     * and its connection closed (a database file writes what it holds and is let go of), then
     * the bridge exits, after at most {@link #END_SECONDS} whatever happens.
     */
    private void end() {
        stopping = true;
        Thread watchdog = new Thread(() -> {
            try {
                Thread.sleep(TimeUnit.SECONDS.toMillis(END_SECONDS));
            } catch (InterruptedException e) {
                return;
            }
            Log.line("ending took too long: exiting anyway");
            Runtime.getRuntime().halt(0);
        }, "spelaion-end");
        watchdog.setDaemon(true);
        watchdog.start();
        for (Outgoing stream : streams.values()) {
            stream.drop();
        }
        for (Slot slot : sessions.values()) {
            slot.closed = true;
            Session session = slot.session;
            if (session != null) {
                closeLater(session);
            }
        }
        sessions.clear();
        // Every close, those the core asked for before its input ended too.
        while (!closing.isEmpty()) {
            for (Thread thread : List.copyOf(closing)) {
                try {
                    thread.join();
                } catch (InterruptedException e) {
                    return;
                }
            }
        }
    }
}
