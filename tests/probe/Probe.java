import java.sql.Connection;
import java.sql.DriverManager;
import java.sql.ResultSet;
import java.sql.SQLException;
import java.sql.Statement;

/**
 * For the tests that try to get around the bridge's barriers (tests/patches.rs): opens a JDBC
 * URL and runs each statement given, saying on standard output how each went. It runs with
 * either the bridge's jar or a driver as published on its class path, next to the canaries.
 */
public final class Probe {
    public static void main(String[] args) throws Exception {
        boolean h2 = args[0].startsWith("jdbc:h2:");
        // The bridge's jar holds no service files: each driver is loaded by name.
        Class.forName(h2 ? "org.h2.Driver" : "org.hsqldb.jdbc.JDBCDriver");
        String user = h2 ? "sa" : "SA";
        try (Connection connection = DriverManager.getConnection(args[0], user, "")) {
            for (int i = 1; i < args.length; i++) {
                try (Statement statement = connection.createStatement()) {
                    if (statement.execute(args[i])) {
                        try (ResultSet rs = statement.getResultSet()) {
                            while (rs.next()) {
                                // Reading every row is what runs what a query calls.
                                rs.getString(1);
                            }
                        }
                    }
                    System.out.println("ok: " + args[i]);
                } catch (SQLException e) {
                    System.out.println("refused: " + args[i] + ": " + e.getMessage().replace('\n', ' '));
                }
            }
        } catch (SQLException e) {
            System.out.println("not opened: " + e.getMessage().replace('\n', ' '));
        }
    }
}
