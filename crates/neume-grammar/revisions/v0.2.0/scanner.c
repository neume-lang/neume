// Layout-rule scanner for the neume DSL.
//
// Emits three external tokens used by grammar.js to delimit blocks
// without an explicit `end` keyword:
//
//   _newline : statement-separating newline at the current indent.
//   _indent  : the next non-blank line is strictly deeper than the
//              top of the indent stack; push it and emit one _indent.
//   _dedent  : the next non-blank line is strictly shallower than
//              the top of the stack; pop one level and emit one
//              _dedent. The scanner fires _dedent again on the next
//              `_scan` call when more pops are needed (multi-level
//              dedent). EOF flushes the stack the same way.
//
// Inside parentheses, brackets, and braces tree-sitter naturally
// skips whitespace in `extras`, so callers never ask for layout
// tokens there; the scanner short-circuits when none are valid.

#include "tree_sitter/parser.h"
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

enum NeumeToken {
    NEUME_NEWLINE,
    NEUME_INDENT,
    NEUME_DEDENT,
    // Emitted in place of NEUME_NEWLINE when an indented follow-on
    // line begins with a transform-chain operator (`|>`, `>>`, `||`); the
    // grammar absorbs it so the operator continues the current
    // expression instead of starting a new statement.
    NEUME_PIPE_CONTINUATION,
};

// Maximum indent stack depth we serialize.
#define NEUME_MAX_STACK 256

typedef struct {
    // Stack of column positions. stack[0] is always 0 (top-level).
    uint16_t stack[NEUME_MAX_STACK];
    uint16_t depth; // number of valid entries (>= 1)
    // Queued tokens to emit on subsequent _scan calls without
    // consuming further input. After the first newline at a dedent
    // boundary we owe the parser the trailing _newline of the
    // statement that just ended plus one _dedent per popped level.
    bool queued_newline;
    uint16_t queued_dedents;
} Scanner;

static void scanner_reset(Scanner *s) {
    s->stack[0] = 0;
    s->depth = 1;
    s->queued_newline = false;
    s->queued_dedents = 0;
}

void *tree_sitter_neume_external_scanner_create(void) {
    Scanner *s = (Scanner *)malloc(sizeof(Scanner));
    if (s != NULL) {
        scanner_reset(s);
    }
    return s;
}

void tree_sitter_neume_external_scanner_destroy(void *payload) {
    free(payload);
}

unsigned tree_sitter_neume_external_scanner_serialize(void *payload,
                                                      char *buffer) {
    Scanner *s = (Scanner *)payload;
    unsigned size = 0;
    buffer[size++] = (char)(s->depth & 0xff);
    buffer[size++] = (char)((s->depth >> 8) & 0xff);
    buffer[size++] = (char)(s->queued_dedents & 0xff);
    buffer[size++] = (char)((s->queued_dedents >> 8) & 0xff);
    buffer[size++] = s->queued_newline ? 1 : 0;
    for (uint16_t i = 0; i < s->depth; i++) {
        uint16_t col = s->stack[i];
        buffer[size++] = (char)(col & 0xff);
        buffer[size++] = (char)((col >> 8) & 0xff);
    }
    return size;
}

void tree_sitter_neume_external_scanner_deserialize(void *payload,
                                                    const char *buffer,
                                                    unsigned length) {
    Scanner *s = (Scanner *)payload;
    scanner_reset(s);
    if (length < 5) {
        return;
    }
    unsigned size = 0;
    uint16_t depth = (uint16_t)((unsigned char)buffer[size]) |
                     ((uint16_t)((unsigned char)buffer[size + 1]) << 8);
    size += 2;
    uint16_t pending = (uint16_t)((unsigned char)buffer[size]) |
                       ((uint16_t)((unsigned char)buffer[size + 1]) << 8);
    size += 2;
    bool newline = buffer[size++] != 0;
    if (depth == 0 || depth > NEUME_MAX_STACK) {
        return;
    }
    s->depth = 0;
    for (uint16_t i = 0; i < depth && size + 1 < length; i++) {
        uint16_t col = (uint16_t)((unsigned char)buffer[size]) |
                       ((uint16_t)((unsigned char)buffer[size + 1]) << 8);
        size += 2;
        s->stack[s->depth++] = col;
    }
    if (s->depth == 0) {
        s->stack[0] = 0;
        s->depth = 1;
    }
    s->queued_dedents = pending;
    s->queued_newline = newline;
}

// Skip a `#` line comment. Caller has consumed the leading `#`.
static void skip_line_comment(TSLexer *lexer) {
    while (lexer->lookahead != 0 && lexer->lookahead != '\n') {
        lexer->advance(lexer, true);
    }
}

bool tree_sitter_neume_external_scanner_scan(void *payload, TSLexer *lexer,
                                             const bool *valid_symbols) {
    Scanner *s = (Scanner *)payload;

    // Drain queued newline first, then queued dedents. The order
    // matters: the last statement inside a block needs its trailing
    // _newline before the _dedent that closes the block.
    if (s->queued_newline && valid_symbols[NEUME_NEWLINE]) {
        s->queued_newline = false;
        lexer->result_symbol = NEUME_NEWLINE;
        return true;
    }
    if (s->queued_dedents > 0 && valid_symbols[NEUME_DEDENT]) {
        s->queued_dedents--;
        if (s->depth > 1) {
            s->depth--;
        }
        lexer->result_symbol = NEUME_DEDENT;
        return true;
    }

    // EOF: flush trailing newline (if any) then remaining dedents.
    if (lexer->eof(lexer)) {
        if (s->depth > 1) {
            if (valid_symbols[NEUME_NEWLINE]) {
                // Queue the dedents for subsequent calls.
                s->queued_dedents = s->depth - 1;
                lexer->result_symbol = NEUME_NEWLINE;
                return true;
            }
            if (valid_symbols[NEUME_DEDENT]) {
                s->depth--;
                lexer->result_symbol = NEUME_DEDENT;
                return true;
            }
        }
        if (valid_symbols[NEUME_NEWLINE]) {
            lexer->result_symbol = NEUME_NEWLINE;
            return true;
        }
        return false;
    }

    // A Windows line ending is one layout boundary. Leave a lone CR to
    // the grammar's whitespace rule.
    if (lexer->lookahead == '\r') {
        lexer->advance(lexer, true);
    }
    if (lexer->lookahead != '\n') {
        return false;
    }

    // Consume the newline plus any following blank or comment-only
    // lines, then measure the indentation of the next content line.
    lexer->advance(lexer, true);
    uint32_t col = 0;
    while (true) {
        if (lexer->lookahead == ' ') {
            col++;
            lexer->advance(lexer, true);
        } else if (lexer->lookahead == '\t') {
            col = (col / 8 + 1) * 8;
            lexer->advance(lexer, true);
        } else if (lexer->lookahead == '\r') {
            lexer->advance(lexer, true);
        } else if (lexer->lookahead == '\n') {
            col = 0;
            lexer->advance(lexer, true);
        } else if (lexer->lookahead == 0) {
            // Hit EOF while skipping blanks.
            if (valid_symbols[NEUME_DEDENT] && s->depth > 1) {
                lexer->mark_end(lexer);
                s->depth--;
                lexer->result_symbol = NEUME_DEDENT;
                return true;
            }
            if (valid_symbols[NEUME_NEWLINE]) {
                lexer->mark_end(lexer);
                lexer->result_symbol = NEUME_NEWLINE;
                return true;
            }
            return false;
        } else if (lexer->lookahead == '#') {
            // `#` line comment: swallow it and the rest of the line.
            lexer->advance(lexer, true);
            skip_line_comment(lexer);
            col = 0;
        } else {
            break;
        }
    }

    lexer->mark_end(lexer);

    // Transform-chain continuation. A follow-on line whose first token is a
    // chain operator (`|>`, `>>`, `||`) continues the current
    // expression rather than starting a new statement. The token so
    // far ends before the operator (mark_end above); emitting
    // NEUME_PIPE_CONTINUATION here consumes only the intervening
    // newline and indentation and leaves the operator to lex inline,
    // so the multi-line chain builds the same tree as the inline form.
    // The grammar makes NEUME_PIPE_CONTINUATION valid only in a transform
    // chain's operand position, which keeps this from firing where a
    // statement-terminating newline is the sole legal token.
    if (valid_symbols[NEUME_PIPE_CONTINUATION]) {
        int32_t first = lexer->lookahead;
        if (first == '|' || first == '>') {
            lexer->advance(lexer, false);
            int32_t second = lexer->lookahead;
            if ((first == '|' && (second == '>' || second == '|')) ||
                (first == '>' && second == '>')) {
                lexer->result_symbol = NEUME_PIPE_CONTINUATION;
                return true;
            }
        }
    }

    uint16_t top = s->stack[s->depth - 1];
    if (col > top) {
        if (valid_symbols[NEUME_INDENT] && s->depth < NEUME_MAX_STACK) {
            s->stack[s->depth++] = (uint16_t)col;
            lexer->result_symbol = NEUME_INDENT;
            return true;
        }
        // Indent wasn't asked for: emit a newline so the parser
        // treats the deeper line as a continuation at the same level.
        if (valid_symbols[NEUME_NEWLINE]) {
            lexer->result_symbol = NEUME_NEWLINE;
            return true;
        }
        return false;
    }
    if (col < top) {
        // Count how many levels we need to pop.
        uint16_t pops = 0;
        for (int16_t i = (int16_t)s->depth - 1; i >= 0; i--) {
            if (s->stack[i] <= col) {
                break;
            }
            pops++;
        }
        if (pops == 0) {
            // Shouldn't happen; fall through to newline.
            if (valid_symbols[NEUME_NEWLINE]) {
                lexer->result_symbol = NEUME_NEWLINE;
                return true;
            }
            return false;
        }
        // Emit _newline first so the in-block statement that just
        // ended terminates cleanly; queue the _dedent(s) for the
        // following _scan calls.
        if (valid_symbols[NEUME_NEWLINE]) {
            s->queued_dedents = pops;
            lexer->result_symbol = NEUME_NEWLINE;
            return true;
        }
        if (valid_symbols[NEUME_DEDENT]) {
            s->depth--;
            s->queued_dedents = (uint16_t)(pops - 1);
            lexer->result_symbol = NEUME_DEDENT;
            return true;
        }
        return false;
    }
    if (valid_symbols[NEUME_NEWLINE]) {
        lexer->result_symbol = NEUME_NEWLINE;
        return true;
    }
    return false;
}
