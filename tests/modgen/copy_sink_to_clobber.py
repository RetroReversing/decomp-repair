"""Generators for copy_sink_to_clobber (tests/module_diff.py): blocks with `L = P;` copies, later clobbers of P, readers of L, gotos, labels."""

VARS = ["c", "ch", "p", "q", "n"]
STMTS = ["x = 1;", "table[c] = 2;", "foo(c);", "y = ch + 1;", "ch = 4;", "c = table[c];", "c++;", "--c;", "c += 2;", "p = c;",
         "if (x) {", "}", "goto done;", "done:", "case 1:", "q = &ch;", "c == 3;", "c <<= 1;", "p->next = c;", "ch++;"]


def stmt(rng):
    k = rng.random()
    if k < .35:
        a, b = rng.sample(VARS, 2)
        return f"{a} = {b};"
    return rng.choice(STMTS)


NEUTRAL = ["x = 1;", "foo(2);", "y = z + 1;", "table[3] = 2;", "bar();"]
CLOBBER = ["c = table[c];", "c++;", "c += 2;", "--c;", "c = 5;", "c == 3;"]


def block(rng, depth=0):
    if rng.random() < .6:
        lines = ["ch = c;" if rng.random() < .85 else "p = c;"] + [rng.choice(NEUTRAL + (["y = ch;", "ch = 1;", "c = 2;"] if rng.random() < .25 else []))
                                                                 for _ in range(rng.randint(0, 3))] + [rng.choice(CLOBBER)]
        lines += [stmt(rng) for _ in range(rng.randint(0, 2))]
    else:
        lines = [stmt(rng) for _ in range(rng.randint(1, 6))]
    if depth < 2 and rng.random() < .3:
        lines.insert(rng.randint(0, len(lines)), "if (x) {\n" + block(rng, depth + 1) + "\n    }")
    ind = rng.choice(["    ", "\t", "  "])
    sep = rng.choice(["\n", "\n", " "])
    return sep.join(ind + l for l in lines)


def source(rng, name):
    top = rng.choice([" {", "\n{"])
    if rng.random() < .15:
        return f"void {name}(void) {top}\n{block(rng)}"
    return f"void {name}(int c) {top}\n    int ch;\n{block(rng)}\n}}\n"


def args(rng):
    name = rng.choice(["f"] * 9 + ["Foo::bar"])
    return [source(rng, name if rng.random() < .95 else "g"), name]


FUNCTIONS = {"copy_sink_to_clobber.variants": args}
