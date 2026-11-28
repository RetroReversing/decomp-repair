"""Generators for postincrement_after_test (tests/module_diff.py): `if (X++ <op> Y)` tests over a counter local."""


def test(rng, c):
    op = rng.choice(["==", "!=", "<", ">", "<=", ">="])
    other = rng.choice(["index", "n", "p->k", "arr[2]", f"{c}", f"{c} + 1", "(a, b)", "x = 1", "q++"])
    form = rng.choice(["{c}++ {op} {o}", "({c}++) {op} {o}", "({c}++ {op} {o})", "{o} {op} {c}++", "{o} {op} ({c}++)", "{c}-- {op} {o}", "{c} {op} {o}"])
    return form.format(c=c, op=op, o=other)


def stmt(rng, c):
    return rng.choice(["foo(x);", "y = 1;", "x += 2;", f"{c} = 0;", f"use({c});", "break;", "return;", "goto out;", "case 1:", "lab:", "a ? b : c;"])


def source(rng):
    c = rng.choice(["temp", "i"])
    stmts = []
    for _ in range(rng.randint(1, 3)):
        arm = " ".join(stmt(rng, c) if rng.random() < .35 else rng.choice(["foo(x);", "y = 1;", "x += 2;"]) for _ in range(rng.randint(1, 2)))
        s = f"if ({test(rng, c)}) {{ {arm} }}"
        if rng.random() < .3:
            s += f" else {{ {rng.choice(['bar();', 'x = 3;'])} }}"
        if rng.random() < .2:
            s = s.replace("{ ", "", 1).replace(" }", "", 1) if rng.random() < .5 else s
        if rng.random() < .15:
            s = "else " + s
        stmts.append(rng.choice(["", "    ", "  "]) + s)
    extra = rng.choice([f"int {c};", f"int {c}; foo(&{c});"] + [f"int {c};"] * 6)
    return f"void f(int index, int n) {{\n    {extra}\n" + "\n".join(stmts) + "\n}\n"


def args(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"postincrement_after_test.variants": args}
