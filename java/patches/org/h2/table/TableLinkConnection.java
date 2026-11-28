/*
 * Part of spelaiondb-plugin-jdbc, Apache-2.0. Written for the bridge, not taken from H2: it
 * replaces H2's own class of this name inside the bridge's jar.
 */
package org.h2.table;

import java.sql.Connection;
import java.util.HashMap;
import org.h2.api.ErrorCode;
import org.h2.message.DbException;

/**
 * H2's linked tables ({@code CREATE LINKED TABLE}) connect to another database through any JDBC
 * URL, and a file that has one connects when it opens: another H2 URL can carry an {@code INIT}
 * that runs a script, a driver may load what its URL names. In the bridge a linked table never
 * connects (SpelaionDB's ADR-059): the file opens, and the table fails when it is read.
 *
 * <p>It has the methods H2 2.5's {@code Database} and {@code TableLink} call on the class it
 * replaces. {@link #open} always fails, so no instance exists.
 */
public class TableLinkConnection {
    /** Read by the bridge at start: it refuses to run with H2's own class here. */
    public static final boolean SPELAION_PATCHED = true;

    private TableLinkConnection() {}

    public static TableLinkConnection open(
            HashMap<TableLinkConnection, TableLinkConnection> map,
            String driver, String url, String user, String password,
            boolean shareLinkedConnections) {
        throw DbException.get(ErrorCode.ACCESS_DENIED_TO_CLASS_1,
                "a linked table (SpelaionDB's JDBC bridge opens no connection a database names)");
    }

    @Override
    public int hashCode() {
        return 0;
    }

    @Override
    public boolean equals(Object o) {
        return o == this;
    }

    Connection getConnection() {
        throw new IllegalStateException("a linked table never connects");
    }

    void close(boolean force) {
        // Never opened.
    }

    public void setAutoCommit(boolean mode) {
        // Never opened.
    }

    public boolean getAutocommit() {
        return true;
    }
}
