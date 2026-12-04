"""Generators for measured_indexed_allocations (tests/module_diff.py): the m2c loop over count and pointer arrays and its measured rows."""
from . import common

SOURCE = '''void build(void) {
    u16 count;
    u32 index;
    void *allocated;
    void *base;
    void *cursor;
    base = (char *)&state + 128;
    clear(base, 0, 124);
    index = 0;
    parse(&first, &second);
    cursor = base;
    rows: {
        count = M2C_FIELD(base, u16 *, 62);
        if (count != 0) {
            allocated = allocate(1, count * 708);
            M2C_FIELD(cursor, void **, 84) = allocated;
            clear(allocated, 0, M2C_FIELD(base, u16 *, 62) * 708);
        }
        cursor += 4;
        index += 1;
        base += 2;
    }
    if (index < 10U) goto rows;
    parse(&first, &third);
    M2C_FIELD(&state, s32 *, 32) = 0;
    reset();
}'''
EDITS = [("index < 10U", "index < 65U"), ("cursor += 4;", "touch(); cursor += 4;"), ("base += 2;", "base += 4;"), ("build", "other"), ("void build(void)", "void build(int a)"),
         ("state", "base"), ("rows", "count"), ("708", "70000"), ("708", "0x2c4"), ("10U", "0xA"), ("62", "0x3e"), ("reset();", "reset(); /* x */"),
         ("clear", "parse"), ("allocate", "alloc2"), ("third", "second"), ("128", "0x80"), ("u16 count;", "u16 count; // c"), ("index", "i"), ("allocated", "p")]
T = ['lhu $v0, 62($s0)', 'beql $v0, $zero, 172', 'addiu $s1, $s1, 4', 'jal allocate', 'sw $v0, 84($s1)', 'jal clear', 'sltiu $v0, $s2, 10']
C = ['lhu $v0, 62($s0)', 'beqz $v0, 164']


def variants(rng):
    src = common.mutate(rng, SOURCE, EDITS, rounds=(0, 0, 0, 0, 1, 1, 2))
    t, c = list(T), list(C)
    for _ in range(rng.choice([0, 0, 0, 0, 1, 2])):
        k = rng.randrange(len(t))
        t[k] = rng.choice([t[k].replace("62", "0x3e"), t[k].replace("10", "11"), t[k].replace("allocate", "alloc2"), "nop", t[k].replace("$s1", "$s2")])
    if rng.random() < .1:
        c[1] = "beql $v0, $zero, 164"
    if rng.random() < .05:
        t, c = c, t
    rows = [("r", t[i] if i < len(t) else "", c[i] if i < len(c) else "") for i in range(max(len(t), len(c)))]
    if rng.random() < .1:
        rows = [(" ", x, x) for x in t]
    header = rng.choice([""] * 8 + ["#define index other", "#define reset 1", "#define foo index"])
    return [src, rng.choice(["build"] * 9 + ["missing"]), header, rows]


FUNCTIONS = {"measured_indexed_allocations.variants": variants}
