package dev.spelaion.jdbc;

import java.sql.Connection;
import java.sql.SQLException;
import java.sql.Statement;

/**
 * One session: a JDBC connection, and the statement it runs, which a {@code cancel} reaches.
 *
 * <p>A session's {@code execute} and {@code cancel} take turns in the order the bridge read them
 * ({@code docs/plugin-protocol.md}, "Cancelling"): the reader thread makes each {@code execute}
 * the session's current {@link Run} before it reads the next frame, so a {@code cancel} read
 * after it is for that statement even when the statement has not started, and never for one read
 * after the cancel.
 */
final class Session {
    final long id;
    final Engine engine;
    final Connection connection;
    private Run current;

    Session(long id, Engine engine, Connection connection) {
        this.id = id;
        this.engine = engine;
        this.connection = connection;
    }

    /** A new statement of this session, read now: the one a later {@code cancel} is for. */
    synchronized Run begin() {
        current = new Run();
        return current;
    }

    /** The statement a {@code cancel} read now is for, if one has not ended. */
    synchronized Run current() {
        return current;
    }

    void close() {
        Run run = current();
        if (run != null) {
            run.cancel();
        }
        try {
            connection.close();
        } catch (SQLException e) {
            Log.line("closing session " + id + ": " + e.getMessage());
        }
    }

    /**
     * One statement: cancelled before it starts, or while it runs. A JDBC driver's
     * {@code Statement.cancel} stops only what is running at that moment, so a cancel keeps
     * asking until the statement has ended.
     */
    static final class Run {
        private Statement statement;
        private boolean cancelled;
        private boolean ended;

        /** The statement, made only if no cancel came first. */
        synchronized Statement start(Connection connection) throws SQLException, DriverError {
            if (cancelled) {
                throw DriverError.cancelled();
            }
            statement = connection.createStatement();
            return statement;
        }

        synchronized boolean cancelled() {
            return cancelled;
        }

        synchronized void end() {
            ended = true;
            notifyAll();
        }

        /** Asks the driver to stop the statement until it has ended. Returns at once. */
        void cancel() {
            synchronized (this) {
                if (ended || cancelled) {
                    cancelled = true;
                    return;
                }
                cancelled = true;
            }
            Thread thread = new Thread(this::keepCancelling, "spelaion-cancel");
            thread.setDaemon(true);
            thread.start();
        }

        private void keepCancelling() {
            for (int attempt = 0; attempt < 6000; attempt++) {
                Statement running;
                synchronized (this) {
                    if (ended) {
                        return;
                    }
                    running = statement;
                }
                if (running != null) {
                    try {
                        running.cancel();
                    } catch (SQLException e) {
                        // Closed meanwhile, or the driver cannot: the next turn sees it ended.
                    }
                }
                synchronized (this) {
                    if (ended) {
                        return;
                    }
                    try {
                        wait(50);
                    } catch (InterruptedException e) {
                        return;
                    }
                }
            }
        }
    }
}
