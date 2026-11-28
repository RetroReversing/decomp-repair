"""Generators for assigned_bit_test_stage: stage assigned single-bit tests into a local."""
from . import common

NAMES = ["func_80001000", "unpack_buttons", "f"]
CASTS = ["", "(s32) ", "(u32) ", "(s8) ", "(unsigned int) ", "(signed char) "]
BITS = ["0x200", "4", "0x10u", "0x8000U", "2", "1", "0", "6", "010", "0x10000000000000000", "١٦", "٠١٠"]


def source(rng, name):
    lines = [f"void {name}(u32 x, s32 *arr, struct S *p) {{"]
    if rng.random() < 0.08:
        lines.append("    int bitTest;")
    if rng.random() < 0.08:
        lines.append(rng.choice(['    asm("nop");', "    volatile s32 v;"]))
    n_sites = rng.randint(1, 12)
    for k in range(n_sites):
        dest = rng.choice([f"v{k}", f"arr[{k}]", "p->flag", "s.field"])
        bit = rng.choice(BITS)
        if rng.random() < 0.03:
            bit = "1" + "0" * 4305
        cast = rng.choice(CASTS)
        word = rng.choice(["x", "(x >> 1)", "x++", "(x = 1)", "foo(x)", "(*fp)(x)", "(x"])
        if rng.random() < 0.55:
            expr = f"{cast}(({word} & {bit}) != 0{rng.choice(['', 'u', 'U'])})" if cast else f"({word} & {bit}) != 0{rng.choice(['', 'u', 'U'])}"
        else:
            inner = f"(u32) ({word} & {bit}) > 0U"
            expr = f"{cast}({inner})" if cast else inner
        if rng.random() < 0.2:
            lines.append(f"    if (1) {{ {dest} = {expr}; }}")
        else:
            lines.append(f"    {dest} = {expr};")
    if rng.random() < 0.12:
        lines.append("    " + common.c_text(rng, 3).replace("\n", " "))
    lines.append("}")
    return "\n".join(lines) + "\n"


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.92 else "other"
    return [source(rng, fn), name]


FUNCTIONS = {"assigned_bit_test_stage.variants": args}
