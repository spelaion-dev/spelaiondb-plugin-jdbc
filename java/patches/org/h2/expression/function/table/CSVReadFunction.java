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
 * H2's {@code CSVREAD}, which reads any file or URL, and reads it already when a view that names
 * it is compiled, which happens when the database opens (SpelaionDB's ADR-093): in the bridge it refuses, typed
 * or stored, before reading anything.
 */
public final class CSVReadFunction extends TableFunction {
    /** Read by the bridge at start: it refuses to run with H2's own class here. */
    public static final boolean SPELAION_PATCHED = true;

    public CSVReadFunction() {
        super(new Expression[4]);
    }

    @Override
    public ResultInterface getValue(SessionLocal session) {
        throw refused();
    }

    @Override
    public ResultInterface getValueTemplate(SessionLocal session) {
        throw refused();
    }

    static DbException refused() {
        return DbException.get(ErrorCode.ACCESS_DENIED_TO_CLASS_1,
                "CSVREAD (SpelaionDB's JDBC bridge reads no file and reaches no address a database names)");
    }

    @Override
    public void optimize(SessionLocal session) {
        super.optimize(session);
    }

    @Override
    public String getName() {
        return "CSVREAD";
    }

    @Override
    public boolean isDeterministic() {
        return false;
    }
}
