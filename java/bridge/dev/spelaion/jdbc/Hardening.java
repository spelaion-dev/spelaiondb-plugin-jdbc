package dev.spelaion.jdbc;

/**
 * What a database file someone sent can make the bridge's JVM run, turned off before any driver
 * class is loaded (ADR-059: "each engine's dangerous settings are listed and turned off by the
 * bridge, with tests that try to get around them"). The list, and where each is closed:
 *
 * <ul>
 *   <li>H2's {@code INIT} and every other setting in a URL: refused in {@link Engine#path}; the
 *       core never writes one either.
 *   <li>H2's Java functions ({@code CREATE ALIAS … FOR}), triggers ({@code CREATE TRIGGER … CALL}),
 *       aggregates, table engines and object serializers, by class name: {@code h2.allowedClasses}
 *       lets no class be loaded for them.
 *   <li>H2's functions and triggers written as source code ({@code AS $$ … $$}, Java compiled on
 *       the fly or a script engine's language): {@code org.h2.util.SourceCompiler} is replaced by
 *       one that compiles nothing (in {@code java/patches}).
 *   <li>H2's linked tables, which connect to another database when the file opens (another H2
 *       URL could carry an {@code INIT}): {@code org.h2.table.TableLinkConnection} is replaced by
 *       one that never connects.
 *   <li>HSQLDB's Java routines ({@code EXTERNAL NAME 'CLASSPATH:…'}): {@code
 *       hsqldb.method_class_names} set to none (HSQLDB always allows {@code java.lang.Math}).
 *   <li>HSQLDB's Java triggers ({@code CREATE TRIGGER … CALL 'class'}), loaded when the file
 *       opens: {@code org.hsqldb.TriggerDef} is patched to load no class.
 * </ul>
 *
 * The launcher passes the same properties on the JVM's command line; they are set here again so
 * the bridge is never started without them.
 */
final class Hardening {
    private Hardening() {}

    static void apply() {
        System.setProperty("h2.allowedClasses", "");
        System.setProperty("hsqldb.method_class_names", "");
        // HSQLDB would otherwise take over java.util.logging's configuration.
        System.setProperty("hsqldb.reconfig_logging", "false");
    }

    /**
     * Refuses to start unless the patched classes are the ones the JVM loads: a bridge built
     * with the drivers' own classes in their place would run what the patches stop.
     */
    static void check() {
        for (String name : new String[] {
            "org.h2.util.SourceCompiler", "org.h2.table.TableLinkConnection", "org.hsqldb.TriggerDef"
        }) {
            try {
                Class<?> loaded = Class.forName(name, false, Hardening.class.getClassLoader());
                if (!loaded.getField("SPELAION_PATCHED").getBoolean(null)) {
                    throw new IllegalStateException(name + " is not the bridge's");
                }
            } catch (ReflectiveOperationException | IllegalStateException e) {
                throw new IllegalStateException(
                        "the bridge was built without its patch of " + name + ": " + e.getMessage(), e);
            }
        }
        if (!"".equals(System.getProperty("h2.allowedClasses"))
                || !"".equals(System.getProperty("hsqldb.method_class_names"))) {
            throw new IllegalStateException("the drivers' class settings are not the bridge's");
        }
    }
}
