"""Generators for call_into_each_arm (tests/module_diff.py): the test's spawner shape with random arms."""
from . import common


def arm(rng, ind, var_pool):
    lines = []
    for v in rng.sample(var_pool, rng.randint(0, 2)):
        lines.append(f"{ind}{v} {rng.choice(['=', '=', '+=', '|='])} {rng.choice(['t', '0', 'id & 0xFFFF', 'row(k)'])};")
    if rng.random() < .15:
        lines.append(ind + rng.choice(["return obj;", "goto out;", "break;", "continue;", "return;"]))
    if rng.random() < .1:
        lines.append(f"{ind}if (x) {{ y = 1; }}")
    return "\n".join(lines) + ("\n" if lines else "")


def variants(rng):
    pool = ["a1", "a3", "t"]
    args = rng.choice(["obj, a1, 1, a3", "obj, id, 1, 2", "a1", "obj, t", "x == a1", "obj"])
    callee = rng.choice(["start", "start", "if", "while", "sizeof", "h"])
    ind = "  "
    chain = rng.choice(["ifelse"] * 6 + ["elseif", "plain_if", "switch"])
    a = arm(rng, ind * 2, pool)
    b = arm(rng, ind * 2, pool)
    if chain == "ifelse":
        text = f"{ind}if (gBorder != 0) {{\n{a}{ind}}} else {{\n{b}{ind}}}\n"
    elif chain == "elseif":
        c = arm(rng, ind * 2, pool)
        text = f"{ind}if (g != 0) {{\n{a}{ind}}} else if (h) {{\n{b}{ind}}} else {{\n{c}{ind}}}\n"
    elif chain == "plain_if":
        text = f"{ind}if (g != 0) {{\n{a}{ind}}}\n"
    else:
        text = f"{ind}switch (gMode) {{\n{ind}  default:\n{b}{ind}}}\n"
    if rng.random() < .1:
        text = text.replace("} else {", "} else { z = 1;", 1)
    if rng.random() < .08:
        text = text.rstrip("\n") + " x = 1;\n"
    semi = rng.choice([";"] * 12 + ["; /* c */", ";  ", ""])
    call = f"{ind}{callee}({args}){semi}\n"
    extra = rng.choice(["", "", f"{ind}finish(obj, 0x159);\n", f"{ind}if (q) {{\n{ind}  w(1);\n{ind}}}\n"])
    pre = "  setup(obj);\n" if rng.random() < .8 else ""
    src = "void *spawn(s16 id, void *obj) {\n  s32 a1;\n  s32 t;\n  u8 a3;\n  s32 k;\n" + pre + text + call + extra + "  return obj;\n}\n"
    if rng.random() < .05:
        src = src.replace("{", "{ // c", 2)
    if rng.random() < .08:
        src += "\n" + common.c_text(rng, 5)
    return [src, rng.choice(["spawn"] * 9 + ["zz"])]


FUNCTIONS = {"call_into_each_arm.variants": variants}
