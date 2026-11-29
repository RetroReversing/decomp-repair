"""Generators for constant_in_local (tests/module_diff.py): multiplies by float and integer literals, loop bounds against literals,
float literal call arguments, middle addends, with and without the target's assembly."""
from . import common

FL = ["7000.0f", "180.0f", "2.5f", "0.5", ".25f", "1.0f", "0.0f", "3.f", "7000.0F"]
INTS = ["400", "7", "5", "0x266", "409", "8", "3", "2", "100", "0X1F", "007"]


def lit(rng):
    return rng.choice(FL if rng.random() < .4 else INTS[:-1] if rng.random() < .99 else INTS)


def statement(rng):
    k = rng.random()
    a, b = lit(rng), lit(rng)
    if k < .2:
        return f"g = x * {a};"
    if k < .3:
        return f"g = {a} * x + y * {a};"
    if k < .38:
        return f"y = (s32)((s64) f(x) * {a}) >> 15;"
    if k < .5:
        return f"z = {rng.choice(['f', 'sinf', 'sizeof', 'if'])}(180.0f, z, {rng.choice(FL)});"
    if k < .6:
        return f"z = foo({rng.choice(FL)}, k);"
    if k < .72:
        return f"y = x * {a} + {b} + (r >> 6);"
    if k < .78:
        return f"y = x + {a} - {b} + {a} - w;"
    if k < .82:
        return f"g *= {a};"
    if k < .86:
        return f"if (x == {a}) {{ y = 1; }}"
    if k < .9:
        return f"return x * {a};"
    return common.c_text(rng, 4) if rng.random() < .5 else rng.choice(["x = y;", "i++;", "x = y == 3;", "/* x = y * 7; */"])


def loop(rng):
    n = lit(rng) if rng.random() < .3 else rng.choice(["5", "5", "10", "0x10", "1", "0"])
    kind = rng.choice(["for", "while", "do", "for2"])
    body = "\n".join("        " + statement(rng) for _ in range(rng.randint(0, 3)))
    test = rng.choice([f"i < {n}", f"i <= {n}", f"{n} > i", f"{n} >= i", f"i != {n}", f"i < n"])
    if kind == "for":
        return f"    for (i = 0; {test}; i++) {{\n{body}\n    }}"
    if kind == "for2":
        return f"    for (; {test};) {{\n{body}\n    }}"
    if kind == "while":
        return f"    while ({test}) {{\n{body}\n    }}"
    return f"    do {{\n{body}\n    }} while ({test});"


def asm_text(rng):
    return rng.choice(["", "", "", "mul.s $f0, $f1, $f2", "mult $a0, $a1", "slt $t0, $a0, $t1", "sltu $t0, $a0, $t1\nslti $t2, $a0, 5",
                       "SLTIU $t0, $a0, 0x5\nslt $v0, $v1, $a0", "addiu $a0, $a0, 1", "slt $t0, $a0, $t1\nmul.s $f4, $f2, $f6"])


def source(rng, name):
    body = []
    for _ in range(rng.randint(1, 5)):
        r = rng.random()
        ind = rng.choice(["    ", "    ", "    ", "\t"])
        if r < .55:
            body.append(ind + statement(rng))
        elif r < .8:
            body.append(loop(rng))
        elif r < .9:
            body.append("    if (x > 3) {\n        " + statement(rng) + "\n        " + statement(rng) + "\n    }")
        elif r < .95:
            body.append(rng.choice(["    if (x) y = x * 7;", "    } else {", "    else\n    " + statement(rng), "    volatile int vv;", "#if 1\n    x = 1;\n#endif"]) if rng.random() < .3 else "    " + statement(rng))
        else:
            body.append("    " + rng.choice(["k_7p0 = 1;", "n_5 = 1;", "int add_0x266;", "k_400 = 4;"]))
    decl = "    s32 i;\n    s32 x;\n    s32 y;\n    s32 z;\n    f32 g;\n" if rng.random() < .95 else ""
    return f"s32 {name}(s32 w, s32 n) {{\n{decl}" + "\n".join(body) + "\n    return y;\n}\n"


def args(rng):
    name = rng.choice(["f", "func_8001"])
    return [source(rng, name), name if rng.random() < .95 else "nope", asm_text(rng)]


FUNCTIONS = {"constant_in_local.variants": args}
