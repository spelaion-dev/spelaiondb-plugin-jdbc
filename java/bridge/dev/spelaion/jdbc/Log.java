package dev.spelaion.jdbc;

import java.io.FileDescriptor;
import java.io.FileOutputStream;
import java.io.PrintStream;
import java.nio.charset.StandardCharsets;

/**
 * What the bridge has to say goes to standard error, one line at a time: SpelaionDB logs it
 * after taking out the secrets it gave the plugin. Never a password, never a statement's text.
 */
final class Log {
    private static final PrintStream ERR =
            new PrintStream(new FileOutputStream(FileDescriptor.err), true, StandardCharsets.UTF_8);

    private Log() {}

    static void line(String text) {
        synchronized (ERR) {
            ERR.println("spelaiondb-plugin-jdbc: " + text.replace('\n', ' ').replace('\r', ' '));
        }
    }

    /** The stream {@code System.out} becomes: anything a library prints lands here. */
    static PrintStream stderr() {
        return ERR;
    }
}
