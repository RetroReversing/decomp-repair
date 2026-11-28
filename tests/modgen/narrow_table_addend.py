"""Generators for narrow_table_addend (tests/module_diff.py): functions with `*(u16 *)(p + K) += tbl[i * 2];` statements,
tables declared signed (or not) in the header or the file, with calls, volatile and ++ spoilers."""
from . import common

TABLES = ["tbl", "D_80100000", "sTable", "deltas"]
SIGNED = ["s16", "short", "signed short", "s8", "signed char"]
OTHER = ["u16", "s32", "u8", "f32"]
LHS = ["*(u16 *)(p + 0x1BC)", "*(s16 *)(q + 8)", "(*(u8 *)(p + 3))", "*(unsigned short *)(a + i)", "*(s8 *)p", "*(u32 *)(p + 4)",
       "*(u16 *)p", "*(short *)(p + 0x20)"]


def statement(rng, tables):
    t = rng.choice(tables)
    idx = rng.choice(["i * 2", "i", "arg0 + 1", "j++", "f(i)", "i << 1", "0"])
    return f"    {rng.choice(LHS)} {rng.choice('+++-|&^')}= {t}[{idx}];"


def variants(rng):
    tables = rng.sample(TABLES, rng.randint(1, 3))
    decl = []
    for t in tables:
        kind = rng.choice(SIGNED + SIGNED + OTHER)
        decl.append(f"{rng.choice(['extern ', 'extern ', ''])}{kind} {t}[{rng.choice(['', '8', '0x20'])}];")
    where = rng.random()
    header = "\n".join(decl) if where < .5 else ""
    src_decl = "\n".join(decl) + "\n" if where >= .5 else ""
    body = []
    for _ in range(rng.randint(0, 4)):
        body.append(statement(rng, tables))
        if rng.random() < .4:
            body.append(rng.choice(["    x = y + 1;", "    g(i);", "    p = q;", "    // c", "    /* *(u16 *)p += tbl[1]; */"]))
    if rng.random() < .1:
        body.insert(0, "    volatile s32 v;")
    if rng.random() < .08:
        body.append("    asm(\"nop\");")
    src = src_decl + "void func_80001000(u8 *p, u8 *q, int i, int j) {\n    int k;\n" + "\n".join(body) + "\n}\n"
    if rng.random() < .05:
        src += common.c_text(rng, 5)
    return [src, rng.choice(["func_80001000"] * 12 + ["missing"]), header]


def widen(rng):
    a = variants(rng)
    return a + [rng.choice([None, 0, 1, 2, 3])]


FUNCTIONS = {"narrow_table_addend.variants": variants, "narrow_table_addend.widen": widen}
