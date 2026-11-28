"""Generators for index_2d_flatten (tests/module_diff.py): `extern T NAME[][N];` read as NAME[row][col]."""


def variants(rng):
    t = rng.choice(["table", "T", "D_80001000"])
    ty = rng.choice(["u16", "s32", "volatile u8", "unsigned short", "struct Foo", "const f32"])
    n = rng.choice(["24", "0x18", "7", "0X1f"] * 5 + ["x"])
    decl = f"extern {ty} {rng.choice(['', '*'])}{t}[][{n}];"
    if rng.random() < .1:
        decl = f"extern {ty} {t}[{n}][{n}];"
    uses = []
    for _ in range(rng.randint(1, 3) if rng.random() < .9 else 0):
        row = rng.choice(["row", "i + 1", "a[2]", "0", "(x)", "f(y)", "j * 2"])
        col = rng.choice(["col", "3", "k - 1", "0x10", "g(z)"] * 3 + [f"{t}[1][1]"])
        use = f"{t}[{row}][{col}]" if rng.random() < .85 else rng.choice([f"{t}[{row}]", f"{t}[{row}] [ {col} ]", f"{t}"])
        uses.append(f"    v = {use} + 1; /* {t}[0][0] */" if rng.random() < .2 else f"    v = {use};")
    src = decl + "\n" + "void f(void)\n{\n" + "\n".join(uses) + "\n}\n"
    if rng.random() < .3:
        src = "// c\n" + src + decl.replace("table", "other") + "\n"
    return [src, "f"]


FUNCTIONS = {"index_2d_flatten.variants": variants}
