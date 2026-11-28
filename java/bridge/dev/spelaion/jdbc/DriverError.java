package dev.spelaion.jdbc;

import com.fasterxml.jackson.databind.node.JsonNodeFactory;
import com.fasterxml.jackson.databind.node.ObjectNode;
import java.sql.SQLException;
import java.sql.SQLTimeoutException;

/**
 * A driver's error on the wire ({@code docs/plugin-protocol.md}, "Errors"): {@code data.kind}
 * is {@code connection}, {@code database}, {@code cancelled}, {@code decode} or {@code other}.
 */
final class DriverError extends Exception {
    enum Kind {
        CONNECTION("connection"),
        DATABASE("database"),
        CANCELLED("cancelled"),
        DECODE("decode"),
        OTHER("other");

        final String wire;

        Kind(String wire) {
            this.wire = wire;
        }
    }

    final Kind kind;
    final String code;
    final String typeName;

    private DriverError(Kind kind, String message, String code, String typeName) {
        super(message);
        this.kind = kind;
        this.code = code;
        this.typeName = typeName;
    }

    static DriverError connection(String message) {
        return new DriverError(Kind.CONNECTION, message, null, null);
    }

    static DriverError other(String message) {
        return new DriverError(Kind.OTHER, message, null, null);
    }

    static DriverError cancelled() {
        return new DriverError(Kind.CANCELLED, "the statement was cancelled", null, null);
    }

    static DriverError decode(String typeName, String message) {
        return new DriverError(Kind.DECODE, message, null, typeName);
    }

    /** What the server refused, with its SQLSTATE. */
    static DriverError database(SQLException e) {
        return new DriverError(Kind.DATABASE, message(e), e.getSQLState(), null);
    }

    /** A failure to open a session: the connection could not be made. */
    static DriverError connecting(SQLException e) {
        return new DriverError(Kind.CONNECTION, message(e), null, null);
    }

    /** A statement's failure: cancelled when it was cancelled, the server's error otherwise. */
    static DriverError running(SQLException e, boolean cancelled) {
        if (cancelled || e instanceof SQLTimeoutException) {
            return cancelled();
        }
        String state = e.getSQLState();
        if (state != null && state.startsWith("08")) {
            return new DriverError(Kind.CONNECTION, message(e), null, null);
        }
        return database(e);
    }

    private static String message(SQLException e) {
        String message = e.getMessage();
        return message == null || message.isBlank() ? e.getClass().getSimpleName() : message;
    }

    /** The error as {@code data}: the object a {@code stream.error} carries too. */
    ObjectNode data() {
        ObjectNode data = JsonNodeFactory.instance.objectNode();
        data.put("kind", kind.wire);
        switch (kind) {
            case CONNECTION, OTHER -> data.put("message", getMessage());
            case DATABASE -> {
                data.put("message", getMessage());
                data.put("code", code);
                data.putNull("detail");
                data.putNull("hint");
                data.putNull("position");
            }
            case CANCELLED -> {}
            case DECODE -> {
                data.put("type_name", typeName);
                data.put("message", getMessage());
            }
        }
        return data;
    }
}
