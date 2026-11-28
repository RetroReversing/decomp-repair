"""Generators for folded_zero_flag (tests/module_diff.py): `(0 & 0x10)` tests in nested statements, switch arms and else chains."""
from . import common


def stmt(rng, depth=0):
    pre = "    " * (depth + 1)
    k = rng.random()
    if depth < 2 and k < .25:
        return f"{pre}if (G == {rng.randint(1, 300)}) {{\n{stmt(rng, depth + 1)}\n{pre}}}"
    if depth < 2 and k < .35:
        return f"{pre}if (a) {{\n{stmt(rng, depth + 1)}\n{pre}}} else {{\n{stmt(rng, depth + 1)}\n{pre}}}"
    if k < .6:
        return f"{pre}if (G >= 0x186 || (0 & {rng.choice(['0x10', '16', '0X8', '0', '0x1f'])})) {{ f(2); }}"
    if k < .7:
        return f"{pre}x = (0 & 0x4) + y;"
    if k < .8 and depth < 2:
        arms = "\n".join(f"{pre}case {i}:\n{pre}    g({i});\n{stmt(rng, depth + 1)}\n{pre}    break;" for i in range(rng.randint(1, 3)))
        return f"{pre}switch (s) {{\n{arms}\n{pre}default: {stmt(rng, depth + 2).strip()}\n{pre}}}"
    if k < .88:
        return f"{pre}g({rng.randint(0, 9)});"
    return rng.choice([f"{pre}h(\"(0 & 0x10)\");", f"{pre}// (0 & 0x10)", f"{pre}if (0 & 0x10)", f"{pre}else if ((0 & 0x2)) f();", common.c_text(rng, 3)])


def cases(rng):
    lines = ["void f(void) {"]
    for _ in range(rng.choice([0, 1, 2, 3])):
        lines.append(rng.choice(["    s32 a;", "    s32 *p, q;", "    f32 d[2];", "    u8 buf[4];", "    return;"]))
    for _ in range(rng.randint(1, 4)):
        lines.append(stmt(rng))
    lines.append("}")
    src = "\n".join(lines)
    if rng.random() < .03:
        src = src.replace("f(2)", "zero_flag = 1")
    return [src, "f" if rng.random() < .96 else "k"]


FUNCTIONS = {"folded_zero_flag.variants": cases}
