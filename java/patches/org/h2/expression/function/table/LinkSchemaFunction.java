/*
 * Part of spelaiondb-plugin-jdbc, Apache-2.0. Written for the bridge, not taken from H2: it
 * replaces H2's own class of this name inside the bridge's jar.
 */
package org.h2.expression.function.table;

import org.h2.api.ErrorCode;
import org.h2.engine.SessionLocal;
import org.h2.expression.Expression;
import org.h2.message.DbException;
import org.h2.result.ResultInterface;

/**
 * H2's {@code LINK_SCHEMA}, which connects to any JDBC URL (another H2 URL can carry an
 * {@code INIT}) and links its tables: in the bridge it refuses, typed or stored (SpelaionDB's ADR-093), as a
 * linked table never connects.
 */
public final class LinkSchemaFunction extends TableFunction {
    /** Read by the bridge at start: it refuses to run with H2's own class here. */
    public static final boolean SPELAION_PATCHED = true;

    public LinkSchemaFunction() {
        super(new Expression[6]);
    }

    @Override
    public ResultInterface getValue(SessionLocal session) {
        throw refused();
    }

    @Override
    public ResultInterface getValueTemplate(SessionLocal session) {
        throw refused();
    }

    private static DbException refused() {
        return DbException.get(ErrorCode.ACCESS_DENIED_TO_CLASS_1,
                "LINK_SCHEMA (SpelaionDB's JDBC bridge opens no connection a database names)");
    }

    @Override
    public void optimize(SessionLocal session) {
        super.optimize(session);
        if (args.length != 6) {
            throw DbException.get(ErrorCode.INVALID_PARAMETER_COUNT_2, getName(), "6");
        }
    }

    @Override
    public String getName() {
        return "LINK_SCHEMA";
    }

    @Override
    public boolean isDeterministic() {
        return false;
    }
}
