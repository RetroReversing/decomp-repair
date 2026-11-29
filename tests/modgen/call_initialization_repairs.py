"""Generators for call_initialization_repairs: a constant local reset before calls that never mention it."""


def stmt(rng, depth, names):
    v = lambda: rng.choice(names)
    r = rng.random()
    if depth > 2:
        r *= .4
    if r < .3:
        return f"{rng.choice(['foo', 'foo', 'bar'])}({rng.choice(['x, 1', '2, 3', '0', 'g(1), 4', '(a + 1), b'])});"
    if r < .4:
        return f"{v()} = {rng.choice(['0', '5', '0x10', '7u', 'x'])};"
    if r < .47:
        return f"use({v()});"
    if r < .5:
        return "return;"
    if r < .53:
        return f"y = foo({rng.choice(['1', '2'])});"
    body = lambda: "{\n" + "".join("        " + stmt(rng, depth + 1, names) + "\n" for _ in range(rng.randint(1, 3))) + "    }"
    if r < .7:
        return f"if (a) {body()}" + (f" else {body()}" if rng.random() < .6 else "")
    if r < .8:
        return f"while (b) {body()}"
    if r < .88:
        return "switch (a) {\n    case 0:\n        foo(1, 2);\n        break;\n    default:\n        foo(3, 4);\n        break;\n    }"
    return f"for (x = 0; x < a; x++) {body()}"


def function(rng):
    names = rng.sample(["p", "q", "r", "s_0"], rng.randint(1, 3))
    decl = "".join(f"    s32 {n};\n" for n in names) + "    s32 x;\n    s32 y;\n"
    lines = []
    for _ in range(rng.randint(3, 9)):
        lines.append(stmt(rng, 0, names))
    # make sure resets and calls exist
    lines.insert(rng.randint(0, len(lines)), f"{rng.choice(names)} = {rng.choice(['0', '0', '5'])};")
    lines.insert(rng.randint(0, len(lines)), "foo(x, 1);")
    body = "".join("    " + l + "\n" for l in lines)
    src = f"void func(s32 a, s32 b) {{\n{decl}{body}}}\n"
    r = rng.random()
    if r < .04:
        src = src.replace("s32 p;", "volatile s32 p;", 1)
    elif r < .07:
        src = src.replace("foo(", "foo(&", 1)
    elif r < .09:
        src = src.replace("    s32 x;", "    asm(\"nop\");\n    s32 x;", 1)
    return src


def args_(rng):
    return [function(rng), rng.choice(["func"] * 20 + ["nope"])]


FUNCTIONS = {"call_initialization_repairs.variants": args_}
