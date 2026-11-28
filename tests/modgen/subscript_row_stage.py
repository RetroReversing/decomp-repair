"""Generators for subscript_row_stage (tests/module_diff.py): table subscripts `T[id * 0x110 + sel->col]` in calls and assignments."""
from . import common

ATOMS = ["id", "sel->col", "obj.idx", "a[2]", "i", "p->q->r", "x", "n"]
CONSTS = ["0x110", "272", "0X20", "12"]


def site(rng):
    a, b = rng.choice(ATOMS), rng.choice(ATOMS)
    k = rng.choice(CONSTS)
    prod = f"{a} * {k}" if rng.random() < .6 else f"{k} * {a}"
    if rng.random() < .1:
        prod = rng.choice([f"f(x) * {k}", f"{a} * {b}", f"{a} + {k}"])
    return f"{rng.choice(['T', 'tab', 'D_80001000'])}[{prod} + {b}]"


def cases(rng):
    lines = ["void f(void) {", "    s32 id;"]
    for _ in range(rng.randint(0, 5)):
        s = site(rng)
        lines.append(rng.choice([f"    g({s});", f"    x = {s};", f"    h({s}, {site(rng)});", f"    {s} = 1; y = {site(rng)};", f"    if ({s}) {{ g({s}); }}",
                                 f"    // {s}", f"    printf(\"{s}\");", f"    case 1: g({s});"]))
        if rng.random() < .15:
            lines.append(rng.choice(["    row_term = 0;", "    asm(\"nop\");", common.c_text(rng, 4), "    ++i;"]))
    lines.append("}")
    src = "\n".join(lines)
    return [src, "f" if rng.random() < .95 else "h"]


FUNCTIONS = {"subscript_row_stage.variants": cases}
