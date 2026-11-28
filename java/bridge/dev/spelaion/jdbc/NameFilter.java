package dev.spelaion.jdbc;

import com.fasterxml.jackson.databind.JsonNode;
import java.util.ArrayList;
import java.util.List;

/**
 * The explorer's include and exclude patterns ({@code spelaion-driver-api}'s {@code NameFilter},
 * ADR-025), matched as SpelaionDB matches them: {@code *} or {@code %} any run of characters,
 * {@code ?} one, a backslash escapes the next; case is ignored and {@code _} is literal.
 */
final class NameFilter {
    private NameFilter() {}

    /** {@code filter} is the request's {@code filter}, or missing: then every name matches. */
    static boolean matches(JsonNode filter, String name) {
        if (filter == null || filter.isNull() || filter.isMissingNode()) {
            return true;
        }
        JsonNode include = filter.path("include");
        JsonNode exclude = filter.path("exclude");
        boolean included = !include.isArray() || include.isEmpty();
        if (!included) {
            for (JsonNode pattern : include) {
                if (pattern(pattern.asText(), name)) {
                    included = true;
                    break;
                }
            }
        }
        if (!included) {
            return false;
        }
        if (exclude.isArray()) {
            for (JsonNode pattern : exclude) {
                if (pattern(pattern.asText(), name)) {
                    return false;
                }
            }
        }
        return true;
    }

    private static final int ANY = -1;
    private static final int ONE = -2;

    static boolean pattern(String pattern, String name) {
        List<Integer> tokens = new ArrayList<>();
        int[] chars = pattern.codePoints().toArray();
        for (int i = 0; i < chars.length; i++) {
            int c = chars[i];
            if (c == '*' || c == '%') {
                if (tokens.isEmpty() || tokens.get(tokens.size() - 1) != ANY) {
                    tokens.add(ANY);
                }
            } else if (c == '?') {
                tokens.add(ONE);
            } else if (c == '\\') {
                int escaped = i + 1 < chars.length ? chars[++i] : '\\';
                lower(escaped).forEach(tokens::add);
            } else {
                lower(c).forEach(tokens::add);
            }
        }
        List<Integer> text = new ArrayList<>();
        name.codePoints().forEach(c -> lower(c).forEach(text::add));

        int t = 0;
        int n = 0;
        int starT = -1;
        int starN = -1;
        while (n < text.size()) {
            Integer token = t < tokens.size() ? tokens.get(t) : null;
            if (token != null && token == ANY) {
                starT = t;
                starN = n;
                t++;
            } else if (token != null && (token == ONE || token.equals(text.get(n)))) {
                t++;
                n++;
            } else if (starT >= 0) {
                t = starT + 1;
                starN++;
                n = starN;
            } else {
                return false;
            }
        }
        for (; t < tokens.size(); t++) {
            if (tokens.get(t) != ANY) {
                return false;
            }
        }
        return true;
    }

    private static List<Integer> lower(int c) {
        return new String(Character.toChars(c)).toLowerCase(java.util.Locale.ROOT).codePoints().boxed().toList();
    }
}
