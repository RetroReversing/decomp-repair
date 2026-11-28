"""Generators for loop_exit_cse_forms (tests/module_diff.py): do-while with && tests, primed while loops and indexed if arms."""


def cond(rng):
    return rng.choice(["a < 10 && b", "(a < K) && b != 0", "a && b && c", "a || b && c", "x ? a && b : c", "f(a, b) && c", "a < 10", "a[1] && b", "a < 3 && (b || c)", "a, b && c"])


def args(rng):
    k = rng.random()
    parts = []
    if rng.random() < .5:
        parts.append(f"    do {{\n        a++;\n        {rng.choice(['b = g();', 'continue;', 'foo(a);'])}\n    }} while ({cond(rng)});")
    if rng.random() < .55:
        expr = rng.choice(["*p", "g(x)", "p->next", "x + 1"])
        again = expr if rng.random() < .8 else expr.replace("x", "y")
        op = rng.choice(["!=", "==", "<=", ">=", "<", ">", "!="])
        body = rng.choice(["foo(x);", "continue;", "n++;"])
        pre = rng.choice(["    n = 0;", "    {", "    ", "    if (q) {"]) if rng.random() < .15 else ""
        parts.append(f"{pre}\n    x = {expr};\n    while (x {op} {rng.choice(['0', '-1', 'K'])}) {{\n        {body}\n        x = {again};\n    }}")
    if rng.random() < .55:
        idx = rng.choice(["i", "(s32)i", "(i)", "j"])
        parts.append(f"    if (i <= v) {{\n        table[{idx}] = a;\n        {rng.choice(['', 'b = 1;'])}\n    }}")
        if rng.random() < .2:
            parts.append("    if (i) {\n        do { } while (0);\n        t[i] = 1;\n    }")
    if not parts:
        parts.append("    x = 1;")
    src = "void f(void) {\n" + "\n".join(parts) + "\n}\n"
    return [src, "f" if rng.random() < .95 else "zz"]


FUNCTIONS = {"loop_exit_cse_forms.variants": args}
