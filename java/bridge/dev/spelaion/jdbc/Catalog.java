package dev.spelaion.jdbc;

import com.fasterxml.jackson.databind.JsonNode;
import com.fasterxml.jackson.databind.node.ArrayNode;
import com.fasterxml.jackson.databind.node.JsonNodeFactory;
import com.fasterxml.jackson.databind.node.ObjectNode;
import java.sql.DatabaseMetaData;
import java.sql.ResultSet;
import java.sql.SQLException;
import java.sql.Types;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.TreeMap;

/**
 * What a session's database holds, from JDBC's own metadata ({@code DatabaseMetaData}): what
 * every driver gives, and what an engine reached through the bridge has (ADR-059). Each method
 * answers the request of the same name with the field names of {@code spelaion-driver-api}.
 */
final class Catalog {
    private static final JsonNodeFactory JSON = JsonNodeFactory.instance;

    private final Session session;

    Catalog(Session session) {
        this.session = session;
    }

    private DatabaseMetaData meta() throws SQLException {
        return session.connection.getMetaData();
    }

    /** A name as a metadata pattern matches only itself. */
    private String exact(DatabaseMetaData meta, String name) throws SQLException {
        String escape = meta.getSearchStringEscape();
        if (escape == null || escape.isEmpty()) {
            return name;
        }
        StringBuilder out = new StringBuilder();
        for (char c : name.toCharArray()) {
            if (c == '_' || c == '%' || escape.indexOf(c) >= 0) {
                out.append(escape);
            }
            out.append(c);
        }
        return out.toString();
    }

    ObjectNode serverVersion() throws SQLException {
        DatabaseMetaData meta = meta();
        return JSON.objectNode()
                .put("version", meta.getDatabaseProductName() + " " + meta.getDatabaseProductVersion());
    }

    ArrayNode schemas(JsonNode filter) throws SQLException {
        ArrayNode out = JSON.arrayNode();
        try (ResultSet rs = meta().getSchemas()) {
            while (rs.next()) {
                String name = rs.getString("TABLE_SCHEM");
                if (NameFilter.matches(filter, name)) {
                    out.addObject().put("name", name).put("system", session.engine.systemSchema(name));
                }
            }
        }
        return out;
    }

    /** The kind of relation a JDBC table type is, or {@code null} for one that is not listed. */
    private static String kind(String tableType) {
        String type = tableType == null ? "" : tableType.toUpperCase(Locale.ROOT);
        return switch (type) {
            case "TABLE", "BASE TABLE", "SYSTEM TABLE", "GLOBAL TEMPORARY", "LOCAL TEMPORARY" -> "table";
            case "VIEW", "SYSTEM VIEW" -> "view";
            case "TABLE LINK", "EXTERNAL", "FOREIGN TABLE" -> "foreign_table";
            case "MATERIALIZED VIEW" -> "materialized_view";
            default -> null;
        };
    }

    ArrayNode objects(String schema, JsonNode filter) throws SQLException {
        DatabaseMetaData meta = meta();
        TreeMap<String, ObjectNode> sorted = new TreeMap<>();
        try (ResultSet rs = meta.getTables(null, exact(meta, schema), "%", null)) {
            while (rs.next()) {
                String name = rs.getString("TABLE_NAME");
                String kind = kind(rs.getString("TABLE_TYPE"));
                if (kind == null || !NameFilter.matches(filter, name)) {
                    continue;
                }
                sorted.put(name, object(schema, name, kind, rs.getString("REMARKS")));
            }
        }
        ArrayNode out = JSON.arrayNode();
        sorted.values().forEach(out::add);
        return out;
    }

    private static ObjectNode object(String schema, String name, String kind, String comment) {
        ObjectNode object = JSON.objectNode();
        object.put("schema", schema).put("name", name).put("kind", kind).putNull("estimated_rows");
        object.put("comment", blankToNull(comment));
        return object;
    }

    private static String blankToNull(String text) {
        return text == null || text.isEmpty() ? null : text;
    }

    /** A column's type as the engine would write it: its name, with length or precision. */
    private static String typeText(ResultSet rs) throws SQLException {
        String name = rs.getString("TYPE_NAME");
        int type = rs.getInt("DATA_TYPE");
        int size = rs.getInt("COLUMN_SIZE");
        boolean hasSize = !rs.wasNull();
        int digits = rs.getInt("DECIMAL_DIGITS");
        boolean hasDigits = !rs.wasNull();
        if (name == null) {
            return "";
        }
        if (name.contains("(")) {
            return name;
        }
        return switch (type) {
            case Types.CHAR, Types.VARCHAR, Types.NCHAR, Types.NVARCHAR, Types.BINARY, Types.VARBINARY ->
                hasSize && size > 0 && size < Integer.MAX_VALUE ? name + "(" + size + ")" : name;
            case Types.NUMERIC, Types.DECIMAL -> {
                if (!hasSize || size <= 0) {
                    yield name;
                }
                yield hasDigits && digits > 0 ? name + "(" + size + ", " + digits + ")" : name + "(" + size + ")";
            }
            default -> name;
        };
    }

    ObjectNode table(String schema, String name) throws SQLException, DriverError {
        DatabaseMetaData meta = meta();
        ObjectNode object = null;
        try (ResultSet rs = meta.getTables(null, exact(meta, schema), exact(meta, name), null)) {
            while (rs.next()) {
                if (name.equals(rs.getString("TABLE_NAME")) && schema.equals(rs.getString("TABLE_SCHEM"))) {
                    String kind = kind(rs.getString("TABLE_TYPE"));
                    object = object(schema, name, kind == null ? "table" : kind, rs.getString("REMARKS"));
                }
            }
        }
        if (object == null) {
            throw DriverError.other("there is no table " + schema + "." + name);
        }
        ObjectNode table = JSON.objectNode();
        table.set("object", object);

        ArrayNode columns = table.putArray("columns");
        try (ResultSet rs = meta.getColumns(null, exact(meta, schema), exact(meta, name), "%")) {
            TreeMap<Integer, ObjectNode> ordered = new TreeMap<>();
            while (rs.next()) {
                if (!name.equals(rs.getString("TABLE_NAME")) || !schema.equals(rs.getString("TABLE_SCHEM"))) {
                    continue;
                }
                ObjectNode column = JSON.objectNode();
                column.put("name", rs.getString("COLUMN_NAME"));
                column.put("native_type", typeText(rs));
                column.put("nullable", rs.getInt("NULLABLE") != DatabaseMetaData.columnNoNulls);
                column.put("default", rs.getString("COLUMN_DEF"));
                column.put("comment", blankToNull(rs.getString("REMARKS")));
                ordered.put(rs.getInt("ORDINAL_POSITION"), column);
            }
            ordered.values().forEach(columns::add);
        }

        String primaryName = null;
        TreeMap<Integer, String> primary = new TreeMap<>();
        try (ResultSet rs = meta.getPrimaryKeys(null, schema, name)) {
            while (rs.next()) {
                primary.put(rs.getInt("KEY_SEQ"), rs.getString("COLUMN_NAME"));
                primaryName = rs.getString("PK_NAME");
            }
        }
        List<String> primaryColumns = new ArrayList<>(primary.values());
        ArrayNode primaryKey = table.putArray("primary_key");
        primaryColumns.forEach(primaryKey::add);

        // Indexes, each with its columns in order.
        Map<String, Index> indexes = new LinkedHashMap<>();
        try (ResultSet rs = meta.getIndexInfo(null, schema, name, false, false)) {
            while (rs.next()) {
                String index = rs.getString("INDEX_NAME");
                if (index == null || rs.getShort("TYPE") == DatabaseMetaData.tableIndexStatistic) {
                    continue;
                }
                Index entry = indexes.computeIfAbsent(index, k -> new Index());
                try {
                    entry.unique = !rs.getBoolean("NON_UNIQUE");
                } catch (SQLException e) {
                    entry.unique = false;
                }
                String column = rs.getString("COLUMN_NAME");
                String order = rs.getString("ASC_OR_DESC");
                if (column != null) {
                    entry.columns.put((int) rs.getShort("ORDINAL_POSITION"),
                            Engine.quote(column) + ("D".equals(order) ? " DESC" : ""));
                    entry.names.put((int) rs.getShort("ORDINAL_POSITION"), column);
                }
            }
        }
        ArrayNode indexList = table.putArray("indexes");
        ArrayNode constraints = JSON.arrayNode();
        if (!primaryColumns.isEmpty()) {
            ObjectNode constraint = constraints.addObject();
            constraint.put("name", primaryName);
            constraint.put("kind", "primary_key");
            ArrayNode cols = constraint.putArray("columns");
            primaryColumns.forEach(cols::add);
            constraint.put("definition", "PRIMARY KEY (" + quoted(primaryColumns) + ")");
        }
        String qualified = Engine.quote(schema) + "." + Engine.quote(name);
        for (Map.Entry<String, Index> entry : indexes.entrySet()) {
            Index index = entry.getValue();
            List<String> names = new ArrayList<>(index.names.values());
            boolean isPrimary = index.unique && names.equals(primaryColumns)
                    && (primaryName == null || primaryName.equals(entry.getKey())
                            || entry.getKey().toUpperCase(Locale.ROOT).startsWith("PRIMARY_KEY")
                            || entry.getKey().toUpperCase(Locale.ROOT).startsWith("SYS_IDX_PK"));
            ObjectNode out = indexList.addObject();
            out.put("name", entry.getKey());
            out.put("unique", index.unique);
            out.put("primary", isPrimary);
            out.put("definition", "CREATE " + (index.unique ? "UNIQUE " : "") + "INDEX "
                    + Engine.quote(entry.getKey()) + " ON " + qualified
                    + " (" + String.join(", ", index.columns.values()) + ")");
            if (index.unique && !isPrimary) {
                ObjectNode constraint = constraints.addObject();
                constraint.put("name", entry.getKey());
                constraint.put("kind", "unique");
                ArrayNode cols = constraint.putArray("columns");
                names.forEach(cols::add);
                constraint.put("definition", "UNIQUE (" + quoted(names) + ")");
            }
        }

        ArrayNode foreignKeys = table.putArray("foreign_keys");
        for (Key key : keys(meta.getImportedKeys(null, schema, name))) {
            ObjectNode out = foreignKeys.addObject();
            out.put("name", key.name);
            ArrayNode cols = out.putArray("columns");
            key.columns.values().forEach(cols::add);
            out.put("referenced_schema", key.pkSchema);
            out.put("referenced_table", key.pkTable);
            ArrayNode refs = out.putArray("referenced_columns");
            key.referenced.values().forEach(refs::add);
        }
        table.set("constraints", constraints);
        return table;
    }

    private static String quoted(List<String> names) {
        return String.join(", ", names.stream().map(Engine::quote).toList());
    }

    private static final class Index {
        boolean unique;
        final TreeMap<Integer, String> columns = new TreeMap<>();
        final TreeMap<Integer, String> names = new TreeMap<>();
    }

    private static final class Key {
        String name;
        String pkSchema;
        String pkTable;
        String fkSchema;
        String fkTable;
        final TreeMap<Integer, String> columns = new TreeMap<>();
        final TreeMap<Integer, String> referenced = new TreeMap<>();
    }

    /** Foreign keys from {@code getImportedKeys} or {@code getExportedKeys}, by name. */
    private static List<Key> keys(ResultSet rs) throws SQLException {
        Map<String, Key> keys = new LinkedHashMap<>();
        try (rs) {
            while (rs.next()) {
                String fkTable = rs.getString("FKTABLE_NAME");
                String fkName = rs.getString("FK_NAME");
                String id = (fkName == null ? "" : fkName) + "\u0000" + rs.getString("FKTABLE_SCHEM") + "\u0000" + fkTable;
                Key key = keys.computeIfAbsent(id, k -> new Key());
                key.name = fkName == null ? "fk_" + fkTable : fkName;
                key.pkSchema = rs.getString("PKTABLE_SCHEM");
                key.pkTable = rs.getString("PKTABLE_NAME");
                key.fkSchema = rs.getString("FKTABLE_SCHEM");
                key.fkTable = fkTable;
                int seq = rs.getShort("KEY_SEQ");
                key.columns.put(seq, rs.getString("FKCOLUMN_NAME"));
                key.referenced.put(seq, rs.getString("PKCOLUMN_NAME"));
            }
        }
        return new ArrayList<>(keys.values());
    }

    ArrayNode referencingKeys(String schema, String name) throws SQLException {
        ArrayNode out = JSON.arrayNode();
        for (Key key : keys(meta().getExportedKeys(null, schema, name))) {
            ObjectNode entry = out.addObject();
            entry.put("schema", key.fkSchema);
            entry.put("table", key.fkTable);
            entry.put("name", key.name);
            ArrayNode cols = entry.putArray("columns");
            key.columns.values().forEach(cols::add);
            ArrayNode refs = entry.putArray("referenced_columns");
            key.referenced.values().forEach(refs::add);
        }
        return out;
    }

    ArrayNode columns(String schema) throws SQLException {
        DatabaseMetaData meta = meta();
        ArrayNode out = JSON.arrayNode();
        try (ResultSet rs = meta.getColumns(null, exact(meta, schema), "%", "%")) {
            while (rs.next()) {
                if (!schema.equals(rs.getString("TABLE_SCHEM"))) {
                    continue;
                }
                out.addObject()
                        .put("table", rs.getString("TABLE_NAME"))
                        .put("name", rs.getString("COLUMN_NAME"))
                        .put("native_type", typeText(rs));
            }
        }
        return out;
    }
}
