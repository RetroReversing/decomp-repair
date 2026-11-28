"""Generators for align_up_steps: round-up to variable power of two written in steps."""
from . import common

NAMES = ["func_80001000", "bump_alloc", "f"]


def source(rng, name):
    lines = [f"u32 {name}(s32 D, s32 align) {{"]
    n_sites = rng.randint(1, 7)
    for k in range(n_sites):
        var = "align" if rng.random() < 0.08 else f"low{k}"
        if rng.random() < 0.5:
            lines.append(f"    u32 {var};")
        else:
            lines.append(f"    s32 {var};")
        base_expr = rng.choice(["D", var, "p->size", "g()", "a++", "D ? 1 : 2"])
        one = rng.choice(["1", "1U", "1u"])
        inner = rng.choice([
            f"{base_expr} - {one} + (1 << align)",
            f"(1 << align) - {one} + {base_expr}",
            f"{base_expr} + ((1 << align) - {one})",
            f"{base_expr} + ((1 << align) - 1U)",
        ])
        cast1 = "(u32) " if rng.random() < 0.7 else ""
        cast2 = "(u32) " if rng.random() < 0.3 else ""
        expr = f"{cast2}({cast1}({inner}) >> align) << align"
        if rng.random() < 0.2:
            lines.append(f"    if (D) {var} = {expr};")
        else:
            lines.append(f"    {var} = {expr};")
    lines.append("    return low0;")
    if rng.random() < 0.12:
        lines.append("    " + common.c_text(rng, 2).replace("\n", " "))
    lines.append("}")
    return "\n".join(lines) + "\n"


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.92 else "other"
    return [source(rng, fn), name]


FUNCTIONS = {"align_up_steps.variants": args}
