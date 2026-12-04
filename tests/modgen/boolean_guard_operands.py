"""Generators for boolean_guard_operands (tests/module_diff.py): m2c guards `(flag = value != NULL, ready()) && (flag & (ptr != NULL))` with the judge's sltu/and rows."""
from .common import mutate

SPLICE = """void f(void *value) {
    int flag;
    void *ptr;
    ptr = fetch();
    if ((flag = value != NULL, ready()) && (flag & (ptr != NULL))) {
        sink();
    }
}"""
SINK = """void f(void) {
    int flag;
    void *ptr;
    void *other;
    ptr = fetch();
    other = fetch();
    if (((flag = ptr != NULL, ready()) || (flag = ptr != NULL, available())) && (flag && other != NULL)) {
        sink();
    }
}"""
SPLICE_ROWS = [['|', 'sltu $v1, $zero, $s2', 'beqz $s2, 0x50'], ['|', 'and $v0, $v0, $v1', 'andi $v0, $a0, 1']]
SINK_ROWS = [['r', 'sltu $v0, $zero, $s4', 'sltu $a0, $zero, $s4'], ['|', 'sltu $v0, $zero, $s4', 'nop'],
             ['r', 'sltu $v1, $zero, $s2', 'sltu $v0, $zero, $s2'], ['r', 'and $v0, $v0, $v1', 'and $v0, $a0, $v0']]
EDITS = [("value != NULL", "2"), ("void *ptr", "void *volatile ptr"), ("sink();", "sink(&flag);"), ("flag & (ptr", "flag && (ptr"), ("int flag;", "int flag;\n    int flag2;"),
         ("other = fetch();", "other = fetch(); escape(&ptr);"), ("ready()", "(ptr = fetch(), ready())"), ("flag && other", "flag && (other != NULL)"),
         ("void *other;", "void *other;\n    void *ptr2;"), ("ptr = fetch();", "ptr = fetch();\n    ptr++;"), ("int flag;", "float flag;"), ("flag & (ptr != NULL)", "flag & (ptr != NULL) & flag"),
         ("(flag = ptr != NULL, available())", "(flag = other != NULL, available())"), ("void f(void *value) {", "void f(void *value) {\n    asm(\"nop\");"),
         ("if (", "while ("), ("flag & (ptr", "flag &(ptr"), ("flag = value != NULL", "flag = value == NULL"), ("ptr = fetch();", "ptr = fetch();\n    if (x) { y(); }")]
HEADERS = ["", "", "", "", "#define NULL read_null()", "#define NULL 0", "#define NULL ((void *)0)", "#define ready() \\\n mutate(ptr)", "#define flag 1", "#undef NULL", "typedef volatile int vint;"]
ROW_EDITS = [("$s2", "$s3"), ("beqz", "bnez"), ("andi $v0, $a0, 1", "andi $v0, $a0, 2"), ("and $v0, $v0, $v1", "or $v0, $v0, $v1"), ("'nop'", "'nop'")]


def rows_for(rng, kind):
    base = SPLICE_ROWS if kind == 0 else SINK_ROWS
    rows = [list(r) for r in base]
    k = rng.random()
    if k < .12:
        rows = rows[1:]
    elif k < .25:
        rows = rows[:-1]
    elif k < .4:
        i = rng.randrange(len(rows))
        j = rng.choice([1, 2])
        old, new = rng.choice(ROW_EDITS[:4])
        rows[i][j] = rows[i][j].replace(old, new)
    elif k < .5:
        rows.insert(rng.randrange(len(rows) + 1), ["r", "nop", "nop"])
    elif k < .55:
        rows = rows + [list(r) for r in (SPLICE_ROWS if kind else SINK_ROWS)]
    return rows


def args(rng):
    kind = rng.randrange(2)
    src = mutate(rng, SPLICE if kind == 0 else SINK, EDITS, rounds=(0, 0, 0, 1, 2))
    if kind == 1 and rng.random() < .3:
        src = src.replace("flag && other", "flag && (other != NULL)")
    return [src, "f" if rng.random() < .95 else "g", rows_for(rng, kind), rng.choice(HEADERS)]


FUNCTIONS = {"boolean_guard_operands.variants": args}
