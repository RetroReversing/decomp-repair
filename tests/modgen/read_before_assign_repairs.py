"""Generators for read_before_assign_repairs: m2c drafts that read a temp before its assignment, with control flow and writes between."""


def args(rng):
    ind = "    "
    decls = [f"{ind}void *t;", f"{ind}int *p;", f"{ind}int k;"]
    rng.shuffle(decls)
    rhs = rng.choice(["*(void **)arg0", "arg0->unk6C", "*(void **)p", "k + 1", "t + 1", "arg0", "g(k)"])
    pre = [rng.choice(["p = (int *)t + 4;", "*p = 1;", "g(t);", "k = 2;", "p = &k;", "if (arg0) {\n        g(t);\n    }",
                        "while (k) {\n        k -= 1;\n    }", "if (k) return;", "lab:\n    g(t);", "t = t + 1;"]) for _ in range(rng.randint(1, 3))]
    post = [rng.choice(["*(int *)t = 2;", "g(t);", "k = t;", "return;", "t++;", "p = t;"]) for _ in range(rng.randint(0, 2))]
    stmts = [f"{ind}{x}" for x in pre] + [f"{ind}t = {rhs};"] + [f"{ind}{x}" for x in post]
    if rng.random() < .15:
        stmts.insert(0, f"{ind}k = 0;")
    blank = "\n" if rng.random() < .5 else ""
    src = "void f(void *arg0) {\n" + "\n".join(decls) + "\n" + blank + "\n".join(stmts) + "\n}\n"
    if rng.random() < .1:
        src = "int x;\n/* c { */\n" + src + "void g2(void) {\n    int t;\n    t = 1;\n}\n"
    return [src, rng.choice(["f"] * 19 + ["h"])]


FUNCTIONS = {"read_before_assign_repairs.variants": args}
