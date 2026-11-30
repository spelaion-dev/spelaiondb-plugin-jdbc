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
import org.h2.value.TypeInfo;
import org.h2.value.Value;

/**
 * H2's {@code FILE_READ} (a file, or any URL) and {@code FILE_WRITE} (any path), which a view, a
 * default, a check or a generated column of a file someone sent can call (SpelaionDB's ADR-093). In the bridge
 * they refuse, typed or stored: the bridge cannot tell the two apart. They keep their types, so a
 * view that names them still compiles, and fails when it is read.
 */
public final class FileFunction extends Function1_2 {
    /** Read by the bridge at start: it refuses to run with H2's own class here. */
    public static final boolean SPELAION_PATCHED = true;

    public static final int FILE_READ = 0;
    public static final int FILE_WRITE = 1;

    private static final String[] NAMES = {"FILE_READ", "FILE_WRITE"};

    private final int function;

    public FileFunction(Expression arg1, Expression arg2, int function) {
        super(arg1, arg2);
        this.function = function;
    }

    @Override
    public Value getValue(SessionLocal session) {
        throw Refused.function(NAMES[function]);
    }

    @Override
    public Expression optimize(SessionLocal session) {
        left = left.optimize(session);
        if (right != null) {
            right = right.optimize(session);
        }
        type = function == FILE_WRITE ? TypeInfo.TYPE_BIGINT
                : right == null ? TypeInfo.getTypeInfo(Value.BLOB, Integer.MAX_VALUE, 0, null)
                : TypeInfo.getTypeInfo(Value.CLOB, Integer.MAX_VALUE, 0, null);
        return this;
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

    @Override
    public String getName() {
        return NAMES[function];
    }

    /** H2's "access denied" for each refused function, with why. */
    static final class Refused {
        private Refused() {}

        static DbException function(String name) {
            return DbException.get(ErrorCode.ACCESS_DENIED_TO_CLASS_1,
                    name + " (SpelaionDB's JDBC bridge reads and writes no file and reaches no address"
                            + " a database names)");
        }
    }
}
