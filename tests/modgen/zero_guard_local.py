"""Generators for zero_guard_local (tests/module_diff.py): functions with dead `if (0)` tests, `debug` names taken, comments and strings."""
from . import common

TESTS = ["if (0)", "if ( 0 )", "if (0 != 0)", "if (FALSE)", "if (false)", "if (x)", "if (1)", "if (0 == 0)", "if (00)", "if (0)", "if (0)"]
NAMES = ["func_80001234", "foo", "bar", "Foo::bar"]


def body(rng):
    out = []
    for _ in range(rng.randint(0, 5)):
        k = rng.random()
        if k < .55:
            out.append(rng.choice(["    ", "\t", ""]) + rng.choice(TESTS) + rng.choice([" {\n        func_80001240(\"MTX\");\n    }", " {}", "\n        x = 1;"]))
        elif k < .7:
            out.append("    " + rng.choice(["int debug;", "debug = 1;", "x = debug;", "int debug2 = 2;", '/* if (0) { } */', '// if (0)', 's = "if (0)";']))
        else:
            out.append("    " + common.c_text(rng, 4))
    return "\n".join(out)


def source(rng, name=None):
    name = name or (rng.choice(NAMES) if rng.random() < .9 else "other")
    head = rng.choice(["void", "s32", "static void"]) + " " + name + "(s32 arg0)"
    brace = rng.choice([" {", "\n{", " {\n", "{"])
    pre = rng.choice(["", "int debug;\n", "/* c */\n", "#if 0\nif (0)\n#endif\n"]) if rng.random() < .3 else ""
    return f"{pre}{head}{brace}\n{body(rng)}\n}}\n" if rng.random() < .97 else f"{pre}{head}{brace}"


def args(rng):
    name = rng.choice(NAMES)
    return [source(rng, name if rng.random() < .9 else None), name]


FUNCTIONS = {"zero_guard_local.variants": args, "zero_guard_local.rewrite": args}
