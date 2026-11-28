import java.sql.Types;

/** An H2 aggregate by class name: sings when its class loads and when it adds a value. */
public final class CanaryAggregate implements org.h2.api.AggregateFunction {
    static {
        Canary.sing("h2-aggregate-loaded");
    }

    @Override
    public int getType(int[] inputTypes) {
        return Types.INTEGER;
    }

    @Override
    public void add(Object value) {
        Canary.sing("h2-aggregate-added");
    }

    @Override
    public Object getResult() {
        return 0;
    }
}
