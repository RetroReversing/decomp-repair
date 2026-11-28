"""Generators for narrow_table_byte_offset (tests/module_diff.py): `*(&sym + (EXPR * K))` reads of narrow externs."""
from .wave3_m_common import func

SYMS = ["D_800B3022", "tbl", "gShorts"]


def variants(rng):
    lines, decls = [], []
    for _ in range(rng.randint(1, 3)):
        sym = rng.choice(SYMS)
        t = rng.choice(["u16", "s16", "u8", "s8", "char", "short", "s32", "u32", "float"])
        decls.append(rng.choice([f"extern {t} {sym};", f"extern const {t} {sym};", f"extern {t} {sym}[];", f"extern  {t}  {sym} ;"]))
        expr = rng.choice(["i & 0xFFFF", "(i & 0xFFFF)", "i", "(a + b)", "f(a) ", "(i"])
        op = rng.choice(["*", "<<", "*", "<<", "<<"])
        k = rng.choice(["4", "8", "2", "1", "12", "3", "6", "0", "16", "200", "007"]) if op == "*" else rng.choice(["2", "3", "1", "0", "4", "5"])
        sp = rng.choice([" ", "", "  "])
        inner = f"{expr}{sp}{op}{sp}{k}"
        e = f"*(&{sym} + ({inner}))"
        if rng.random() < .1:
            e = f"*(&{sym} + {inner})"
        if rng.random() < .1:
            e = f"*(&{sym} + ({inner}) + 1)"
        if rng.random() < .1:
            e = f"*(&{sym} + (({inner}) ) )"
        lines.append(f"    x = {e};")
    src = func(rng, "\n".join(lines))
    header = ""
    r = rng.random()
    if r < .4:
        src = "\n".join(decls) + "\n" + src
    elif r < .8:
        header = "\n".join(decls)
    args = [src, "func_80001234" if rng.random() < .95 else "nothere"]
    if rng.random() < .8:
        args.append(header)
    return args


FUNCTIONS = {"narrow_table_byte_offset.variants": variants}
