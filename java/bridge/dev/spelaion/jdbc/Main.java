package dev.spelaion.jdbc;

import java.io.BufferedInputStream;
import java.io.BufferedOutputStream;
import java.io.FileDescriptor;
import java.io.FileInputStream;
import java.io.FileOutputStream;

/**
 * SpelaionDB's JDBC bridge (ADR-059): a plugin that serves engines whose files only Java can
 * open, through their own JDBC drivers. SpelaionDB starts the launcher, which checks this jar's
 * hash and starts the user's JVM on it; from then on, this program speaks the plugin protocol on
 * standard input and output.
 */
public final class Main {
    private Main() {}

    public static void main(String[] args) {
        // Standard output is the protocol and nothing else: whatever a library prints goes to
        // standard error, and only the bridge's frames reach the real output.
        FileOutputStream protocol = new FileOutputStream(FileDescriptor.out);
        System.setOut(Log.stderr());
        Thread.setDefaultUncaughtExceptionHandler((thread, e) -> Log.line(thread.getName() + ": " + e));

        // The drivers' messages in English, as SpelaionDB's are: H2 would otherwise write each
        // in the system's language before its English.
        java.util.Locale.setDefault(java.util.Locale.ENGLISH);
        Hardening.apply();
        try {
            Hardening.check();
        } catch (IllegalStateException e) {
            Log.line(e.getMessage());
            System.exit(2);
        }
        String version = args.length > 0 ? args[0] : "0.0.0";
        Server server = new Server(
                new BufferedInputStream(new FileInputStream(FileDescriptor.in), 1 << 16),
                new Frames.Writer(new BufferedOutputStream(protocol, 1 << 16)),
                version);
        server.run();
        System.exit(0);
    }
}
