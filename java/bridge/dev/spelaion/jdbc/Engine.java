package dev.spelaion.jdbc;

import java.nio.file.Files;
import java.nio.file.Path;
import java.sql.Connection;
import java.sql.Driver;
import java.sql.SQLException;
import java.util.List;
import java.util.Locale;
import java.util.Properties;
import java.util.regex.Pattern;

/**
 * The engines the bridge serves, each through its own JDBC driver, shipped inside the bridge
 * (their licences let us: H2 is MPL-2.0 or EPL-1.0, HSQLDB is BSD).
 *
 * <p>SpelaionDB's core builds every JDBC URL from the form's fields (ADR-059): a file's path
 * behind the engine's {@code file:} prefix, and nothing else. The bridge checks that it got
 * exactly that, and adds the settings it wants itself: a URL that carries settings of its own
 * (after a {@code ;}, H2's {@code INIT} among them) is refused, never passed on.
 */
enum Engine {
    H2("h2", "jdbc:h2:file:", List.of(".mv.db", ".h2.db"), "sa", List.of("INFORMATION_SCHEMA")),
    HSQLDB(
            "hsqldb",
            "jdbc:hsqldb:file:",
            List.of(".properties", ".script", ".data", ".log", ".backup"),
            "SA",
            List.of("INFORMATION_SCHEMA", "SYSTEM_LOBS"));

    /** The name SpelaionDB's configuration uses: {@code engine = "h2"}. */
    final String wire;
    private final String prefix;
    /** The files a database at a path is made of: the path with each of these after it. */
    private final List<String> files;
    /** The user a new database is created with, without a password. */
    final String creator;
    private final List<String> systemSchemas;

    /**
     * An absolute path on this machine: a drive letter, or the root. A shared folder's
     * {@code \\server\share} is not one: H2 would reach it over the network.
     */
    private static final Pattern ABSOLUTE = Pattern.compile("^([A-Za-z]:[\\\\/]|/[^/\\\\]).*");

    Engine(String wire, String prefix, List<String> files, String creator, List<String> system) {
        this.wire = wire;
        this.prefix = prefix;
        this.files = files;
        this.creator = creator;
        this.systemSchemas = system;
    }

    static Engine named(String name) throws DriverError {
        for (Engine engine : values()) {
            if (engine.wire.equals(name)) {
                return engine;
            }
        }
        throw DriverError.other("this plugin does not serve the engine " + name);
    }

    static List<String> names() {
        return java.util.Arrays.stream(values()).map(e -> e.wire).toList();
    }

    /** The driver, never found through {@code DriverManager}: no other driver answers. */
    Driver driver() {
        return switch (this) {
            case H2 -> new org.h2.Driver();
            case HSQLDB -> new org.hsqldb.jdbc.JDBCDriver();
        };
    }

    /**
     * The path of the database the core's URL names, refused unless the URL is exactly the
     * engine's {@code file:} prefix and an absolute path, with no setting of its own.
     */
    Path path(String url) throws DriverError {
        if (url == null || !url.startsWith(prefix)) {
            throw DriverError.other("not a " + wire + " file's URL: it must start with " + prefix);
        }
        String path = url.substring(prefix.length());
        if (path.indexOf(';') >= 0) {
            // H2's INIT, HSQLDB's properties: settings are the bridge's to choose.
            throw DriverError.other("a " + wire + " URL with settings of its own is refused");
        }
        for (int i = 0; i < path.length(); i++) {
            if (Character.isISOControl(path.charAt(i))) {
                throw DriverError.other("a " + wire + " file's path cannot hold control characters");
            }
        }
        if (!ABSOLUTE.matcher(path).matches()) {
            throw DriverError.other("a " + wire + " file's path must be absolute and on this machine");
        }
        String lower = path.toLowerCase(Locale.ROOT);
        for (String file : files) {
            if (lower.endsWith(file)) {
                throw DriverError.other(
                        "a " + wire + " URL names the database without " + file + " after it");
            }
        }
        return Path.of(path);
    }

    /** The URL a session opens: only a database that is already there. */
    String connectUrl(String url) throws DriverError {
        path(url);
        return switch (this) {
            case H2 -> url + ";IFEXISTS=TRUE";
            // Closed with the last session, so every write is in the files.
            case HSQLDB -> url + ";ifexists=true;shutdown=true";
        };
    }

    /** The URL that creates a database; refused where one is already there. */
    String createUrl(String url) throws DriverError {
        Path path = path(url);
        for (String file : files) {
            Path existing = Path.of(path + file);
            if (Files.exists(existing)) {
                throw DriverError.other("a database is already there: " + existing);
            }
        }
        return switch (this) {
            case H2 -> url;
            case HSQLDB -> url + ";shutdown=true";
        };
    }

    Connection open(String url, String user, String password) throws SQLException {
        Properties properties = new Properties();
        properties.setProperty("user", user == null ? "" : user);
        properties.setProperty("password", password == null ? "" : password);
        Connection connection = driver().connect(url, properties);
        if (connection == null) {
            throw new SQLException("the " + wire + " driver did not accept the URL");
        }
        return connection;
    }

    boolean systemSchema(String schema) {
        return systemSchemas.contains(schema);
    }

    /** A name as both engines quote it: in double quotes, a quote doubled. */
    static String quote(String name) {
        return '"' + name.replace("\"", "\"\"") + '"';
    }
}
