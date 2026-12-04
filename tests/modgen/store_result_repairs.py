"""Generators for store_result_repairs.variants: `p->field = x + y - K;` member stores whose operands are dead signed int locals initialised before
(by assignment or declaration), with macros, nested scopes, loops, branches and the guards (volatile, shadows, address taken, wide literals)."""


def src(rng):
    ty = rng.choice(["s32", "s32", "int", "signed int", "u32", "unsigned int"])
    typedef = rng.choice(["typedef signed int s32;\n", "typedef signed int s32;\n", "typedef unsigned int s32;\n", "typedef int s32;\ntypedef long s32;\n", ""])
    header = rng.choice(["", "", "#define SLOT (*(char **)(tab + 8))\nextern char tab[];\n", "#define K 4\n", "#define int long\n"])
    if rng.random() < .65:  # the shape the family exists for
        ty, typedef, header = rng.choice([("s32", "typedef signed int s32;\n", ""), ("int", "", ""), ("s32", "typedef int s32;\n", "#define K 4\n")])
    names = rng.sample(["x", "y", "z", "w"], rng.randint(2, 3))
    decls = []
    for n in names:
        decls.append(f"    {ty} {n}" + (f" = {rng.randint(0, 9)}" if rng.random() < .3 else "") + ";\n")
    body = []
    for n in names:
        if rng.random() < .93:
            body.append(f"{n} = a + {rng.randint(1, 5)};")
    for _ in range(rng.randint(1, 3)):
        a, b = rng.choice(names), rng.choice(names)
        lit = rng.choice(["1", "5", "0x10", "7", "0x80000000", "010", "2147483647", "K", "SLOT"])
        expr = rng.choice([f"{a} + {b}", f"{a} - {b} + {lit}", f"({a} + {lit}) - {b}", f"{a} + {lit}", f"{a} + {b}", f"{a} - {b}", f"{a} - {b} + {lit}", f"{a} * {b} + 1", f"{a}++ + {b}", f"({ty}) {a} + {b}", f"{a} - {lit}"])
        store = rng.choice(["p->f", "p->f", "p.g", "q->h", "p->f", "*p", "arr[1]"]) + f" = {expr};"
        r = rng.random()
        if r < .2:
            body.append(f"if (a > {rng.randint(0, 3)}) {{\n        {store}\n    }}")
        elif r < .3:
            body.append(f"while (a--) {{\n        {store}\n    }}")
        else:
            body.append(store)
        if rng.random() < .1:
            body.append(rng.choice([f"use({rng.choice(names)});", f"take(&{rng.choice(names)});", f"{rng.choice(names)} = {rng.choice(names)};"]))
    if rng.random() < .1:
        body.insert(rng.randint(0, len(body)), rng.choice(["asm(\"\");", "volatile_marker();", "goto end;", "end:"]))
    text = typedef + header + f"void f(struct S *p, s32 a) {{\n" + "".join(decls) + "".join(f"    {b}\n" for b in body) + "}\n"
    if rng.random() < .05:
        text = text.replace("    " + ty, "    volatile " + ty, 1)
    return text


def args(rng):
    s = src(rng)
    return [s, rng.choice(["f"] * 24 + ["nope"]), rng.choice(["", "", "typedef signed int s32;\n", "#define K 4\n"])]


FUNCTIONS = {"store_result_repairs.variants": args}
