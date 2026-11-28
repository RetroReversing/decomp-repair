"""Generators for arm_constants_to_head (tests/module_diff.py): if/else arms that call something, then assign integer literals to locals."""

NAMES = ["x", "y", "d", "m", "t"]


def arm(rng, ind):
    lines = []
    for _ in range(rng.randint(0, 2)):
        lines.append(f"{ind}{rng.choice(['t = spawn(a);', 'init(m);', 'spawn(b);', 'y = 1;', 'if (c) { z = 1; }', 'while (c) { c--; }', 'sizeof(x);'])}")
    used = set()
    for _ in range(rng.randint(0, 4)):
        n = rng.choice(NAMES + ["q"])
        used.add(n)
        lines.append(f"{ind}{n} = {rng.choice(['0x18', '-3', '- 5', '12u', '7', 'b', '0x24L'])};")
    if rng.random() < .15:
        lines.append(f"{ind}foo(&{rng.choice(NAMES)});")
    if rng.random() < .1:
        lines.append(f"{ind}{rng.choice(NAMES)} = {rng.choice(NAMES)} + 1;")
    return "\n".join(lines) + ("\n" if lines else "")


def args(rng):
    ind = "    "
    kind = rng.choice(["ifelse"] * 5 + ["elseif", "plain", "nested", "bad"])
    a, b = arm(rng, ind * 2), arm(rng, ind * 2)
    if kind == "ifelse":
        body = f"{ind}if (border) {{\n{a}{ind}}} else {{\n{b}{ind}}}\n"
    elif kind == "elseif":
        body = f"{ind}if (border) {{\n{a}{ind}}} else if (c) {{\n{b}{ind}}} else {{\n{arm(rng, ind * 2)}{ind}}}\n"
    elif kind == "plain":
        body = f"{ind}if (border) {{\n{a}{ind}}}\n"
    elif kind == "nested":
        body = f"{ind}if (border) {{\n{ind}    if (c) {{\n{a}{ind}    }}\n{ind}}} else {{\n{b}{ind}}}\n"
    else:
        body = f"{ind}while (border) {{\n{a}{ind}}}\n{ind}{{\n{b}{ind}}}\n"
    decls = "".join(f"    {rng.choice(['s32', 'int', 'u8 *'])} {n};\n" for n in NAMES if rng.random() < .85)
    pre = rng.choice(["", "    x = 4;\n", "    foo(y);\n"])
    src = f"void f(int a, int b, int c) {{\n{decls}{pre}{body}    use(x, y, d);\n}}\n"
    return [src, rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"arm_constants_to_head.variants": args}
