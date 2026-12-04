"""Generators for measured_cursor_publish (tests/module_diff.py): the cursor publish, zero initializer, word store and command cursor sources of its tests, with measured rows."""

PUBLISH = """extern void *volatile stream;
void f(void) {
    void *cursor;
    s32 flag;
    cursor = stream;
    stream = cursor;
    flag = mode;
    cursor += 8;
    consume(flag);
}
"""
PUBLISH_ROWS = [['<', 'addiu $a2, $a2, 8', ''], [' ', 'lui $at, %hi(stream)', 'lui $at, %hi(stream)'], [' ', 'sw $a2, %lo(stream)($at)', 'sw $a2, %lo(stream)($at)']]
PUBLISH_EDITS = [("cursor += 8;", "cursor += 4;"), ("cursor += 8;", "cursor += 0;"), ("cursor += 8;", "cursor += 0x8;"), ("extern void *volatile", "extern void *"), ("extern void *volatile", "extern int"),
                 ("void *cursor;", "int cursor;"), ("void *cursor;", "void *cursor, *x;"), ("stream = cursor;", "stream = other;"), ("flag = mode;", "flag = mode(1);"), ("consume(flag);", "consume();"),
                 ("s32 flag;", "s32 flag; s32 stream2;"), ("void f", "int f"), ("flag = mode;", "stream = mode;"), ("consume(flag);", "&cursor;")]
ZERO = """void f(s32 flags) {
    s32 a;
    register s32 b;
    a = 0;
    if (flags & 2) {
        b = 0;
        c = 255;
        goto shared;
    }
    if (flags & 4) {
        return;
    }
    {
        a = 255;
        b = 255;
shared:
        consume(a, b);
    }
}
"""
ZERO_ROWS = [['r', 'move $a3, $zero', 'move $a1, $zero'], ['r', 'move $a1, $zero', 'move $a3, $zero']]
ZERO_EDITS = [("a = 255;", "consume(a); a = 255;"), ("b = 0;", "a = 0;"), ("register s32 b;", "s32 b;"), ("register s32 b;", "u32 b;"), ("register s32 b;", "float b;"), ("flags & 4", "flags & 0x4"),
              ("goto shared;", "goto other;"), ("shared:", "other:"), ("        c = 255;\n", ""), ("        c = 255;\n", "        c = 1; d = 2;\n"), ("        c = 255;\n", "        c = 1; d = 2; e = 3; f = 4;\n"),
              ("consume(a, b);", "&a; consume(a, b);"), ("a = 255;\n        b = 255;", "b = 255;\n        a = 255;"), ("a = 255;", "a = 255; if (x) {}"), ("void f", "int f"), ("return;", "return 1;"),
              ("b = 255;", "b = 255; a = 3;"), ("b = 0;", "b = 1;")]
WORD_CLEAR = '(*(s32 *)((char *)(out) + 4)) = 0;'
WORD_CMD = '(*(s32 *)((char *)(out) + 0)) = 0xDF000000;'
WORD = f'void f(void *p) {{ void *out; out = p;\n    {WORD_CLEAR}\n    {WORD_CMD}\n}}'
WORD_ROWS = [['i', 'sw $v0, ($v1)', 'sw $zero, 4($v1)'], ['i', 'sw $zero, 4($v1)', 'sw $v0, ($v1)']]
WORD_EDITS = [("s32 *", "volatile s32 *"), (" + 4", " + 0"), (" + 4", " + 8"), (" + 4", " + 6"), ("\n    " + WORD_CMD, "\n    call(); " + WORD_CMD), ("0xDF000000", "0"), ("= 0;\n", "= 1;\n"), ("void *out;", "int out;"),
              ("void *out;", "void *out, *o2;"), ("\n    (*", "\n\t(*"), (";\n    (*", "; (*"), (";\n    (*", ";(*"), ("out = p;", "out = p; out2 = 1;"), ("0xDF000000", "5"), ("void f", "int f")]
COMMAND = """extern void *commands;
void f(void) {
    *((s32 *) (((char *) commands) + 0)) = 0xDB080000;
    scale = tint;
    *((s32 *) (((char *) commands) + 4)) = scale;
    red = r;
    commands = commands + 8;
    blue = b;
    green = g;
}"""
COMMAND_ROWS = [['r', 'sw $v0, ($a2)', 'sw $v0, ($v1)'], ['>', '', 'lw $v0, %lo(commands)($v0)'], ['r', 'sw $a0, 4($a2)', 'sw $a0, 4($v0)'], ['r', 'lbu $v0, %lo(r)($v0)', 'lbu $v1, %lo(r)($v1)'],
                ['i', 'lbu $v1, %lo(g)($v1)', 'lbu $a0, %lo(b)($a0)'], ['i', 'lbu $a0, %lo(b)($a0)', 'lbu $a1, %lo(g)($a1)'], ['r', 'addiu $a2, $a2, 8', 'addiu $v0, $v0, 8'],
                ['r', 'sw $a2, %lo(commands)($at)', 'sw $v0, %lo(commands)($at)'], ['r', 'sb $v0, %lo(red)($at)', 'sb $v1, %lo(red)($at)'], ['i', 'sb $v1, %lo(green)($at)', 'sb $a0, %lo(blue)($at)'],
                ['i', 'sb $a0, %lo(blue)($at)', 'sb $a1, %lo(green)($at)']]
COMMAND_EDITS = [("green = g;", "green = b;"), ("commands = commands + 8;", "commands = commands + 4;"), ("extern void *commands;", "extern int commands;"), ("+ 4)) = scale;", "+ 4)) = scale; x = 1;"),
                 ("scale = tint;\n", ""), ("    red = r;", "    red = r; /* c */"), ("    red = r;", "#define Q 1\n    red = r;"), ("blue = b;", "blue = commands;"), ("void f", "int f"),
                 ("0xDB080000;", "0xDB080000; /* x */"), ("    scale = tint;", "\tscale = tint;"), ("green = g;", "green = g; y = z;")]
ROW_EDITS = [(1, 0), (2, 0), (4, 0)]


def edit_text(rng, src, edits, rounds=(0, 0, 1, 1, 2)):
    for _ in range(rng.choice(rounds)):
        old, new = rng.choice(edits)
        src = src.replace(old, new, 1)
    return src


def tweak_rows(rng, rows):
    rows = [list(r) for r in rows]
    for _ in range(rng.choice([0, 0, 0, 1, 2])):
        k = rng.randrange(len(rows))
        j = rng.choice([1, 2])
        rows[k][j] = rng.choice([rows[k][j].replace("8", "4"), rows[k][j].replace("$a2", "$a3"), rows[k][j].replace("4(", "8("), rows[k][j].replace("$v1", "$v0"), rows[k][j].replace("sb", "sh"),
                                 rows[k][j].replace("lbu", "lw"), rows[k][j] + " ", rows[k][j].replace("$zero", "$v0"), "", rows[k][1] if j == 2 else rows[k][2]])
    r = rng.random()
    if r < .06:
        rows = rows[1:]
    elif r < .1:
        rows = rows[:-1]
    elif r < .13:
        rows = []
    elif r < .18 and len(rows) > 1:
        i = rng.randrange(len(rows) - 1)
        rows[i], rows[i + 1] = rows[i + 1], rows[i]
    return rows


def args(rng):
    kind = rng.choice(["p", "z", "w", "c"])
    src, rows, edits = {"p": (PUBLISH, PUBLISH_ROWS, PUBLISH_EDITS), "z": (ZERO, ZERO_ROWS, ZERO_EDITS), "w": (WORD, WORD_ROWS, WORD_EDITS), "c": (COMMAND, COMMAND_ROWS, COMMAND_EDITS)}[kind]
    return [edit_text(rng, src, edits), rng.choice(["f"] * 14 + ["g"]), tweak_rows(rng, rows)]


FUNCTIONS = {"measured_cursor_publish.variants": args}
