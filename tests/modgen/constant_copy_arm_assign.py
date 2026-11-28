"""Generators for constant_copy_arm_assign: two locals holding one literal, `if (c) { a = b; }`, declarations or statement initialisers."""

NUMS = ["0", "0", "0", "1", "0x10", "0X1fL", "5u", "007", "0"]


def args(rng):
    name = rng.choice(["f"] * 12 + ["g"])
    indent = rng.choice(["    ", "    ", "\t", ""])
    a, b = rng.choice([("x", "y"), ("a", "b"), ("p", "q")])
    n1 = rng.choice(NUMS)
    n2 = n1 if rng.random() < .8 else rng.choice(NUMS)
    ty = rng.choice(["s32", "int", "u8", "unsigned int", "long", "float"])
    lines = []
    k = rng.random()
    if k < .3:
        lines += [f"{ty} {a} = {n1};", f"{ty} {b} = {n2};"]
    elif k < .55:
        lines += [f"{ty} {a};", f"{ty} {b};", f"{a} = {n1};", f"{b} = {n2};"]
    elif k < .75:
        lines += [f"{ty} {a} = {n1};", f"{ty} {b};", f"{b} = {n2};"]
    else:
        lines += [f"{ty} {a}, {b};", f"{a} = {n1}; {b} = {n2};"]
    if rng.random() < .15:
        lines.append(f"{a} = {b};")
    if rng.random() < .15:
        lines.append(f"use({b});")
    if rng.random() < .1:
        lines.append(f"{a} = {rng.choice(['z', n2, b])};")
    if rng.random() < .1:
        lines.append(f"foo(&{b});")
    cond = rng.choice(["tv", "*p == 1", "a > 2 && b"])
    copy = rng.choice([f"{a} = {b};", f"{a} = {b};", f"{b} = {a};", f"{a} = {a};", f"{a} = 1;", f"{a} = {b}; z = 1;"])
    els = rng.choice(["", "", "", " else { z = 2; }"])
    lines.append(f"if ({cond}) {{ {copy} }}{els}")
    if rng.random() < .3:
        lines.append(f"if (t2) {{ {rng.choice([a, b])} = {rng.choice([a, b])}; }}")
    if rng.random() < .15:
        lines.insert(0, "volatile int v;")
    body = "\n".join(indent + l for l in lines)
    return [f"void {name}(int tv) {{\n{body}\n    done();\n}}\n", name if rng.random() < .95 else "h"]


FUNCTIONS = {"constant_copy_arm_assign.variants": args}
