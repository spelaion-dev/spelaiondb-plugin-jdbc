/*
 * Part of spelaiondb-plugin-jdbc, Apache-2.0. Written for the bridge, not taken from H2: it
 * replaces H2's own class of this name inside the bridge's jar.
 */
package org.h2.expression.function;

import org.h2.api.ErrorCode;
import org.h2.engine.SessionLocal;
import org.h2.expression.Expression;
import org.h2.expression.ExpressionVisitor;
import org.h2.message.DbException;
import org.h2.tools.Csv;
import org.h2.value.TypeInfo;
import org.h2.value.Value;

/**
 * H2's {@code CSVWRITE}, which writes a query's rows to any path: in the bridge it refuses, typed
 * or stored (SpelaionDB's ADR-093). It keeps its type, so a view that names it still compiles.
 */
public final class CSVWriteFunction extends FunctionN {
    /** Read by the bridge at start: it refuses to run with H2's own class here. */
    public static final boolean SPELAION_PATCHED = true;

    public CSVWriteFunction() {
        super(new Expression[4]);
    }

    @Override
    public Value getValue(SessionLocal session) {
        throw FileFunction.Refused.function("CSVWRITE");
    }

    /** Kept for H2's callers; nothing in the bridge reaches it. */
    public static void setCsvDelimiterEscape(Csv csv, String fieldSeparator, String fieldDelimiter,
            String escapeCharacter) {
        throw FileFunction.Refused.function("CSVWRITE");
    }

    @Override
    public Expression optimize(SessionLocal session) {
        optimizeArguments(session, false);
        if (args.length < 2 || args.length > 8) {
            throw DbException.get(ErrorCode.INVALID_PARAMETER_COUNT_2, getName(), "2..8");
        }
        type = TypeInfo.TYPE_INTEGER;
        return this;
    }

    @Override
    public String getName() {
        return "CSVWRITE";
    }

    @Override
    public boolean isEverything(ExpressionVisitor visitor) {
        switch (visitor.getType()) {
            case ExpressionVisitor.DETERMINISTIC:
            case ExpressionVisitor.QUERY_COMPARABLE:
            case ExpressionVisitor.READONLY:
                return false;
            default:
                return super.isEverything(visitor);
        }
    }
}
