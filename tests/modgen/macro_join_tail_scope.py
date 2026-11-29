"""Generators for macro_join_tail_scope (tests/module_diff.py): braced statement macros with a conditional, used as statements."""

MACROS = [
    "#define LOAD(a, b) { MIN(a, b); CALC(a); store(a); }",
    "#define LOADB(a) { if ((a) > 0) { x = 1; } set(a); done(a); }",
    "#define PAIR(a, b) { first(a); second(b); }",
    "#define CALC(a) { (a) ? one(a) : two(a); }",
    "#define WIDE(a, b) { setup(a); (a) = (b) > 1 ? 2 : 3; \\\n   tail1(a); tail2(b); }",
    "#define MIN(a, b) ((a) < (b) ? (a) : (b))",
]


def args(rng):
    macros = rng.sample(MACROS, rng.randint(1, 3))
    names = [m.split()[1].split("(")[0] for m in macros]
    body = []
    for _ in range(rng.randint(1, 5)):
        n = rng.choice(names)
        use = f"{n}(p, q);" if rng.random() < .85 else f"x = {n}(p, q);"
        body.append("  " + use)
        if rng.random() < .3:
            body.append("  q = q + 1;")
    blocks = []
    r = rng.random()
    if r < .35:
        blocks = ["  if (c) {"] + ["  " + l for l in body[:2]] + ["  } else {"] + ["  " + l for l in body[2:]] + ["  }"]
    elif r < .5:
        blocks = ["  if (c) {", "  if (d) {"] + ["  " + l for l in body] + ["  }", "  } else if (e) {", "    foo();", "  }"]
    elif r < .6:
        blocks = ["  while (c) {"] + ["  " + l for l in body] + ["  }"]
    else:
        blocks = body
    src = "\n".join(macros) + "\ns32 fn(s32 p, s32 q) {\n  s32 x;\n" + "\n".join(blocks) + "\n  return x;\n}\n"
    header = ""
    if rng.random() < .3:
        header = rng.choice(["#define MIN(a, b) ((a) < (b) ? (a) : (b))\n", "#define CALC(a) { if (a) { z(); } }\n", ""])
    if rng.random() < .05:
        src = src.replace("fn(", "other(")
    return [src, rng.choice(["fn"] * 20 + ["nope"]), header]


FUNCTIONS = {"macro_join_tail_scope.variants": args}
