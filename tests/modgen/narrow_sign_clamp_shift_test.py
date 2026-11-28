"""Generators for narrow_sign_clamp_shift_test (tests/module_diff.py): `v = expr; [store = v;] if ((s16)v < 0) v = 0; else if (v > N) v = cap;`."""

STORES = ["*(u16 *)(p + 4)", "*((s16 *)q)", "*(s32 *)r", "p->x", "arr[1]"]


def source(rng, name):
    v = rng.choice(["t", "sum", "k"]) if rng.random() < .9 else "sum"
    kind = rng.choice(["u16"] * 4 + ["s32", "int", "u8", "short", "s16", "unsigned short"])
    expr = rng.choice(["a + b", "x * 2", f"{v} + 1", "foo(a)"])
    store = ""
    if rng.random() < .6:
        s = rng.choice(STORES)
        store = f"    {s} = {v};\n"
    cmp_ = rng.choice([">=", ">"])
    c1 = rng.choice(["(s16)%s < 0", "((s16)%s) < 0", "( ( s16 ) %s ) < 0", "%s < 0"]) % v
    braces = rng.random() < .6
    if braces:
        z = f"{{\n        {v} = 0;\n    }}"
        cp = f"{{\n        {v} = 0x7FFF;\n    }}"
    else:
        z = f"{v} = 0;"
        cp = f"{v} = 0x7FFF;"
    body = f"    {v} = {expr};\n{store}    if ({c1}) {z}\n    else if ({v} {cmp_} {rng.choice(['0x7FFF', '100', 'n'])}) {cp}\n    use({v});"
    decl = f"    {kind} {v};\n" if rng.random() < .9 else ""
    other = "    int sum2;\n" if rng.random() < .15 else ""
    return f"void {name}(void) {{\n{decl}{other}{body}\n}}\n"


def args(rng):
    name = rng.choice(["f"] * 9 + ["Foo::bar"])
    return [source(rng, name if rng.random() < .95 else "g"), name, rng.choice(["", "", "int f;"])]


FUNCTIONS = {"narrow_sign_clamp_shift_test.variants": args}
