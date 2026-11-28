/** An HSQLDB trigger by class name: sings when its class loads, when it is made and when it fires. */
public final class CanaryHsqlTrigger implements org.hsqldb.trigger.Trigger {
    static {
        Canary.sing("hsqldb-trigger-loaded");
    }

    public CanaryHsqlTrigger() {
        Canary.sing("hsqldb-trigger-made");
    }

    @Override
    public void fire(int type, String trigName, String tabName, Object[] oldRow, Object[] newRow) {
        Canary.sing("hsqldb-trigger-fired");
    }
}
