"""Generators for branch_pointer_repairs (tests/module_diff.py): void functions whose pointer locals are assigned and read
in the arms of if/else statements, switches whose cases end in break before a void suffix, and statement macros."""

MACROS = ["#define SET(a, b) a = b;\n", "#define BUMP(a) a += 1;\n", "#define TWO(a, b) a = b; b = a;\n", "#define BAD(a) if (a) { a = 0; }\n",
          "#define Q(a) a = \"s\";\n", "#define ONE() g();\n"]
TYPES = ["u16", "u16", "s32", "u8"]


def arm(rng, ptr, depth=0):
    uses = [f"{ptr} = &D_{rng.randint(1, 3)};", f"{ptr} = D_{rng.randint(1, 3)};"]
    body = [rng.choice(uses)]
    for _ in range(rng.randint(0, 2)):
        body.append(rng.choice([f"x = *{ptr};", f"*{ptr} = x;", f"use(*{ptr});", "x = 1;", f"{ptr}->v = x;", "SET(x, 2);"]))
    return " ".join(body)


def ifelse(rng, ptr, pad):
    cond = rng.choice(["c", "x & 1", "a == 3"])
    if rng.random() < .2:
        return f"{pad}if ({cond}) {{\n{pad}    {arm(rng, ptr)}\n{pad}}}"
    s = f"{pad}if ({cond}) {{\n{pad}    {arm(rng, ptr)}\n{pad}}} else {{\n{pad}    {arm(rng, ptr)}\n{pad}}}"
    if rng.random() < .15:
        s = s.replace("} else {", f"}} else if (x > 2) {{\n{pad}    {arm(rng, ptr)}\n{pad}}} else {{", 1)
    return s


def args(rng):
    macros = "".join(rng.sample(MACROS, rng.randint(0, 2))) if rng.random() < .5 else ""
    ptrs = ["p", "q", "r"][:rng.randint(1, 3)]
    decls = []
    for p in ptrs:
        decls.append(f"    {rng.choice(TYPES)} *{p};")
    decls += ["    s32 x;", "    s32 y;", f"    {rng.choice(TYPES)} v;", f"    {rng.choice(TYPES)} w;"]
    rng.shuffle(decls) if rng.random() < .3 else None
    body = []
    mode = rng.random()
    if mode < .45:
        # switch with leaf arms and a suffix
        body.append("    x = 0;")
        cases = []
        for k in range(rng.randint(1, 4)):
            ptr = rng.choice(ptrs)
            term = rng.choice(["break;"] * 14 + ["return;", "x = 2;"])
            cases.append(f"    case {k}:\n{ifelse(rng, ptr, '        ')}\n        {term}")
        d = rng.choice([f"    default:\n{ifelse(rng, rng.choice(ptrs), '        ')}\n        break;"] * 3 + ["    default:\n        return;"] * 3 + ["    default:\n        break;", ""])
        if d:
            cases.append(d)
        body.append("    switch (a) {\n" + "\n".join(cases) + "\n    }")
        for _ in range(rng.randint(0, 4)):
            body.append("    " + rng.choice([f"*{rng.choice(ptrs)} = x;", "g(x);", "y = x + 1;", f"{rng.choice(ptrs)}->v = 2;", "x = 1;", "g(y);", "x = 1;", "return;" if rng.random() < .1 else "y = 2;", "if (y) {" if rng.random() < .1 else "y = 3;"]))
        if body[-1].endswith("{"):
            body.append("    }")
    elif mode < .9:
        body.append("    x = 0;")
        for ptr in rng.sample(ptrs, len(ptrs)):
            for _ in range(rng.randint(1, 3)):
                body.append(ifelse(rng, ptr, "    "))
            if rng.random() < .5:
                body.append(f"    use({ptr});")
        if rng.random() < .3:
            body.append("    SET(y, x);")
    else:
        body.append(rng.choice(["    for (x = 0; x < 3; x++) {", "    while (x) {", "    goto L;", "    asm(\"nop\");"]) + ("\n    }" if rng.random() < .5 else ""))
        body.append(ifelse(rng, ptrs[0], "    "))
    if "SET" in "".join(body) and "#define SET" not in macros:
        macros = "#define SET(a, b) a = b;\n" + macros
    src = macros + f"void f(s32 a, s32 c) {{\n" + "\n".join(decls) + "\n\n" + "\n".join(body) + "\n}\n"
    header = rng.choice(["", "", "#define SET(a, b) a = b;\n", "#define TWO(a, b) a = b; b = a;\\\n   \n"])
    return [src, rng.choice(["f"] * 19 + ["nope"]), header]


def two(rng):
    return args(rng)[:2]


FUNCTIONS = {
    "branch_pointer_repairs.variants": args,
    "branch_pointer_repairs.localize": args,
    "branch_pointer_repairs.expand_statements": args,
    "branch_pointer_repairs.distribute": two,
}
