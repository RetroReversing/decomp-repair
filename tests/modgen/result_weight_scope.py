"""Generators for result_weight_scope (tests/module_diff.py): functions with `x = f(..);` statements, declared locals, lone-statement ifs."""
from . import common

NAMES = ["func_80001234", "foo", "Foo::bar"]
VARS = ["x", "temp_f0", "y", "if", "n", "sp10"]
CALLS = ["getAxis", "f", "func_80002000", "return", "while", "sizeof"]


def stmt(rng, depth=0):
    k = rng.random()
    v, c = rng.choice(VARS), rng.choice(CALLS)
    call = f"{v} = {c}({rng.choice(['', 'a', 'a, b', 'g(1)', 'a;b'])});"
    ind = rng.choice(["    ", "    ", "\t", "  "])
    if k < .35:
        return ind + call
    if k < .65 and depth < 2:
        cond = rng.choice(["m != 2", "(a) && (b)", "f(x)", ""])
        inner = stmt(rng, depth + 1) if rng.random() < .8 else common.c_text(rng, 3)
        tail = rng.choice(["", "", " else {\n        y = 0;\n    }", "\n    else\n        y = 1;"])
        return f"{ind}if ({cond}) {{\n{inner}\n{ind}}}{tail}"
    if k < .75:
        return f"{ind}{rng.choice(['for', 'while'])} (i = 0; i < 3; i++) {{\n{stmt(rng, depth + 1)}\n{ind}}}"
    if k < .82:
        return ind + rng.choice(["// x = f(1);", "/* y = g(); */", 's = "x = f();";'])
    if k < .9:
        return ind + f"{v} = {c}(a,\n{ind}  b);"
    return ind + common.c_text(rng, 4)


def source(rng, name):
    decls = "\n".join("    " + rng.choice(["f32", "s32", "int", "u8 *"]) + (" " if rng.random() < .8 else " *") + v + ";"
                      for v in rng.sample(VARS, rng.randint(0, 5)) if rng.random() < .85)
    body = "\n".join(stmt(rng) for _ in range(rng.randint(0, 5)))
    brace = rng.choice([" {", "\n{"])
    head = rng.choice(["void", "s32"]) + " " + name + rng.choice(["(s32 arg0)", "()", "(void)"])
    pre = rng.choice(["", "int x;\n", "#if 0\nx = f();\n#endif\n"]) if rng.random() < .2 else ""
    return f"{pre}{head}{brace}\n{decls}\n{body}\n}}\n" if rng.random() < .97 else f"{head}{brace}\n{body}"


def args(rng):
    name = rng.choice(NAMES)
    return [source(rng, name), name if rng.random() < .95 else "other"]


FUNCTIONS = {"result_weight_scope.variants": args}
