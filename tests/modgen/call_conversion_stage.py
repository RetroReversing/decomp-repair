"""Generators for call_conversion_stage (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func


def variants(rng):
    ind = rng.choice(["    ", "\t", "  "])
    ptr = rng.choice(["s", "row", "q"])
    conv = [
        "(u16) (u32) cx", "(s16) (s32) cy", "(u8) (int) z", "(u16)(u32)cx", "( u16 ) ( unsigned int ) w", "(u16) (u32 ) k",
        "(s8) (unsigned) v", "(u16) (u32) " + ptr, "(u32) cx", "plain", "(u16) f(x)", "(s16) (s32)", " (u16) (u32) cx",
    ]
    args = [rng.choice(conv) for _ in range(rng.randint(1, 3))]
    pos = rng.randint(0, len(args))
    args.insert(pos, rng.choice([ptr, ptr, ptr, "other"]))
    sep = rng.choice([", ", ",", " , "])
    call = f"{ind}{rng.choice(['', 'r = ', 'x=', ''])}{rng.choice(['make', 'make', 'if', 'sizeof'])}({sep.join(args)});"
    expr = rng.choice(["TABLE[i]", "&tab[i * 4]", "base + 8", "g(i)", "a"])
    prev = f"{ind}{ptr} = {expr};"
    lines = []
    if rng.random() < .9:
        lines.append(f"{ind}s32 {ptr};")
    if rng.random() < .3:
        lines.append(f"{ind}z = 1;")
    lines.append(prev)
    if rng.random() < .15:
        lines.append(rng.choice(["", "  ", "x = 2;"]))
    lines.append(call)
    if rng.random() < .1:
        lines.append(common.c_text(rng, 5))
    name = "func_80001234" if rng.random() < .95 else "missing"
    body = "\n".join(lines)
    if rng.random() < .03:
        body += "\n staged_arg0 = 1;"
    return [func(rng, body), name]


FUNCTIONS = {"call_conversion_stage.variants": variants}
