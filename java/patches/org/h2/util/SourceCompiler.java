/*
 * Part of spelaiondb-plugin-jdbc, Apache-2.0. Written for the bridge, not taken from H2: it
 * replaces H2's own class of this name inside the bridge's jar.
 */
package org.h2.util;

import java.lang.reflect.Method;
import javax.script.CompiledScript;
import org.h2.api.ErrorCode;
import org.h2.message.DbException;

/**
 * H2 compiles the source code of a function or a trigger defined {@code AS $$ … $$} (Java,
 * through the JDK's compiler or a {@code javac} process, or a script engine's language) and runs
 * it. A database file someone sent can hold such a definition, and H2 loads a trigger when the
 * file opens. In the bridge this class compiles nothing: every definition from source fails, as
 * a class H2's {@code h2.allowedClasses} does not allow does (SpelaionDB's ADR-059).
 *
 * <p>It has the methods H2 2.5 calls on the class it replaces ({@code Database.getCompiler},
 * {@code FunctionAlias}, {@code TriggerObject}); the bridge's tests open files with such
 * definitions to check that nothing runs.
 */
public class SourceCompiler {
    /** Read by the bridge at start: it refuses to run with H2's own class here. */
    public static final boolean SPELAION_PATCHED = true;

    public SourceCompiler() {}

    public void setSource(String className, String source) {
        // Kept nowhere: nothing is ever compiled.
    }

    public void setJavaSystemCompiler(boolean enabled) {
        // Nothing is ever compiled.
    }

    public Class<?> getClass(String packageAndClassName) throws ClassNotFoundException {
        throw refused(packageAndClassName);
    }

    /** Every source goes to {@link #getMethod}, which refuses it: no script engine is looked up. */
    public static boolean isJavaxScriptSource(String source) {
        return false;
    }

    public CompiledScript getCompiledScript(String packageAndClassName) {
        throw refused(packageAndClassName);
    }

    public Method getMethod(String className) throws ClassNotFoundException {
        throw refused(className);
    }

    private static DbException refused(String className) {
        return DbException.get(ErrorCode.ACCESS_DENIED_TO_CLASS_1,
                className + " (SpelaionDB's JDBC bridge runs no code defined in a database)");
    }
}
