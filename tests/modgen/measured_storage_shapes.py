"""Generators for measured_storage_shapes (tests/module_diff.py): the four measured storage shapes (byte-offset scale, pointer advance, cursor after word copy, wide timer return) with the judge's rows."""
from .common import mutate


def variants_py(*a):
    from decomprepair import measured_storage_shapes
    return measured_storage_shapes.variants(*a[:5], big_endian=a[5])


WRAPPERS = {"measured_storage_shapes.variants": variants_py}


def rows_for(operations, changes):
    return [["r", op, changes[i]] if i in changes else [" ", op, op] for i, op in enumerate(operations)]


def annotate(ops):
    return "\n".join(f"/* {i:06X} {0x80000000 + 4 * i:08X} 00000000 */ {op}" for i, op in enumerate(ops))


ADVANCE = '''void f(void *state) {
    void *cursor;
    cursor = M2C_FIELD(state, void **, 20);
    M2C_FIELD(cursor, s32 *, 0) = value;
    M2C_FIELD(cursor, s32 *, 4) = 0;
    M2C_FIELD(state, void **, 20) = (void *) (M2C_FIELD(state, void **, 20) + 8);
}
'''
ADVANCE_OPS = ['lw $v1, 20($a0)', 'sw $a1, 0($v1)', 'sw $zero, 4($v1)', 'lw $v0, 20($a0)', 'addiu $v1, $v0, 8', 'jr $ra', 'sw $v1, 20($a0)']
ADVANCE_CH = {4: 'addiu $v0, $v0, 8', 6: 'sw $v0, 20($a0)'}
ADVANCE_EDITS = [("+ 8", "+ 16"), ("    M2C_FIELD(cursor, s32 *, 0)", "    save(&cursor);\n    M2C_FIELD(cursor, s32 *, 0)"), ("void *cursor;", "int cursor;"),
                 ("20);\n    M2C", "24);\n    M2C"), ("M2C_FIELD(cursor, s32 *, 4) = 0;", "cursor = 0;"), ("    cursor = M2C", "    cursor = M2C_FIELD(state, void **, 20);\n    cursor = M2C")]

CURSOR = '''void f(void *out, void *in) {
    void *cursor;
    cursor = in;
    M2C_FIELD(out, s32 *, 16) = (s32) M2C_FIELD(in, s32 *, 8);
    send(cursor);
}
'''
CURSOR_OPS = ['move $t0, $zero', 'sw $v0, 12($t1)', 'lw $v0, 8($a1)', 'move $a3, $a1', 'move $a2, $a0', 'sw $v0, 16($t1)', 'lw $v0, 12($a3)']
CURSOR_CH = {0: CURSOR_OPS[3], 2: 'lw $v0, 8($a3)', 3: CURSOR_OPS[0]}
CURSOR_EDITS = [("FIELD(in", "FIELD(cursor"), ("    cursor = in;", "    if (ready)\n        cursor = in;"), ("s32 *, 8", "s32 *, 12"), ("void *cursor;", "int cursor;"), ("(s32) M2C", "(u32) M2C"),
                ("send(cursor);", "send(cursor); use(cursor);")]

WIDE = '''s32 osGetTime(); /* extern */
void f(void) {
    s32 result;
    if (ready) {
        result = osGetTime();
        M2C_FIELD(&state, s32 *, 32) = result;
        M2C_FIELD(&state, u32 *, 36) = (u32) (u64) result;
    }
}
'''
WIDE_OPS = ['jal osGetTime', 'nop', 'lui $at, %hi(state + 0x20)', 'sw $v0, %lo(state + 0x20)($at)', 'lui $at, %hi(state + 0x24)', 'sw $v1, %lo(state + 0x24)($at)']
WIDE_EDITS = [("*, 36)", "*, 40)"), ("s32 osGetTime();", "u8 osGetTime();"), ("s32 result;", "s32 result;\n    s32 other;"), ("result = osGetTime();", "result = osGetTime(); osGetTime();"),
              ("(u32) (u64) result", "(u32) result"), ("/* extern */", ""), ("    s32 result;\n", "")]

SCALE = """extern s16 key;
extern s32 first, second;
void f(void) {
    s32 initial;
    s32 reload;
    initial = key * 4;
    use(*(s32 *)((s8 *)&first + initial));
    reload = key * 0x4;
    use(*(s32 *)((s8 *)&second + reload));
}
"""
SCALE_OPS = ['sll $v1, $v0, 4', 'lw $a0, 0($v1)', 'sll $v0, $v0, 0x4']
SCALE_CH = {0: 'sll $v1, $v0, 2', 2: 'sll $v0, $v0, 2'}
SCALE_EDITS = [("use(*(s32 *)((s8 *)&second + reload));", "use(reload);"), ("reload = key", "reload = other"), ("key * 0x4", "key * 8"), ("s32 reload;", "s16 reload;"),
               ("initial = key * 4;", "initial = key * 4;\n    initial = 3;"), ("(s8 *)&first", "(u8 *)&first")]


def row_edit(rng, rows, changes_pool):
    k = rng.random()
    if k < .08 and rows:
        rows.pop(rng.randrange(len(rows)))
    elif k < .25 and rows:
        i = rng.randrange(len(rows))
        j = rng.choice([1, 2])
        rows[i][j] = rows[i][j].replace("$v0", "$v1").replace("8", "9") if rng.random() < .5 else rows[i][j] + " "
    elif k < .3:
        rows.append(["r", "nop", "nop"])
    return rows


def args(rng):
    kind = rng.randrange(4)
    if kind == 0:
        src = mutate(rng, ADVANCE, ADVANCE_EDITS, rounds=(0, 0, 1, 1, 2))
        ch = dict(ADVANCE_CH)
        if rng.random() < .15:
            ch[6] = "sw $v0, 24($a0)"
        rows = rows_for(ADVANCE_OPS, ch)
        asm = ""
    elif kind == 1:
        src = mutate(rng, CURSOR, CURSOR_EDITS, rounds=(0, 0, 1, 1, 2))
        rows = rows_for(CURSOR_OPS, CURSOR_CH)
        asm = ""
    elif kind == 2:
        src = mutate(rng, WIDE, WIDE_EDITS, rounds=(0, 0, 1, 1, 2))
        rows = rows_for(WIDE_OPS, {5: "sw $v0, %lo(state + 0x24)($at)"})
        ops = list(WIDE_OPS)
        if rng.random() < .2:
            ops[4] = "li $v1, 3"
        asm = annotate(ops)
    else:
        src = mutate(rng, SCALE, SCALE_EDITS, rounds=(0, 0, 1, 1, 2))
        ch = dict(SCALE_CH)
        if rng.random() < .2:
            ch[2] = "sll $v0, $v1, 2"
        rows = rows_for(SCALE_OPS, ch)
        asm = ""
    rows = row_edit(rng, rows, None)
    header = rng.choice(["", "", "", "", "s32 osGetTime(void);"])
    return [src, "f" if rng.random() < .95 else "g", header, rows, asm, rng.random() < .8]


FUNCTIONS = {"measured_storage_shapes.variants": args}
