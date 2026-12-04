"""Generators for guard_retest_join.variants: m2c's two entries into one join, the `||` with its retest, and the empty counter loop."""
from . import common

CONDS = ["timer > 300", "!(a <= b)", "x < y", "n == 0", "a && b", "f(1) >= 2", "timer", "!(timer < 4)"]
BODIES = ["    use(found);", "    use(found);\n    found->x = 1;", "    if (k) {\n        g();\n    }", "    h();\n    skip:\n    h();", "    {\n    h();"]
LOOPS = ["    i = 0;\n    i++;\n    while (i < 100) {\n        i++;\n    }", "    i = 0;\n    i++;\nspin:\n    if (i < n) {\n        i++;\n        goto spin;\n    }",
         "    i = 0;\n    i += 1;\n    while (i < n) {\n        i += 1;\n    }"]


def m2c_form(rng):
    ptr = rng.choice(["found", "p"])
    ret = rng.choice(["    return;", "    return 0;", ""])
    entry = rng.choice([f"if ({ptr}) {{", f"if ({ptr} != NULL) {{", f"if ({ptr} != 0) {{"])
    end = rng.choice(["end", None])
    leave = f"    goto {end};" if end else "    return;"
    tail = f"{end}:\n{ret}\n}}\n" if end else "}\n"
    if end is None:
        tail = "}\n"
    decl = rng.choice([f"    u8 *{ptr};\n", f"    s32 *{ptr};\n", f"    void *  {ptr} ;\n", ""])
    pre = rng.choice(["    " + ptr + " = lookup(1);\n", "    " + ptr + " = lookup(a, b);\n", "    " + ptr + " = obj;\n"])
    body = rng.choice(BODIES)
    loop = rng.choice(LOOPS) + "\n" if rng.random() < .4 else ""
    src = (f"void f(void) {{\n{decl}    s32 v;\n    s32 i;\n{pre}    {entry} goto found; }}\n    if ({rng.choice(CONDS)}) {{ goto tail; }}\n    v = 0;\n    goto join;\nfound:\n"
           f"{body}\n    v = 0;\njoin:\n{loop}    rest();\n{leave}\ntail:\n    other();\n{tail}")
    return src


def or_form(rng):
    v = rng.choice(["found", "p"])
    o = rng.choice([f"{v} != NULL", v, f"{v} != 0"])
    return (f"void f(void) {{\n    u8 *{v};\n    s32 i;\n    {v} = lookup(1);\n    if ({o} || timer > 3) {{\n        if ({rng.choice([v, v + ' != NULL'])}) {{\n            use({v});\n        }}\n        rest();\n"
            f"    }}\n}}\n")


def loop_only(rng):
    return "void f(void) {\n    s32 i;\n" + rng.choice(LOOPS) + "\n}\n"


EDITS = [("goto found", "goto zzz"), ("found:", "found: ;"), ("goto join;", "goto join2;"), ("tail:", "tail: ;"), ("end:", "end2:"), ("v = 0", "v = 1"),
         ("lookup(1)", "1"), ("u8 *", "u8"), ("rest();", "rest(); goto join;"), ("use(found)", "use(found)  ;"), ("{", "{ {")]


def args(rng):
    src = rng.choice([m2c_form, m2c_form, or_form, loop_only])(rng)
    src = common.mutate(rng, src, EDITS, (0, 0, 0, 0, 1))
    return [src, "f" if rng.random() > .03 else "g"]


FUNCTIONS = {"guard_retest_join.variants": args}
