"""Generators for disjoint_local_merge_repairs (tests/module_diff.py): locals whose lives do not overlap, in loops and blocks."""

INTS = ["s32", "s32", "s32", "u32", "int", "unsigned int", "u8", "s16", "char", "long", "unsigned long", "long int", "unsigned  int", "float"]


def stmt(rng, names):
    a, b = rng.choice(names), rng.choice(names)
    return rng.choice([f"{a} = {rng.choice(['0', '1', 'arg0', 'arg0 + 1', b, f'{b} + 2'])};", f"{a} += {b};", f"g({a});", f"x = {a} + 1;", f"{a}++;",
                       f"{a} = {b} & {rng.choice(['mask', '0xFF'])};", f"{a} = tmp & {b};", f"{a} = {b} + tmp;", f"{a} = {b} | {a};", f"tmp = {a} & {b};",
                       f"{a} = tmp & mask;", f"if ({a} > 3) {{", "}"])


def args(rng):
    names = rng.sample(["a", "b", "c", "d", "i", "j", "temp", "extra", "flag", "start"], rng.randint(2, 5))
    types = {n: rng.choice(INTS) for n in names}
    if rng.random() < .5:
        t = rng.choice(INTS[:6])
        types = {n: t for n in names}
    L = ["void f(s32 arg0, s32 mask)", "{"]
    for n in names:
        if rng.random() < .93:
            L.append(f"    {types[n]} {n};")
    L.append("    s32 tmp;")
    depth = 0
    for _ in range(rng.randint(3, 14)):
        r = rng.random()
        if r < .12:
            L.append("    " + "  " * depth + rng.choice(["if (arg0) {", "if (mask) {", "switch (arg0) {", "{"]))
            depth += 1
            continue
        if r < .2 and depth:
            depth -= 1
            L.append("    " + "  " * depth + "}")
            continue
        if r < .3:
            L.append("    " + "  " * depth + "do")
            L.append("    " + "  " * depth + "{")
            for _ in range(rng.randint(1, 3)):
                L.append("    " + "  " * (depth + 1) + stmt(rng, names).replace("}", "x = 1;").replace("{", ";"))
            L.append("    " + "  " * depth + "} while (arg0 < 3);")
            continue
        s = stmt(rng, names)
        if s in ("}",) or s.endswith("{"):
            s = "x = 0;"
        L.append("    " + "  " * depth + s)
    for _ in range(depth):
        depth -= 1
        L.append("    " + "  " * depth + "}")
    L.append("}")
    return ["\n".join(L) + "\n", rng.choice(["f"] * 30 + ["nope"])]


FUNCTIONS = {"disjoint_local_merge_repairs.variants": args}
