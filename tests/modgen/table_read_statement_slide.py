"""Generators for table_read_statement_slide (tests/module_diff.py): runs of stores, some reading an extern table, with and without struct casts."""
from . import common

HEADER = "typedef struct Rec { s32 timer; s32 size; s32 count; u16 type; u8 bytes[4]; } Rec;\n"


def table_stmt(rng, record, tab, scalar):
    idx = rng.choice(["n", "i + 1", "M2C_FIELD(p, u16 *, 0x6A)", "x", "0", "k[1]"]) if not record else rng.choice(["((Rec *) p)->type", "n", "i"])
    read = f"(&{tab})[{idx}]" if scalar else f"{tab}[{idx}]"
    value = rng.choice([f"(u32) ({read} * 0x1800) >> 0xC", f"{read}", f"{read} + 1", f"(u32) ({read} << 0xC) >> 0xC", f"{read}[2]"])
    if record:
        return f"((Rec *) p)->{rng.choice(['size', 'count', 'timer'])} = {value};"
    return rng.choice([f"M2C_FIELD(p, s32 *, {rng.choice(['0x3C', '0x40', '0x44'])}) = {value};", f"x = {value};", f"y = {value};"])


def plain_stmt(rng, record, tab):
    if record:
        return rng.choice(["((Rec *) p)->timer = 0;", "((Rec *) p)->count = n;", "((Rec *) p)->size = 4;", "((Rec *) p)->type = 1;", "((Rec *) p)->bytes[1] = 2;"])
    k = rng.random()
    if k < .55:
        return f"M2C_FIELD(p, s32 *, {rng.choice(['0x38', '0x34', '0x1C', '0x3C', '0x40'])}) = {rng.choice(['n', '0x200', '(n + 1) * 0xB', '0'])};"
    if k < .7:
        return rng.choice(["x = 1;", "y = x + 2;", "z = n;", "x += 3;", "y = z;"])
    if k < .78:
        return rng.choice(["g();", "x = h(y);", "f(x);"])
    if k < .84:
        return rng.choice([f"{tab}[1] = 2;", f"{tab}[n]++;", f"x = (s32) &{tab}[1];", f"{tab}[0] += 1;"])
    if k < .9:
        return rng.choice(["q->field = 2;", "*r = 3;", "x = rec[1];"])
    return rng.choice(["x = y;", "y = x;", "a = a;"])


def args(rng):
    record = rng.random() < .4
    scalar = rng.random() < .25
    tab = rng.choice(["sizes", "gTable", "D_80001000"])
    kind = rng.choice(["u32", "s32", "u16", "const u8", "f32"])
    if rng.random() < .06:
        kind = "volatile " + kind
    decl = f"extern {kind} {tab};" if scalar else f"extern {kind} {tab}[{rng.choice(['', '4', '0x10'])}];"
    stmts = []
    for _ in range(rng.randint(2, 6)):
        stmts.append(table_stmt(rng, record, tab, scalar) if rng.random() < .35 else plain_stmt(rng, record, tab))
    sep = rng.choice(["\n", "\n", "\n    if (n) {\n    }\n"])
    body = "\n".join("    " + s for s in stmts[:3])
    if len(stmts) > 3:
        body += sep + "\n".join("    " + s for s in stmts[3:])
    params = "void *p, s32 n" if record else "u8 *p, s32 n, s32 i"
    locals_ = "    s32 x;\n    s32 y;\n    s32 z;\n"
    src = decl + "\n" + f"void f({params}) {{\n{locals_}{body}\n}}\n"
    header = ""
    if record:
        src = HEADER + src if rng.random() < .3 else src
        header = HEADER if rng.random() < .85 else ""
    name = "f" if rng.random() < .95 else "other"
    if rng.random() < .1:
        header = decl if rng.random() < .5 else header
    return [src, name, header]


FUNCTIONS = {"table_read_statement_slide.variants": args}
