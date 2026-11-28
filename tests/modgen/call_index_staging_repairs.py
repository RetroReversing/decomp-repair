"""Generators for call_index_staging_repairs (tests/module_diff.py)."""
from . import common


def variants(rng):
    word = rng.choice(["s32", "s32", "u32", "int", "unsigned int", "M2C_UNK", "s32", "s32", "s16"])
    mult = rng.choice(["0xC", "0xc", "12", "0x10", "8", "0xC", "0x30", "16", "0xC", "4", "6", "012"])
    idx = rng.choice(["i", "(u8) i", "j", "(u8)k"])
    paren = rng.random() < .85
    prod = f"({idx} * {mult})" if paren else f"{idx} * {mult}"
    base = f"M2C_FIELD(arg0, {word} *, {rng.choice(['0', '0x4', '8'])})"
    s = rng.choice([f"{base} + {prod}", f"{prod} + {base}", f"{base} + {prod} + 1", f"{base}+{prod}"])
    extra = rng.choice(["M2C_FIELD(arg0, u8 *, 0x18) == i"] * 4 + ["k(i)", "i++", "0, 1", "q = 3", "sizeof(x)", "M2C_FIELD(arg1, s32 (**)(s32), 8)(1)", "i != 3", "x <= 2"])
    callee = rng.choice(["M2C_FIELD(arg0, s32 (**)(s32, s32), 4)", "cb", "cb", "M2C_FIELD(arg0, s32 (**)(s32, s32), 4)", "x = cb", "if (c) cb", "g.h"])
    args = rng.choice([[s, extra], [extra, s], [s], [extra, s, "0"]])
    stmt = f"{callee}({', '.join(args)});"
    lines = ["u8 i;", "u8 j;", ""]
    if rng.random() < .15:
        lines.append(rng.choice(["s32 temp_index;", "int temp_base2;"]))
    body = rng.choice([f"for (i = 0; i < 4; i++) {{\n        {stmt}\n    }}", stmt, f"{stmt}\n    {stmt}"])
    if rng.random() < .1:
        body = common.c_text(rng, 2) + body
    sep = rng.choice(["\n    ", "\n    ", "\n\t"])
    return [f"void f(void *arg0) {{{sep}" + sep.join(lines) + sep + body + "\n}\n", "f" if rng.random() < .95 else "h"]


FUNCTIONS = {"call_index_staging_repairs.variants": variants}
