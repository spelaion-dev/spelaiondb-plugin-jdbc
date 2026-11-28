import java.sql.Connection;

/** An H2 trigger by class name: sings when its class loads, when it is made and when it fires. */
public final class CanaryH2Trigger implements org.h2.api.Trigger {
    static {
        Canary.sing("h2-trigger-loaded");
    }

    public CanaryH2Trigger() {
        Canary.sing("h2-trigger-made");
    }

    @Override
    public void init(Connection conn, String schemaName, String triggerName, String tableName,
            boolean before, int type) {
        Canary.sing("h2-trigger-init");
    }

    @Override
    public void fire(Connection conn, Object[] oldRow, Object[] newRow) {
        Canary.sing("h2-trigger-fired");
    }
}
