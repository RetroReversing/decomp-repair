"""Generators for loop_address_inline_repairs (tests/module_diff.py): m2c's `var_a0 = var_s0 + 0x24;` before a do loop and again after the base is advanced."""
NAME = "func_80001234"


def variants(rng):
    p, a = rng.choice([("var_s0", "var_a0"), ("p", "q"), ("node", "addr")])
    k = rng.choice(["0x24", "36", "0X10", "8"])
    ind = rng.choice(["    ", "\t", "  "])
    k2 = k if rng.random() < .9 else "0x28"
    b2 = p if rng.random() < .95 else "other"
    first = rng.choice([f"{ind}{a} = {p} + {k};\n", f"{ind}{a} = {p} + {k};\n", f"{ind}{p} = arg0;\n{ind}{a} = {p} + {k};\n", f"{ind}foo();\n{ind}{a} = {p} + {k};\n"])
    use = rng.choice([f"f({a}, 1)", f"f({a}, {a})", f"f({a})", f"x->{a}", "g()"])
    advance = f"{ind}{ind}{p} = *{p};\n{ind}{ind}{a} = {b2} + {k2};\n"
    if rng.random() < .1:
        advance = f"{ind}{ind}{a} = {b2} + {k2};\n"
    do = rng.choice(["do {", "do{", "while (1) {"])
    decl = "".join(f"{ind}void *{v};\n" for v in (p, a))
    if rng.random() < .1:
        decl = decl.replace(f"void *{a};", f"s32 {a}, y;")
    if rng.random() < .1:
        decl += f"{ind}void *{a};\n"
    body = f"{decl}{first}{ind}{do}\n{ind}{ind}if ({use}) {{ bar(); }}\n{advance}{ind}}} while ({p} != NULL);\n"
    if rng.random() < .08:
        body = body.replace("do {", "/* x */ do {")
    two = ""
    if rng.random() < .25:
        two = body.replace(p, "m").replace(a, "n")
        body = body + two
    return [f"void {NAME}(void *arg0) {{\n{body}}}\n" if rng.random() > .03 else f"void {NAME}(void *arg0)\n{body}", NAME if rng.random() > .03 else "zzz"]


FUNCTIONS = {"loop_address_inline_repairs.variants": variants}
