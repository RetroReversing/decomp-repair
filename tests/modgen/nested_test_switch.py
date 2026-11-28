"""Generators for nested_test_switch: `if (X != K0) { P if (X != K1) { } else { S1 } } else { S0 }` and its `==` spelling."""
NAME = "func_80001234"


def _stmt(rng, ind):
    return rng.choice([f"{ind}r = f(1);", f"{ind}break;", f"{ind}continue;", f"{ind}g(x);", f"{ind}r++;",
                       f"{ind}while (x) {{\n{ind}    break;\n{ind}}}", f"{ind}switch (r) {{\n{ind}case 1:\n{ind}    break;\n{ind}}}",
                       f"{ind}for (;;) {{\n{ind}    continue;\n{ind}}}"])


def variants(rng):
    k0 = rng.choice(["0", "1", "2", "0x10"])
    k1 = rng.choice(["5", "6", "3", "0x11", "7"] if rng.random() < .9 else ["0", "1", "2", "0x10"])
    prefix = rng.choice(["", "", "        r = 0;\n", "        r = 0;\n        t = 1;\n", "        g = 3;\n", "        if (t) {\n        }\n",
                         "        return;\n"][: rng.choice([4, 6, 7])])
    s1 = "\n".join(_stmt(rng, "            ") for _ in range(rng.randint(1, 2)) if rng.random() < .9 or True)
    s0 = "\n".join(_stmt(rng, "        ") for _ in range(rng.randint(1, 2)))
    if rng.random() < .6:
        s1 = s1.replace("break;", "g(2);").replace("continue;", "g(3);")
        s0 = s0.replace("break;", "g(4);").replace("continue;", "g(5);")
    eq = rng.random() < .35
    inner = (f"        if (g == {k1}) {{\n{s1}\n        }}\n" if eq
             else f"        if (g {rng.choice(['!='] * 12 + ['<'])} {k1}) {{\n{'' if rng.random() < .93 else '            y = 1;'}\n        }} else {{\n{s1}\n        }}\n")
    if eq and rng.random() < .1:
        inner += "        else { z = 1; }\n"
    middle = prefix + inner
    if rng.random() < .1:
        middle += "        h();\n"
    body = f"    if (g != {k0}) {{\n{middle}    }} else {{\n{s0}\n    }}\n"
    wrap = rng.choice(["{b}", "{b}", "    while (x) {{\n{b}    }}\n"])
    src = f"void {NAME}(s32 g) {{\n    s32 r;\n" + wrap.format(b=body) + "}\n"
    if rng.random() < .05:
        src = src.replace("} else {", "}")
    return [src, NAME if rng.random() < .97 else "zz"]


FUNCTIONS = {"nested_test_switch.variants": variants}
