"""Generators for arm_pointer_split_repairs (tests/module_diff.py)."""
from . import common


def arm(rng, p, v, n):
    lines = [f"        {p} = {rng.choice(['a', 'b', 'base + 4'])};"]
    if rng.random() < .9:
        lines.append(f"        {v} = {rng.choice(['1.0f', 'x * 2', 'g(' + str(n) + ')'])};")
    if rng.random() < .15:
        lines.append(f"        {v} = {v} + 1;")
    if rng.random() < .1:
        lines.insert(1, "        if (q) { %s = 3; }" % v)
    return "\n".join(lines)


def variants(rng):
    p = rng.choice(["p", "ptr"])
    v = rng.choice(["v", "val"])
    ty = rng.choice(["f32 *", "s32 *", "struct S *", "u8 *", "f32 **", "struct S volatile *"])
    decl = [f"    {ty}{p};" if rng.random() < .95 else f"    {ty}other;", f"    f32 {v};"]
    cond = rng.choice(["c", "x > 0", "(a == b)"])
    store = rng.choice([f"*(f32 *)((char *){p} + 0x14) = {v};", f"{p}->x = {v};", f"*{p} = {v};", f"{v} = {p};"])
    after = rng.choice(["", "", "", f"    r = {v};\n", f"    r = *{p};\n"])
    els = rng.choice(["else", "else", "else", ""]) if rng.random() < .9 else "else"
    body = "\n".join(decl) + f"\n    if ({cond}) {{\n{arm(rng, p, v, 1)}\n    }} {els} {{\n{arm(rng, p, v, 2)}\n    }}\n    {store}\n{after}"
    if rng.random() < .1:
        body += common.c_text(rng, 5)
    name = "func_80001234" if rng.random() < .95 else "missing"
    head = rng.choice(["void %s(void) {", "void %s(s32 arg0)\n{"]) % "func_80001234"
    return [head + "\n" + body + "}\n", name]


FUNCTIONS = {"arm_pointer_split_repairs.variants": variants}
