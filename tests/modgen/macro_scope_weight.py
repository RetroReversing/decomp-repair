"""Generators for macro_scope_weight: statement macros (`#define NAME(...) do { ... } while (0)` and braced ones), and uses."""


def macro(rng, i):
    n = f"M{i}"
    body = rng.choice(["*d = -*d;", "x = 1; y = 2;", "if (a) { b(); }", "break;", "foo(x)", "goto out;"])
    form = rng.random()
    if form < .5:
        return n, f"#define {n}(x) do {{ {body} }} while (0)"
    if form < .65:
        return n, f"#define {n}(x) do {{ \\\n  {body} \\\n}} while (0)"
    if form < .9:
        return n, f"#define {n}(x) {{ {body} }}"
    return n, rng.choice([f"#define {n} 1", f"#define {n}(x) ({body})", f"#define {n}(x) {{ a }} + 1"])


def args(rng):
    defs, names = [], []
    for i in range(rng.randint(0, 3)):
        n, d = macro(rng, i)
        defs.append(d)
        names.append(n)
    ind = "    "
    body = []
    for _ in range(rng.randint(1, 6)):
        k = rng.random()
        if k < .5 and names:
            n = rng.choice(names)
            body.append(rng.choice([f"{n}(a);", f"{n}(a);", f"{n}(b) ;", f"if (c) {n}(a);", f"x = {n}(a);", f"{n}(a); else"]))
        elif k < .75:
            body.append(rng.choice(["do { foo(); } while (0);", "do {\n        bar();\n    } while (0);", "do { break; } while (0);", "do { a(); } while (1);"]))
        else:
            body.append(rng.choice(["foo();", "x = 1;", "{ y(); }", "return;"]))
    src = "\n".join(defs) + ("\n" if defs else "") + "void func_80001(void) {\n" + ind + ("\n" + ind).join(body) + "\n}\n"
    if rng.random() < .1:
        src = src.replace("do {", "do{", 1)
    if rng.random() < .05:
        src += "\n" + rng.choice(names or ["M0"]) + "(z);\n"
    return [src, rng.choice(["func_80001"] * 9 + ["other"]), ""]


FUNCTIONS = {"macro_scope_weight.variants": args}
