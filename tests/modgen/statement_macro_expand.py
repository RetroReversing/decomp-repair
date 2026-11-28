"""Generators for statement_macro_expand: function-like `#define`s above a function that calls them, with nesting, arity mismatches and unusual definitions."""
NAME = "func_80001234"
DEFS = [
    "#define STEP(a, b) q = p + a; b++",
    "#define TRI(a, b, c) (((a) << 8) | ((b) << 4) | (c))",
    "#define NEXT() ++p",
    "#define TWICE(x) STEP(x, x)",
    "#define STR(x) #x",
    "#define PASTE(a, b) a ## b",
    "#define VAR(a, ...) f(a, __VA_ARGS__)",
    "#define LONG(a) \\\n    q = a; \\\n    p++",
    "#define BAD(1x) 3",
    "#define SELF(a) SELF(a)",
    "#define CYCLE_A(a) CYCLE_B(a)",
    "#define CYCLE_B(a) CYCLE_A(a)",
    "#define OBJ 3",
    "#define DUP(a, a) a",
    "#define WRAP(x) ((x) + 1)",
]
CALLS = ["STEP(1, i);", "STEP(g(1, 2), v[i]);", "x = TRI(1, 2, 3);", "NEXT();", "TWICE(k);", "STR(a);", "PASTE(a, b);", "VAR(1, 2);", "LONG(5);", "SELF(1);",
         "CYCLE_A(1);", "OBJ;", "DUP(1, 2);", "STEP(1);", "x = WRAP(WRAP(y));", "x = foo.STEP(1, 2);", "NEXT(3);", "x = WRAP((a, b));"]


def args(rng):
    defs = [d for d in DEFS if rng.random() < .3]
    if rng.random() < .8 and not defs:
        defs = [rng.choice(DEFS[:4] + DEFS[7:8] + DEFS[-1:])]
    if "#define TWICE" in "".join(defs) and rng.random() < .7:
        defs.append(DEFS[0])
    if rng.random() < .1:
        defs.append(rng.choice(DEFS[:3]).replace("p + a", "p + 9"))
    body = "".join(f"    {rng.choice(CALLS)}\n" for _ in range(rng.randint(1, 4)))
    pre = "int g(int a, int b);\n" if rng.random() < .3 else ""
    src = "\n".join(defs) + "\n" + pre + f"void {NAME}(void) {{\n    int i;\n{body}}}\n"
    if rng.random() < .1:
        src += "#define STEP(a, b) late\n"
    return [src, rng.choice([NAME] * 15 + ["zz"])]


FUNCTIONS = {"statement_macro_expand.variants": args}
