"""Generators for stepped_constant_row_giv (tests/module_diff.py): the module's own docstring and test shapes (a stepped local in
the arms of an if/else inside a do/while, a single step in a for loop, a switch body, a for header that starts and steps several
locals) with random single mutations that make each rule decline or take its other branch."""
import random


def menu(rng):
    y, i, n = rng.choice([("y", "i", "n"), ("yy", "k", "cnt")])
    step = rng.choice(["0xE", "14", "8u", "0x10"])
    init = rng.choice(["0x37", "55", "16"])
    fence = rng.random() < .4
    arm = (lambda t: f"do {{ {y} += {step}; }} while (0);") if fence else (lambda t: f"{y} += {step};")
    initial = f"do {{ {y} = {init}; }} while (0);" if rng.random() < .3 else f"{y} = {init};"
    decl_t = rng.choice(["s32"] * 8 + ["int", "u32", "unsigned int", "float", "s8"])
    far = "    foo();\n" if rng.random() < .3 else ""
    return (f"void draw(void *arg0)\n{{\n    {decl_t} {y};\n    s32 {i};\n    s32 {n};\n    {n} = D_start + 9;\n    {i} = D_start;\n{far}"
            f"    if ({i} < {n}) {{\n        {initial}\n        do {{\n            text(0x28, {y});\n            if (flags[{i}] == 0) {{\n"
            f"                text(0x41, {y});\n                {arm(1)}\n            }} else {{\n                text(0x42, {y});\n"
            f"                {arm(2)}\n            }}\n            {i} += 1;\n        }} while ({i} < {n});\n    }}\n}}\n"), "draw"


def for_loop(rng):
    step = rng.choice(["8", "0x8", "010", "4u"])
    init = rng.choice(["16", "0x10", "0"])
    start = rng.choice(["i = 0", "i = 1", ""])
    pre = f"    i = 0;\n" if not start and rng.random() < .6 else ""
    two = rng.random() < .25
    body = f"        put(i, x);\n        x += {step};\n" + ("        put2(i, z);\n        z += 3;\n" if two else "")
    return (f"void f(void)\n{{\n    s32 x;\n    s32 i;\n" + ("    s32 z;\n    z = 5;\n" if two else "") + f"    x = {init};\n{pre}"
            f"    for ({start}; i < 4; i++) {{\n{body}    }}\n}}\n"), "f"


def switch(rng):
    step = rng.choice(["10", "0xA"])
    brk = rng.choice(["break;"] * 6 + ["continue;", "return;"])
    return (f"void menu(s32 sel)\n{{\n    s32 i;\n    s32 y;\n    i = 0;\n    y = 0x50;\n    for (; i < 3; i++) {{\n        put(0xA0, y);\n"
            f"        switch (i) {{\n        case 0:\n            if (sel == i) {{\n                bar(0);\n            }}\n"
            f"            for (sel = 0; sel < 5; sel++) {{\n                put(sel, y);\n            }}\n            {brk}\n"
            f"        default:\n            bar(2);\n            break;\n        }}\n        y += {step};\n    }}\n}}\n"), "menu"


def header(rng):
    a = rng.choice(["x", "xx"])
    s1, s2 = rng.choice([("10", "20"), ("0xA", "20u")])
    base = rng.choice(["0xA0", "160", "0"])
    two = rng.random() < .6
    loop = lambda: f"    for (j = 0, k = 0, {a} = {base}; j < 5; k += {s2}, j++, {a} += {s1}) {{\n        put(j, {a}, k);\n    }}\n"
    extra = ""
    if rng.random() < .15:
        extra = f"    use({a});\n"
    return (f"void bars(void)\n{{\n    s32 j;\n    s32 k;\n    s32 {a};\n{loop()}" + (loop() if two else "") + extra + "}\n"), "bars"


def counter0(rng):
    step = rng.choice(["20", "0x14"])
    lead = "" if rng.random() < .5 else "        w = i * 4 + 2;\n"
    return (f"void g(void)\n{{\n    s32 y;\n    s32 w;\n    s32 i;\n    y = 0x50;\n    for (i = 0; i < 5; i++) {{\n{lead}"
            f"        put(i, y);\n        y += {step};\n    }}\n}}\n"), "g"


MUT = [("y += ", "y -= "), ("do {", "while (1) {"), ("s32 ", "u32 "), ("text(0x41, y);", "take(&y);"), ("text(0x41, y);", "text(0x41, y);\n if (y > 99) break;"),
       ("text(0x42, y);", "goto done;"), ("i += 1;", "i += 2;"), ("}\n}\n", "}\n    text(0, y);\n}\n"), ("put(i, x);", "put(i, x); x = 3;"),
       ("{", "{{"), ("0x14", "0x15"), ("j++", "j += 2"), ("(i < 3", "(i < n"), (" else ", " else if (a) {} else "), ("y += 10", "y += 11"),
       ("i = 0;", "i = 0; i++;"), ("static ", ""), ("do {", "do {\n lbl:"), ("break;", "break; continue;")]


def variants(rng):
    src, name = rng.choice([menu, menu, for_loop, switch, header, counter0])(rng)
    for _ in range(rng.choice([0, 0, 0, 1, 1, 2])):
        old, new = rng.choice(MUT)
        src = src.replace(old, new, 1)
    if rng.random() < .04:
        name = "nope"
    return [src, name]


FUNCTIONS = {"stepped_constant_row_giv.variants": variants}
