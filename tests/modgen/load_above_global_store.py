"""Generators for load_above_global_store: a global store followed by a statement reading `*((T **)(((char *) P) + K))`."""


def load(rng, p):
    t = rng.choice(["Actor", "struct Actor", "const Foo bar", "u8"])
    k = rng.choice(["0x68", "8", "0x10"])
    if rng.random() < .65:
        return f"*(({t} **) (((char *) {p}) + {k}))"
    return f"*(({t} **) inline_fn{rng.choice(['', '2'])}(((char *) {p}), {k}))"


def args(rng):
    p = rng.choice(["arg", "self", "a0"])
    g = rng.choice(["gA", "gB", "gA", "gB", "local"])
    ind = rng.choice(["  ", "    ", ""])
    op = rng.choice(["=", "=", "=", "|=", "&=", "+=", "=="])
    rhs = rng.choice(["0", "1", f"{p}->x", f"{p}", "2 + 3"] * 3 + ["foo()", "inline_fn(a, 3)"])
    st = f"{ind}{g} {op} {rhs};\n"
    uses = [f"use({load(rng, p)});", f"x = {load(rng, p)} + {load(rng, p)};", f"if ({load(rng, p)}) {{ y = 1; }}", f"w = {load(rng, 'other')}->z;",
            f"{load(rng, p)}->n = 1;", "use2(1);", f"bar({load(rng, p)}, {load(rng, 'q')});"]
    stmt = ind + rng.choice(uses if rng.random() < .85 else ["if (c) {", "return 0;", "else foo();"])
    ext = "".join(f"extern int {n};\n" for n in ["gA", "gB"] if rng.random() < .8)
    second = ""
    if rng.random() < .3:
        second = f"{ind}gB = 2;\n{ind}" + rng.choice(uses) + "\n"
    src = f"{ext}void f(void *arg) {{\n{st}{stmt}\n{second}}}\n"
    return [src, rng.choice(["f"] * 12 + ["g"])]


FUNCTIONS = {"load_above_global_store.variants": args}
