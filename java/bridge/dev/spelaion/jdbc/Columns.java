package dev.spelaion.jdbc;

import java.math.BigDecimal;
import java.nio.charset.StandardCharsets;
import java.sql.JDBCType;
import java.sql.ResultSet;
import java.sql.ResultSetMetaData;
import java.sql.SQLException;
import java.sql.Types;
import java.time.LocalDate;
import java.time.LocalDateTime;
import java.time.LocalTime;
import java.time.OffsetDateTime;
import java.time.ZoneOffset;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import org.apache.arrow.vector.BigIntVector;
import org.apache.arrow.vector.BitVector;
import org.apache.arrow.vector.DateDayVector;
import org.apache.arrow.vector.FieldVector;
import org.apache.arrow.vector.Float8Vector;
import org.apache.arrow.vector.TimeMicroVector;
import org.apache.arrow.vector.TimeStampMicroTZVector;
import org.apache.arrow.vector.TimeStampMicroVector;
import org.apache.arrow.vector.VarBinaryVector;
import org.apache.arrow.vector.VarCharVector;
import org.apache.arrow.vector.types.DateUnit;
import org.apache.arrow.vector.types.FloatingPointPrecision;
import org.apache.arrow.vector.types.TimeUnit;
import org.apache.arrow.vector.types.pojo.ArrowType;
import org.apache.arrow.vector.types.pojo.Field;
import org.apache.arrow.vector.types.pojo.FieldType;

/**
 * A result's columns as SpelaionDB reads them: each JDBC column becomes one of the contract's
 * logical types ({@code spelaion-driver-api}'s {@code LogicalType}), stored in exactly the Arrow
 * type the core expects for it, with {@code spelaion.logical} and {@code spelaion.native_type}
 * in its field's metadata. A type with no common logical type is {@code native}: the driver's
 * own text of each value, never lost.
 */
final class Columns {
    private Columns() {}

    /** The contract's logical types, by the names its metadata uses. */
    enum Logical {
        BOOL("bool"),
        INT("int"),
        FLOAT("float"),
        DECIMAL("decimal"),
        TEXT("text"),
        BYTES("bytes"),
        DATE("date"),
        TIME("time"),
        TIMESTAMP("timestamp"),
        TIMESTAMPTZ("timestamptz"),
        UUID("uuid"),
        JSON("json"),
        INTERVAL("interval"),
        ARRAY("array"),
        NATIVE("native");

        final String wire;

        Logical(String wire) {
            this.wire = wire;
        }

        /** The Arrow type the core stores this logical type in. */
        ArrowType arrow() {
            return switch (this) {
                case BOOL -> ArrowType.Bool.INSTANCE;
                case INT -> new ArrowType.Int(64, true);
                case FLOAT -> new ArrowType.FloatingPoint(FloatingPointPrecision.DOUBLE);
                case BYTES -> ArrowType.Binary.INSTANCE;
                case DATE -> new ArrowType.Date(DateUnit.DAY);
                case TIME -> new ArrowType.Time(TimeUnit.MICROSECOND, 64);
                case TIMESTAMP -> new ArrowType.Timestamp(TimeUnit.MICROSECOND, null);
                case TIMESTAMPTZ -> new ArrowType.Timestamp(TimeUnit.MICROSECOND, "UTC");
                case DECIMAL, TEXT, UUID, JSON, INTERVAL, ARRAY, NATIVE -> ArrowType.Utf8.INSTANCE;
            };
        }
    }

    /** One column of a result: its field, and how a value is read into its vector. */
    record Column(String name, Logical logical, String nativeType) {
        Field field() {
            Map<String, String> metadata = Map.of(
                    "spelaion.logical", logical.wire,
                    "spelaion.native_type", nativeType);
            return new Field(name, new FieldType(true, logical.arrow(), null, metadata), null);
        }
    }

    static List<Column> of(ResultSetMetaData meta) throws SQLException {
        List<Column> columns = new ArrayList<>();
        for (int i = 1; i <= meta.getColumnCount(); i++) {
            int type = meta.getColumnType(i);
            String typeName = meta.getColumnTypeName(i);
            if (typeName == null || typeName.isBlank()) {
                typeName = jdbcName(type);
            }
            String label = meta.getColumnLabel(i);
            if (label == null) {
                label = meta.getColumnName(i);
            }
            columns.add(new Column(label == null ? "" : label, logical(type, typeName, meta, i), typeName));
        }
        return columns;
    }

    private static String jdbcName(int type) {
        try {
            return JDBCType.valueOf(type).getName();
        } catch (IllegalArgumentException e) {
            return "type " + type;
        }
    }

    /** The logical type of a JDBC column: by its JDBC type, then by its name for the rest. */
    static Logical logical(int type, String typeName, ResultSetMetaData meta, int column)
            throws SQLException {
        String name = typeName.toUpperCase(Locale.ROOT);
        switch (type) {
            case Types.BOOLEAN:
                return Logical.BOOL;
            case Types.BIT:
                // A bit string of one bit is a boolean; a longer one is its text.
                return meta.getPrecision(column) <= 1 ? Logical.BOOL : Logical.NATIVE;
            case Types.TINYINT:
            case Types.SMALLINT:
            case Types.INTEGER:
            case Types.BIGINT:
                return Logical.INT;
            case Types.REAL:
            case Types.FLOAT:
            case Types.DOUBLE:
                return Logical.FLOAT;
            case Types.NUMERIC:
            case Types.DECIMAL:
                return Logical.DECIMAL;
            case Types.CHAR:
            case Types.VARCHAR:
            case Types.LONGVARCHAR:
            case Types.NCHAR:
            case Types.NVARCHAR:
            case Types.LONGNVARCHAR:
            case Types.CLOB:
            case Types.NCLOB:
                return Logical.TEXT;
            case Types.BINARY:
            case Types.VARBINARY:
            case Types.LONGVARBINARY:
            case Types.BLOB:
                // H2 reports UUID as a binary type; its text is what users read.
                return name.equals("UUID") ? Logical.UUID : Logical.BYTES;
            case Types.DATE:
                return Logical.DATE;
            case Types.TIME:
                return Logical.TIME;
            case Types.TIMESTAMP:
                return Logical.TIMESTAMP;
            case Types.TIMESTAMP_WITH_TIMEZONE:
                return Logical.TIMESTAMPTZ;
            case Types.ARRAY:
                return Logical.ARRAY;
            default:
                break;
        }
        if (name.equals("UUID")) {
            return Logical.UUID;
        }
        if (name.equals("JSON")) {
            return Logical.JSON;
        }
        if (name.startsWith("INTERVAL")) {
            return Logical.INTERVAL;
        }
        return Logical.NATIVE;
    }

    /**
     * Reads row {@code row}'s value of {@code column} (1-based) into its vector. Returns the bytes
     * it added, roughly, to bound a batch's size.
     */
    static int read(ResultSet rs, int column, Column meta, FieldVector vector, int row)
            throws SQLException, DriverError {
        switch (meta.logical) {
            case BOOL -> {
                boolean value = rs.getBoolean(column);
                if (rs.wasNull()) {
                    ((BitVector) vector).setNull(row);
                } else {
                    ((BitVector) vector).setSafe(row, value ? 1 : 0);
                }
                return 1;
            }
            case INT -> {
                long value = rs.getLong(column);
                if (rs.wasNull()) {
                    ((BigIntVector) vector).setNull(row);
                } else {
                    ((BigIntVector) vector).setSafe(row, value);
                }
                return 8;
            }
            case FLOAT -> {
                double value = rs.getDouble(column);
                if (rs.wasNull()) {
                    ((Float8Vector) vector).setNull(row);
                } else {
                    ((Float8Vector) vector).setSafe(row, value);
                }
                return 8;
            }
            case DECIMAL -> {
                BigDecimal value = rs.getBigDecimal(column);
                return text(vector, row, value == null ? null : value.toPlainString());
            }
            case BYTES -> {
                byte[] value = rs.getBytes(column);
                if (value == null) {
                    ((VarBinaryVector) vector).setNull(row);
                    return 1;
                }
                ((VarBinaryVector) vector).setSafe(row, value);
                return value.length;
            }
            case DATE -> {
                LocalDate value = rs.getObject(column, LocalDate.class);
                if (value == null) {
                    ((DateDayVector) vector).setNull(row);
                } else {
                    ((DateDayVector) vector).setSafe(row, Math.toIntExact(value.toEpochDay()));
                }
                return 4;
            }
            case TIME -> {
                LocalTime value = rs.getObject(column, LocalTime.class);
                if (value == null) {
                    ((TimeMicroVector) vector).setNull(row);
                } else {
                    ((TimeMicroVector) vector).setSafe(row, value.toNanoOfDay() / 1000);
                }
                return 8;
            }
            case TIMESTAMP -> {
                LocalDateTime value = rs.getObject(column, LocalDateTime.class);
                if (value == null) {
                    ((TimeStampMicroVector) vector).setNull(row);
                } else {
                    ((TimeStampMicroVector) vector)
                            .setSafe(row, micros(value.toEpochSecond(ZoneOffset.UTC), value.getNano(), meta));
                }
                return 8;
            }
            case TIMESTAMPTZ -> {
                OffsetDateTime value = rs.getObject(column, OffsetDateTime.class);
                if (value == null) {
                    ((TimeStampMicroTZVector) vector).setNull(row);
                } else {
                    ((TimeStampMicroTZVector) vector)
                            .setSafe(row, micros(value.toEpochSecond(), value.getNano(), meta));
                }
                return 8;
            }
            case TEXT, UUID, JSON, INTERVAL, ARRAY, NATIVE -> {
                return text(vector, row, rs.getString(column));
            }
        }
        throw new IllegalStateException("unreachable");
    }

    private static long micros(long seconds, int nanos, Column meta) throws DriverError {
        try {
            return Math.addExact(Math.multiplyExact(seconds, 1_000_000L), nanos / 1000);
        } catch (ArithmeticException e) {
            throw DriverError.decode(meta.nativeType, "a value beyond the microseconds SpelaionDB keeps");
        }
    }

    private static int text(FieldVector vector, int row, String value) {
        VarCharVector text = (VarCharVector) vector;
        if (value == null) {
            text.setNull(row);
            return 1;
        }
        byte[] bytes = value.getBytes(StandardCharsets.UTF_8);
        text.setSafe(row, bytes);
        return bytes.length;
    }
}
