"""Generators for measured_field_base_lifetimes: the module's test source and rows, mutated to reach each rejection."""
HEADER = 'typedef signed char s8; typedef unsigned char u8; typedef unsigned short u16;'
SOURCE = '''#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
extern void *current;
void f(void) {
    u8 mode;
    void *entry;
    void *record;
    mode = M2C_FIELD(current, u8 *, 4);
    entry = M2C_FIELD(record, void **, 8);
    if (mode == 0) {
        M2C_FIELD(current, u8 *, 10) = (u8) M2C_FIELD(entry, u8 *, 2);
        first(M2C_FIELD(entry, u8 *, 2), M2C_FIELD(current, u8 *, 10), current);
        M2C_FIELD(current, u8 *, 20) = (u8) M2C_FIELD(record, u16 *, 6);
        second(record, current);
    }
}
'''
ROWS = [
    ('r', 'lui $a2, %hi(current)', 'lui $a2, %hi(current)'),
    (' ', 'lw $a2, %lo(current)($a2)', 'lw $a2, %lo(current)($a2)'),
    (' ', 'sb $v0, 10($a2)', 'sb $v0, 10($a2)'),
    ('r', 'lui $v0, %hi(current)', 'lui $a2, %hi(current)'),
    ('r', 'lw $v0, %lo(current)($v0)', 'lw $a2, %lo(current)($a2)'),
    (' ', 'jal first', 'jal first'),
    (' ', 'lhu $v0, 6($a0)', 'lhu $v0, 6($a0)'),
    ('o', 'jal second', 'sb $v0, 20($a1)'),
    ('o', 'sb $v0, 20($a1)', 'lui $a1, %hi(current)'),
]


def args(rng):
    s, header, rows = SOURCE, HEADER, [list(r) for r in ROWS]
    m = rng.random()
    if m < .06:
        s = s.replace("entry = M2C_FIELD", "entry = evil(), M2C_FIELD")
    elif m < .12:
        s = s.replace("void f(void)", "void f(void *current)")
    elif m < .18:
        header = header.replace("unsigned short", "volatile short")
    elif m < .24:
        header += "\n#define current alternate"
    elif m < .3:
        s = s.replace("(mode == 0)", "(mode == 1)")
    elif m < .36:
        s = s.replace("second(record, current)", "second(record, other)")
    elif m < .42:
        s = s.replace("    if (mode == 0) {", "    mode = 3;\n    if (mode == 0) {")
    elif m < .48:
        s = s.replace("first(M2C_FIELD(entry, u8 *, 2)", "first(x++, M2C_FIELD(entry, u8 *, 2)")
    elif m < .52:
        s = s.replace("u8 mode;", "u8 mode; /* c */")
    elif m < .56:
        s = s.replace("extern void *current;", "")
    elif m < .6:
        s = s.replace("10", "0x0A").replace(", 10", ", 0xA")
    if rng.random() < .3:
        rows = [r for r in rows if rng.random() < .85]
    if rng.random() < .15:
        rows[rng.randrange(len(rows))][1 + rng.randrange(2)] = rng.choice(["", "sb $v0, 10($a2)", "jal first", "lw $a2, %lo(current)($a2)"])
    if rng.random() < .1:
        rows = []
    if rng.random() < .1:
        s = s.replace("current", "gCur")
    return [s, rng.choice(["f"] * 19 + ["x"]), header, [tuple(r) for r in rows]]


FUNCTIONS = {"measured_field_base_lifetimes.variants": args}
