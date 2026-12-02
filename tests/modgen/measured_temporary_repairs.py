"""Generators for measured_temporary_repairs (tests/module_diff.py): the module's own test shapes (a guarded load returned
directly, a null-guarded sub-object alias, a staged shift and mask in a call result byte or a word) with their row traces and
sources mutated so offsets, registers, widths and neighbours vary."""
from . import common

DIRECT = '''
s32 f(void *p) {
    s32 result = 0;
    if (p) result = *(s32 *)((char *)p + 0x10);
    return result;
}
'''
ALIAS = '''
void f(void *owner) {
    void *p;
    p = M2C_FIELD(owner, void **, 0xF4);
    if (p != NULL) {
        if (M2C_FIELD(p, u32 *, 0x5C)) use(M2C_FIELD(p, void **, 0x20));
    }
}
'''
GETTER = '''u32 status();
s32 f(void) {
    s32 result;
    result = 0;
    if (enabled) {
        result = (status() >> 3) & 1;
    }
    return result & 0xFF;
}
'''
WORD = '''s32 f(void) {
    u32 status;
    s32 result;
    status = read_status();
    result = (status >> 8) & 1;
    return result;
}
'''
EDITS = [("0x10", "0x14"), ("return result;", "done(); return result;"), ("result = 0", "result = 1"), ("s32 f", "int f"), ("s32 f", "u32 f"),
         ("if (p)", "if (q)"), ("(char *)p", "(char *)q"), ("*(s32 *)", "*(u8 *)"), ("0xF4", "0xF8"), ("0xF4", "244"), ("0xF4", "0xf4"),
         ("if (M2C_FIELD(p", "keep(p); if (M2C_FIELD(p"), ("void *p;", "void *p; void *q;"), ("void *p;\n", ""), ("p != NULL", "p == NULL"),
         ("0x5C", "0x5c"), ("M2C_FIELD(p, void **, 0x20)", "p"), (">> 3", ">> 9"), (">> 3", ">> 0"), (">> 8", ">> 7"), ("s32 result;", "u8 result;"),
         ("u32 status;", "s32 status;"), ("return result;", "return call(&result);"), ("(status() >> 3)", "(other() >> 3)"), ("u32 status();", ""),
         ("& 1;", "& 3;"), ("result & 0xFF", "result & 255"), ("result & 0xFF", "result"), ("if (enabled) {", "if (enabled) { x = 1;"),
         ("result = 0;\n", "result = 0;\n    result = 2;\n"), ("s32 result;", "s32 result; s32 result;"), ("0x10", "0x10 /* c */"), ("0x10", "010"),
         ("0x10", "99999999999999999999999999999999999999999999"), ("/* c */", "")]


def case(rng):
    r = rng.random()
    off = rng.choice(["0x10", "0x14", "0", "16"])
    if r < .25:
        src = DIRECT
        want = rng.choice(["$v0", "$v0", "$a0"])
        base = rng.choice(["$v1", "$v1", "$a1"])
        offs = f"{off}" if off != "0" else ""
        rows = [("r", f"lw $v0, {offs}({base})", f"lw $v1, {offs}({base})"), (" ", "jr $ra", "jr $ra"), ("|", "nop", f"move {want}, $v1")]
        if rng.random() < .1:
            rows[0] = ("r", f"lw $v0, 0x10({base})", f"lw $v1, 0x14({base})")
        if rng.random() < .1:
            rows[2] = (" ", "nop", rows[2][2])
        if rng.random() < .1:
            rows = rows[:-1]
        return src.replace("0x10", off), rows
    if r < .5:
        src = ALIAS
        a2 = rng.choice(["0xf4", "0xf4", "244"])
        reg = rng.choice(["$v0", "$v0", "$a0"])
        rows = [("r", f"lw {reg}, {a2}($s0)", f"lw $a0, {a2}($s0)"), ("r", f"beqz {reg}, done", "beqz $a0, done"),
                ("|", f"move $a0, {reg}", "nop"), (" ", "lw $v0, 0x5c($a0)", "lw $v0, 0x5c($a0)")]
        r2 = rng.random()
        if r2 < .1:
            rows[2] = ("|", "move $a1, $v0", "nop")
        elif r2 < .2:
            rows[3] = (" ", "lw $v0, 0x5c($a0)", "lw $v0, 0x5d($a0)")
        elif r2 < .3:
            rows[1] = ("r", "beqz $v0, done", "beqz $a0, other")
        elif r2 < .4:
            rows = rows[:-1]
        elif r2 < .5:
            rows[3] = (" ", "lw $v0, 0x20($a0)", "lw $v0, 0x20($a0)")
        return src, rows
    if r < .75:
        src = GETTER
        rows = [("r", "srl $v0, $v0, 3", "srl $v1, $v0, 3"), ("r", "andi $v1, $v0, 1", "andi $v1, $v1, 1")]
        r2 = rng.random()
        if r2 < .15:
            rows[1] = ("r", "andi $v1, $a0, 1", rows[1][2])
        elif r2 < .25:
            rows[0] = ("r", "srl $v0, $v0, 4", "srl $v1, $v0, 3")
        elif r2 < .3:
            rows = [(" ", rows[0][1], rows[0][2]), rows[1]]
        elif r2 < .4:
            rows = [rows[0], ("r", "andi $v1, $v0, 0x1", "andi $v1, $v1, 0x1")]
        elif r2 < .5:
            rows[0] = ("r", "srl $v0, $v0, 3", "srl $v1, $v1, 3")
        return src, rows
    src = WORD
    rows = [("r", "srl $a0, $v0, 8", "srl $v1, $v0, 8"), (" ", "andi $v0, $v0, 0x80", "andi $v0, $v0, 0x80"),
            (" ", "beqz $v0, .Lexit", "beqz $v0, .Lexit"), ("r", "andi $a0, $a0, 1", "andi $a0, $v1, 1")]
    r2 = rng.random()
    if r2 < .1:
        rows[1] = (" ", "andi $a1, $v0, 0x80", "andi $a1, $v0, 0x80")
    elif r2 < .2:
        rows[2] = (" ", "beqz $a1, .Lexit", "beqz $a1, .Lexit")
    elif r2 < .3:
        rows = [rows[0], rows[3]]
        rows[1] = ("r", rows[1][1], rows[1][2])
    elif r2 < .4:
        rows[3] = ("r", "andi $a0, $a0, 1", "andi $a0, $v0, 1")
    return src, rows


def variants(rng):
    if rng.random() < .04:
        return [common.c_text(rng, 12), "f", [("r", "nop", "nop")]]
    src, rows = case(rng)
    src = common.mutate(rng, src, EDITS, rounds=(0, 0, 1, 1, 2))
    return [src, "f" if rng.random() < .97 else "g", [list(r) for r in rows]]


FUNCTIONS = {"measured_temporary_repairs.variants": variants}
