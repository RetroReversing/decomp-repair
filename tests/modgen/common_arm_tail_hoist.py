"""Generators for common_arm_tail_hoist (tests/module_diff.py): `if (C) { ...; T; } else { T; }` and exhaustive if / else-if / else
chains whose every leaf ends with the same statement."""


def tail_pair(rng):
    t = rng.choice(["mode = 0;"] * 5 + ["n++;", "x = f(1);", "k[2] = 3;"])
    t2 = t if rng.random() < .85 else rng.choice(["mode = 1;", "mode  =  0;", "mode=0;"])
    then_pre = rng.choice(["word[2] = 1;\n    "] * 4 + ["", "{ y = 1; }\n    ", "if (q) z = 1;\n    "])
    else_pre = rng.choice([""] * 6 + ["h();\n    "])
    lead = rng.choice(["  if (a)\n  {\n    f();\n  }\n  else\n    "] * 3 + ["  ", "  while (a) ", "  if (b) ", "  else ", "  x = 1;\n  "])
    cond = rng.choice(["!(flags & 8)", "c", "c && d"])
    end_semi = ";" if rng.random() < .95 else ""
    return (f"void step(void)\n{{\n{lead}if ({cond})\n  {{\n    {then_pre}{t}\n  }}\n  else\n  {{\n    {else_pre}{t2}{end_semi.replace(';', '')}\n  }}\n  g();\n}}\n")


def chain(rng):
    t = rng.choice(["n++;"] * 5 + ["m = 1;"])
    leaves = []
    for k in range(3):
        leaf = rng.choice([f"y[{k}] = n;\n            {t}", f"y[{k}] = 0;\n            {t}", t, f"y[{k}] = 0;\n            {t.replace('n', 'p')}", f"{{ int q = 1; }}\n            {t}"])
        leaves.append(leaf)
    nested = rng.choice([True, True, False])
    inner = (f"            if (n == 0) {{\n                {leaves[0]}\n            }} else if (n == a) {{\n                {leaves[1]}\n            }} else {{\n                {leaves[2]}\n            }}\n")
    if rng.random() < .15:
        inner = inner.replace(" else {\n                " + leaves[2], "", 1) if False else inner.replace("} else {", "} else if (z) {", 1)
    outer_then = rng.choice(["            x = 1;\n            n++;\n", "            n++;\n"])
    if nested:
        body = f"        if (n > 5) {{\n{outer_then}        }} else {{\n{inner}        }}\n"
    else:
        body = inner
    decl = rng.choice(["    s32 i;\n"] * 5 + ["    s32 i;\n    s32 q;\n", "    s32 i;\n    s32 n;\n"])
    shape = rng.choice(["    do {\n{b}        i += 2;\n    }} while (n < a);\n", "    while (n < a) {{\n{b}    }}\n", "{b}"])
    shape = shape.replace("{b}", body).replace("}}", "}")
    return f"void fill(s32 a)\n{{\n{decl}{shape}}}\n"


def args(rng):
    src = rng.choice([tail_pair, chain, tail_pair, chain, lambda r: tail_pair(r) + chain(r)])(rng)
    if rng.random() < .1:
        src = src.replace("g();", "")
    if rng.random() < .4:
        src = src.rstrip("\n")
    name = {"void step": "step", "void fill": "fill"}
    nm = "step" if "void step" in src else "fill"
    return [src, rng.choice([nm] * 25 + ["z"])]


FUNCTIONS = {"common_arm_tail_hoist.variants": args}
