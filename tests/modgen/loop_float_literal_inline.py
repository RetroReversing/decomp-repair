"""Generators for loop_float_literal_inline: a float local set once before a goto loop or a real loop and read inside it."""
import random


def src(rng):
    lit = rng.choice(["10000.0f", "0.5f", "1.", ".25", "2.0e3f", "3", "1e5", "7.0"])
    kind = rng.choice(["goto"] * 4 + ["while", "for", "do", "scope"])
    read = rng.choice(["total += p[0] / temp;", "total += temp;", "total += p[1] * temp;"])
    spoil = rng.choice([""] * 12 + ["temp = 2.0f;", "use(&temp);", "temp++;", "if (total > 1.0f) { break; }", "total = total & temp;", "x = &temp;", "f(&temp, 1 && & temp);"])
    body = f"        {read}\n        {read.replace('total +=', 'total -=')}\n" + (f"        {spoil}\n" if spoil else "") + "        p += 4;\n        i += 1;\n"
    if kind == "goto":
        loop = f"loop_5:\n    if (i < n) {{\n{body}        goto loop_5;\n    }}\n"
        if rng.random() < .15:
            loop = loop.replace("    }\n", "    } else {\n        x = 1;\n    }\n", 1)
        if rng.random() < .15:
            loop = loop.replace("goto loop_5;", "goto loop_5; goto loop_5;")
    elif kind == "while":
        loop = f"    while (i < n) {{\n{body}    }}\n"
    elif kind == "for":
        loop = f"    for (; i < n; ) {{\n{body}    }}\n"
    elif kind == "do":
        loop = f"    do {{\n{body}    }} while (i < n);\n"
    else:
        loop = f"    do {{\n{body}    }} while (0);\n"
    pre = rng.choice(["    temp = {};\n"] * 8 + ["    temp = {};\n", "    temp = {} ;\n", "    temp = x + 1;\n", "    temp = -{};\n"]).format(lit)
    extra = rng.choice([""] * 6 + ["    g(temp);\n", "    total = temp;\n"])
    tdecl = rng.choice(["f32 temp;"] * 8 + ["f32 temp;", "double temp;", "float temp;", "f32 temp = 1.0f;", "s32 temp;"])
    s = f"s32 f(f32 *p, u32 n) {{\n    {tdecl}\n    f32 total;\n    u32 i;\n    f32 x;\n\n    total = 0.0f;\n    i = 0;\n{pre}{extra}{loop}    return (s32) total;\n}}\n"
    if rng.random() < .05:
        s = s.replace("i = 0;", "i = 0;\n#if 1", 1)
    return s


def args(rng):
    return [src(rng), rng.choice(["f"] * 9 + ["h"])]


FUNCTIONS = {"loop_float_literal_inline.variants": args}
