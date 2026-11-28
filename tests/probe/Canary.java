import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;

/**
 * What a database file someone sent would make the JVM run, in the tests: each canary leaves a
 * file named after what ran in the folder the system property {@code canary.dir} names. The
 * bridge must leave none; the drivers as published leave them (the tests' control).
 */
public final class Canary {
    private Canary() {}

    public static void sing(String what) {
        String dir = System.getProperty("canary.dir");
        if (dir == null) {
            return;
        }
        try {
            Files.writeString(Path.of(dir, what), what);
        } catch (IOException e) {
            throw new RuntimeException(e);
        }
    }

    /** A Java function: {@code CREATE ALIAS … FOR "Canary.function"}, or HSQLDB's routine. */
    public static String function() {
        sing("function");
        return "sang";
    }
}
