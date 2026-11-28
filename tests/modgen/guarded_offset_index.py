"""Generators for guarded_offset_index (tests/module_diff.py): m2c guarded counter loops `i = 0; if (n > 0) { off = 0; do { ... } while (i < n); }`
with the offset steps and counter bumps placed in different ways, plural loops, counters read after their loop, and spoilers."""
import random
from .wave3_m_common import func

STRIDES = ["0x18", "8", "4", "0x10", "12", "0", "1"]
BODIES = ["x = {off} + base;", "y = base + {off};", "foo({off});", "p[{off}] = 1;", "x = ({off}) * 2;", "{off} = 3;", "q = &{off};", "z = {off}++;", "w = {off} + {i};",
          "break;", "goto done;", "v += {off};", "x = base;", "{off} += 2;"]


def one(rng, k):
    i = rng.choice(["i", "j", "cnt"]) if k == 0 else rng.choice(["i2", "j", "k", "i"])
    off = rng.choice(["off", "offset", "temp_a1"]) if rng.random() < .85 else None
    n = rng.choice(["n", "len", "arg1", "(n)", "n - 1", "count + 1", "(n - 1)"])
    guard = rng.choice([f"{n} > 0", f"({n} > 0)", f"{n}>0", f"({n}) > 0", f"{i} < {n}", f"{n} >= 1", "n > 0", f"({n}) > 0 "])
    stride = rng.choice(STRIDES)
    lines = []
    for _ in range(rng.randint(1, 3)):
        lines.append("        " + rng.choice(BODIES).format(off=off or "x", i=i))
    step = f"        {off} += {stride};" if off else ""
    bump = f"        {i} += 1;"
    steps = [bump] + ([step] if step else [])
    if rng.random() < .25:
        steps = steps[::-1]
    if rng.random() < .15:
        steps.append(bump) if rng.random() < .5 else steps.append(step or bump)
    pos = rng.randint(0, len(lines))
    lines[pos:pos] = steps
    if rng.random() < .1:
        lines.append(f"        use({i});")
    init = f"            {off} = 0;\n" if off and rng.random() < .93 else ""
    brace = rng.choice(["{", " {"])
    text = f"    {i} = 0;\n    if ({guard}){brace}\n{init}        do {{\n" + "\n".join(lines) + f"\n        }} while ({i} < {n});\n    }}\n"
    decl = "".join(f"    s32 {v};\n" for v in ([i] + ([off] if off else [])) if rng.random() < .9)
    return decl, text, i


def variants(rng):
    decls, text = "", ""
    n = rng.choice([1, 1, 2, 3])
    for k in range(n):
        d, t, i = one(rng, k)
        decls += d
        text += t
        if rng.random() < .15:
            text += f"    r = {i};\n"
        if rng.random() < .3:
            text += rng.choice(["    foo();\n", "    r = 1;\n", "    for (a = 0; a < 3; a++) {\n        b++;\n    }\n"])
    if rng.random() < .2:
        decls += "    s32 i;\n"
    body = decls + text + rng.choice(["", "    return 0;\n"])
    name = "func_80001234" if rng.random() < .96 else "nothere"
    return [func(rng, body.rstrip("\n"), name="func_80001234"), name] + ([rng.choice(["mips", "arm"]), ""] if rng.random() < .3 else [])


FUNCTIONS = {"guarded_offset_index.variants": variants}
