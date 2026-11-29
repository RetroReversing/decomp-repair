"""Generators for narrow_result_unify (tests/module_diff.py): a wide carrier local copied to a narrow one around a clamp, and comparisons."""
from . import common


def source(rng, name):
    nt = rng.choice(["s16", "s16", "u16", "s8", "short", "unsigned char", "s32"])
    wt = rng.choice(["s32", "s32", "int", "u32", "unsigned", "s16"])
    decl = rng.choice([f"    {nt} narrow;\n    {wt} wide;", f"    {wt} wide;\n    {nt} narrow;", f"    {nt} narrow, other;\n    {wt} wide;",
                       f"    {wt} wide, w2;\n    {nt} narrow;"])
    decl += rng.choice(["", "", "\n    u16 mask;", "\n    s32 t;\n    s32 lo;"])
    load = rng.choice(["wide = rec[1];", "wide = rec[1];", "wide = f(1);", "wide = 0;"])
    step = rng.choice(["narrow = wide + a;", "narrow = wide - a;", "narrow = wide + f(a);", "narrow = wide + wide;", "narrow = wide + a;"])
    pre = rng.choice(["", "", "other = 1;", "narrow++;"])
    fwd = "wide = narrow;"
    arms = rng.choice([
        "if (narrow > 100) {\n        wide = 100;\n    } else if (narrow < 5) {\n        wide = 5;\n    }",
        "if (narrow > 100) wide = 100; else if (narrow < 5) wide = 5;",
        "if (narrow > 100) {\n        wide = 100;\n    }",
        "if (narrow > 100) {\n        wide = narrow + 1;\n    }",
        "if (narrow > 100) {\n        other = 3;\n    }",
        "",
    ])
    back = rng.choice(["narrow = wide;", "narrow = wide;", "narrow = wide;", ""])
    cmp = rng.choice(["if (mask < narrow) { g(narrow); }", "if (narrow > mask) { g(1); }", "if (t < narrow) { g(narrow); }", "if ((lo & 0xFFFF) < narrow) { h(); }",
                      "if (narrow <= 3) { g(narrow); }", "if (a < b && narrow) { g(1); }", "if ((s16) narrow >= (mask & 0xFF)) { g(1); }", "g(narrow);"])
    inl = rng.choice(["", "", "t = lo & 0xFFFF;\n    ", "mask = a & 0xFF;\n    "])
    tail = rng.choice(["", "\n    g(wide);", "\n    return;"])
    if rng.random() < .6:  # the shape the repair rewrites
        decl = f"    {rng.choice(['s16', 'u16', 's8'])} narrow;\n    {rng.choice(['s32', 'int', 'u32'])} wide;"
        load, step, pre, back = "wide = rec[1];", rng.choice(["narrow = wide + a;", "narrow = wide - a;"]), "", "narrow = wide;"
        arms = rng.choice(["if (narrow > 100) {\n        wide = 100;\n    } else if (narrow < 5) {\n        wide = 5;\n    }", "if (narrow > 100) wide = 100; else if (narrow < 5) wide = 5;"])
        if rng.random() < .5:
            decl += "\n    u16 mask;"
            inl, cmp = "mask = a & 0xFF;\n    ", rng.choice(["if (mask < narrow) { g(narrow); }", "if (narrow > mask) { g(1); }"])
        tail = rng.choice(["", "\n    g(narrow);"])
    lines = [load, step if not pre else pre + "\n    " + step, fwd, arms, back, inl + cmp]
    return f"void {name}(s32 a, s32 b) {{\n{decl}\n" + "\n".join("    " + l for l in lines if l) + tail + "\n}\n"


def args(rng):
    name = rng.choice(["func_80001234", "foo"])
    return [source(rng, name if rng.random() < .96 else "other"), name]


FUNCTIONS = {"narrow_result_unify.variants": args}
