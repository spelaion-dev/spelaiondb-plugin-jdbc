package dev.spelaion.jdbc;

import java.io.EOFException;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;

/**
 * The frames of SpelaionDB's plugin protocol ({@code docs/plugin-protocol.md}, "Frames"): four
 * bytes of length (little-endian, what follows the field), one byte of kind, the payload.
 */
final class Frames {
    static final int MESSAGE = 1;
    static final int DATA = 2;
    /** A frame is at most 64 MiB: a longer one ends the conversation. */
    static final int MAX = 64 << 20;
    /** The bytes of a stream are cut into data frames of at most this many. */
    static final int DATA_CHUNK = 1 << 20;
    /** Data flag: these bytes start a new IPC stream on that id. */
    static final int START = 1;

    private Frames() {}

    /** One frame as it was read. */
    record Frame(int kind, byte[] payload) {}

    /** The next frame, or {@code null} when the input ended between two frames. */
    static Frame read(InputStream in) throws IOException {
        byte[] head = new byte[4];
        int got = readFully(in, head, 0, 4);
        if (got == 0) {
            return null;
        }
        if (got < 4) {
            throw new EOFException("the input ended inside a frame's length");
        }
        long length = (head[0] & 0xffL) | (head[1] & 0xffL) << 8 | (head[2] & 0xffL) << 16
                | (head[3] & 0xffL) << 24;
        // Refused before anything is allocated.
        if (length < 1 || length > MAX) {
            throw new IOException("a frame of " + length + " bytes");
        }
        int kind = in.read();
        if (kind < 0) {
            throw new EOFException("the input ended inside a frame");
        }
        byte[] payload = new byte[(int) length - 1];
        if (readFully(in, payload, 0, payload.length) < payload.length) {
            throw new EOFException("the input ended inside a frame");
        }
        return new Frame(kind, payload);
    }

    private static int readFully(InputStream in, byte[] into, int from, int length)
            throws IOException {
        int done = 0;
        while (done < length) {
            int n = in.read(into, from + done, length - done);
            if (n < 0) {
                break;
            }
            done += n;
        }
        return done;
    }

    /** Writes whole frames, one at a time: every thread of the bridge shares it. */
    static final class Writer {
        private final OutputStream out;
        private boolean broken;

        Writer(OutputStream out) {
            this.out = out;
        }

        synchronized void message(byte[] json) {
            write(MESSAGE, null, json, 0, json.length);
        }

        /** The bytes of one stream, cut into frames; only the first carries {@code start}. */
        synchronized void data(long stream, boolean start, byte[] bytes) {
            int offset = 0;
            boolean first = true;
            do {
                int length = Math.min(DATA_CHUNK, bytes.length - offset);
                byte[] head = new byte[9];
                for (int i = 0; i < 8; i++) {
                    head[i] = (byte) (stream >>> (8 * i));
                }
                head[8] = (byte) (start && first ? START : 0);
                write(DATA, head, bytes, offset, length);
                offset += length;
                first = false;
            } while (offset < bytes.length);
        }

        private void write(int kind, byte[] head, byte[] body, int offset, int length) {
            if (broken) {
                return;
            }
            int headLength = head == null ? 0 : head.length;
            long total = 1L + headLength + length;
            try {
                out.write(new byte[] {
                    (byte) total, (byte) (total >>> 8), (byte) (total >>> 16), (byte) (total >>> 24),
                    (byte) kind
                });
                if (head != null) {
                    out.write(head);
                }
                out.write(body, offset, length);
                out.flush();
            } catch (IOException e) {
                // The core is gone: its end of the pipe closed. Nothing can be said to it now;
                // the input closing ends the bridge.
                broken = true;
                Log.line("the output closed: " + e.getMessage());
            }
        }
    }
}
