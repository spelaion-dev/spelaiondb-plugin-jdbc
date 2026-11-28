package dev.spelaion.jdbc;

import com.fasterxml.jackson.databind.JsonNode;
import java.io.ByteArrayInputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.sql.PreparedStatement;
import java.sql.SQLException;
import java.util.ArrayList;
import java.util.List;
import org.apache.arrow.memory.BufferAllocator;
import org.apache.arrow.vector.FieldVector;
import org.apache.arrow.vector.LargeVarCharVector;
import org.apache.arrow.vector.VectorSchemaRoot;
import org.apache.arrow.vector.ipc.ArrowStreamReader;

/**
 * {@code insert_rows} (ADR-038): the rows arrive first, as one Arrow IPC stream of nullable
 * {@code LargeUtf8} columns, one per target column; each value is bound to a prepared
 * {@code INSERT}, never written into its text. The engine converts the text to each column's
 * type, as it does a string literal.
 */
final class Insert {
    /** Rows sent to the database at once. */
    private static final int CHUNK = 1000;

    private Insert() {}

    static long rows(Session session, JsonNode target, byte[] ipc, BufferAllocator allocator)
            throws SQLException, DriverError {
        String schema = target.path("schema").asText("");
        String table = target.path("table").asText("");
        List<String> columns = new ArrayList<>();
        target.path("columns").forEach(c -> columns.add(c.asText()));
        if (table.isEmpty() || columns.isEmpty()) {
            throw DriverError.other("an import needs a table and its columns");
        }
        StringBuilder sql = new StringBuilder("INSERT INTO ");
        if (!schema.isEmpty()) {
            sql.append(Engine.quote(schema)).append('.');
        }
        sql.append(Engine.quote(table)).append(" (");
        sql.append(String.join(", ", columns.stream().map(Engine::quote).toList()));
        sql.append(") VALUES (").append("?, ".repeat(columns.size() - 1)).append("?)");

        long inserted = 0;
        try (BufferAllocator rows = allocator.newChildAllocator("import", 0, Long.MAX_VALUE);
                ArrowStreamReader reader = new ArrowStreamReader(new ByteArrayInputStream(ipc), rows);
                PreparedStatement insert = session.connection.prepareStatement(sql.toString())) {
            VectorSchemaRoot root = reader.getVectorSchemaRoot();
            if (root.getFieldVectors().size() != columns.size()) {
                throw DriverError.other("a row has " + root.getFieldVectors().size()
                        + " values for " + columns.size() + " columns");
            }
            int pending = 0;
            while (reader.loadNextBatch()) {
                List<FieldVector> vectors = root.getFieldVectors();
                for (int row = 0; row < root.getRowCount(); row++) {
                    for (int c = 0; c < vectors.size(); c++) {
                        FieldVector vector = vectors.get(c);
                        if (vector.isNull(row)) {
                            insert.setNull(c + 1, java.sql.Types.NULL);
                        } else if (vector instanceof LargeVarCharVector text) {
                            insert.setString(c + 1, new String(text.get(row), StandardCharsets.UTF_8));
                        } else {
                            throw DriverError.other("an import's column " + (c + 1) + " is not text");
                        }
                    }
                    insert.addBatch();
                    if (++pending == CHUNK) {
                        inserted += total(insert.executeBatch());
                        pending = 0;
                    }
                }
            }
            if (pending > 0) {
                inserted += total(insert.executeBatch());
            }
        } catch (IOException e) {
            throw DriverError.other("the rows of an import could not be read: " + e.getMessage());
        }
        return inserted;
    }

    private static long total(int[] counts) {
        long total = 0;
        for (int count : counts) {
            // A driver that cannot tell says SUCCESS_NO_INFO: one row each.
            total += count >= 0 ? count : 1;
        }
        return total;
    }
}
