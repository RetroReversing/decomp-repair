"""Generators for coincident_constant_local: separate local for coincident constant member stores."""
from . import common

NAMES = ["func_80001234", "init_glyphs", "fill"]


def source(rng, name):
    lines = [f"void {name}(Entry *g, s32 n) {{"]
    if rng.random() < 0.15:
        lines.append("    s32 wide_8;")
    n_stmts = rng.randint(4, 30)
    vals = ["8", "8", "0x10", "-4", "0X1a", "12"]
    if rng.random() < 0.04:
        vals.append(rng.choice(["0x1" + "0" * 34, "9" * 40, "9" * 4305]))
    for k in range(n_stmts):
        v = rng.choice(vals)
        mem = rng.choice(["y", "y", "x", "w", "h"])
        acc = rng.choice([f"g[{k}].{mem}", f"g->{mem}"])
        cmt = " // trail" if rng.random() < 0.1 else ""
        lines.append(f"    {acc} = {v};{cmt}")
        if rng.random() < 0.18:
            lines.append(rng.choice([
                "    if (n) { return; }",
                "    goto done;",
                "    case 1:",
                "    default:",
                "    lbl:",
                "    ns::keep();",
            ]))
    if rng.random() < 0.15:
        lines.append("    " + common.c_text(rng, 3).replace("\n", " "))
    lines.append("}")
    return "\n".join(lines) + "\n"


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.93 else "other"
    return [source(rng, fn), name]


FUNCTIONS = {"coincident_constant_local.variants": args}
