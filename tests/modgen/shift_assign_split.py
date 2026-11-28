"""Generators for shift_assign_split (tests/module_diff.py): split `X = E << K;` into `X = E; X <<= K;`."""
from . import common

NAMES = ["func_80001234", "unpack", "decode"]
TYPES = ["s32", "u32", "int", "unsigned int", "signed short", "u16", "s8", "u8", "s32 *", "f32"]
EXPRS = [
    "y",
    "(a + b)",
    "((a + b) & 0xff)",
    "(a) + (b)",
    "a + b",
    "(a + b",
    "(a++)",
    "(x + 1)",
    "/* c */ (a + b) /* d */",
]


def variants(rng):
    fn = rng.choice(NAMES)
    if rng.random() < 0.04:
        return [common.c_text(rng, 10), fn]
    ty = rng.choice(TYPES)
    dest = rng.choice(["total", "x", "val"])
    init = rng.choice([";", " = 0;"])
    decls = [f"    {ty} {dest}{init}", "    s32 y, a, b, c;"]
    stmts = []
    n_sites = rng.randint(1, 10) if rng.random() < 0.2 else rng.randint(1, 4)
    for k in range(n_sites):
        d_cur = dest if rng.random() < 0.85 else "undecl"
        expr = rng.choice(EXPRS).replace("x", d_cur)
        cnt = rng.choice(["16", "0x10", "2", "0X4"])
        indent = rng.choice(["    ", "\t", "  "])
        stmt = f"{d_cur} = {expr} << {cnt};"
        if k == 0 and rng.random() < 0.2:
            stmts.append(f"    if (c) {{ {stmt} }}")
        elif k == 1 and rng.random() < 0.2:
            stmts.append(f"    a = 1; {stmt}")
        else:
            stmts.append(f"{indent}{stmt}")
    if rng.random() < 0.12:
        stmts.append(rng.choice(["    volatile s32 v;", "    asm(\"nop\");", "    __asm__(\"nop\");"]))
    def_name = fn if rng.random() < 0.94 else "other_fn"
    src = f"void {def_name}(void) {{\n" + "\n".join(decls + stmts) + "\n}\n"
    return [src, fn]


def closed_args(rng):
    return [rng.choice(["x", "()", "(a)", "(a + (b * c))", "(a) + (b)", "(a + b", "a + b)", "", "123", "func_80001234"])]


FUNCTIONS = {"shift_assign_split.variants": variants, "shift_assign_split._closed": closed_args}
