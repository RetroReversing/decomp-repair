"""Generators for zero_guard_while: `if (flag < n) { i = 0; ...; do { ... } while (i < n); }` guards."""


def args(rng):
    name = rng.choice(["f"] * 9 + ["Foo::bar"])
    ind = rng.choice(["    ", "  ", "\t", ""])
    flag = rng.choice(["flag", "x", "a[1]", "f(1, 2)"] + (["i", "(a < 3)"] if rng.random() < .1 else []))
    n = rng.choice(["n", "count", "(n)", "n + 1", " n "])
    guard_op = rng.choice(["<"] * 8 + ["<=", "<<"])
    counter = rng.choice(["i", "i", "k", "p"])
    test_left = rng.choice([counter] * 6 + ["j", f"{counter} + 1", f"p->{counter}"])
    test_n = rng.choice([n, n, n, n.replace(" ", ""), "m"] if rng.random() < .5 else [n])
    zero = rng.choice([f"{ind}    {counter} = 0;\n"] * 5 + [f"{ind}    {counter} = 0;  \n", f"{ind}    {counter} = 1;\n", f"{ind}    {counter}=0;\n", ""])
    mid = rng.choice(["", f"{ind}    p = base + 4;\n", f"{ind}    g();\n"])
    inner = rng.choice(["        g();\n"] * 4 + ["        g(); continue;\n", "        goto top;\n", f"        {counter} += 1;\n", "        h(i);\n"])
    after = rng.choice([";"] * 6 + [" ;", "", ";x"])
    close = rng.choice(["\n    }\n", "}\n", "\n    }\n"])
    do = f"{ind}    do {{\n{ind}{inner}{ind}    }} while ({test_left} < {test_n}){after}\n"
    order = [zero, mid, do] if rng.random() < .9 else [mid, do, zero]
    block = f"{ind}if ({flag} {guard_op} {n}) {{\n" + "".join(order) + f"{ind}}}\n"
    if rng.random() < .15:
        block = block + block.replace("flag", "other")
    src = f"void {name}(int n, int flag) {{\n{block}}}\n"
    return [src, name if rng.random() < .95 else "g"]


FUNCTIONS = {"zero_guard_while.variants": args}
