"""Generators for loop_scaled_index_local (tests/module_diff.py): `for` and `do { } while` loops reading `i * K` once or several times."""


def use(rng, i):
    k = rng.choice(["8", "8", "2", "4", "0x10", "1", "0", "12", "3", "8u", "010", "00"] if rng.random() < .15 else ["8", "2", "4", "12", "16"])
    return rng.choice([f"out[{i} * {k}] = 1;", f"sum += table[{i} * {k} + 1];", f"x = *(u16 *)((u8 *)&table + {i} * {k});", f"y = a / {i} * {k};", f"z = ~{i} * {k};", f"w = {i} * {k} * q;", f"w = {i} * {k}.0;",
                       f"v = {i} * {k}(1);", f"{i} = {i} * {k};", f"p->f[{i} * {k}] = {i} * {k};", f"u = (u8) {i} * {k};", f"t = obj.{i} * {k};", f"s = &{i} * {k};"])


def args(rng):
    i = rng.choice(["i", "j"])
    n = rng.randint(1, 4)
    stmts = [use(rng, i) for _ in range(n)]
    if rng.random() < .1:
        stmts = [stmts[0]] * 2 + stmts
    if rng.random() < .08:
        stmts.append("if (x) continue;")
    if rng.random() < .08:
        stmts.append(f"{rng.choice(['x', i])} += 1;")
    body = "\n        ".join(stmts)
    if rng.random() < .6:
        step = rng.choice([f"{i}++"] * 5 + [f"++{i}", f"{i} += 1", f"{i} += 2"])
        init = rng.choice([f"{i} = 0"] * 7 + [f"{i} = 1"])
        loop = f"    for ({init}; {i} < n; {step}) {{\n        {body}\n    }}"
        if rng.random() < .1:
            loop = loop.replace("{\n", "\n", 1)
    else:
        last = rng.choice([f"{i} += 1;", f"{i}++;", f"++{i};", f"{i} += 2;", "x++;"])
        loop = f"    do {{\n        {body}\n        {last}\n    }} while ({i} < n);"
        if rng.random() < .1:
            loop = loop.replace(last, f"{last} foo();")
    name = rng.choice(["f"] * 20 + ["nope"])
    extra = rng.choice(["", "", f"    s32 {i}_x8;\n", f"    s32 {i}_x2;\n"])
    src = f"void f(void) {{\n    s32 {i};\n{extra}    {i} = 0;\n{loop}\n}}\n"
    return [src, name]


FUNCTIONS = {"loop_scaled_index_local.variants": args}
