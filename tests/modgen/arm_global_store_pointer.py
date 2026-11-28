"""Generators for arm_global_store_pointer (tests/module_diff.py): switch arms ending in `break;` that store to an extern
scalar global after a call."""


def arm(rng, label, g):
    call = rng.choice(["setClipSlotValue(a, b);", "foo();", "if (x) { bar(); }", "x = 1;", "while (n) n--;", "r = f(arg0, &D_800FDB9C);"])
    store = rng.choice([f"{g} = 4;", f"{g} = f(2);", f"{g} = {g};", f"{g} += 4;", f"{g} == 4;", f"other = 3;", f"{g} = 0x20 ;"])
    pre = rng.choice(["", "", f"{g} = 1; "])
    tail = rng.choice(["break;", "break;", "break;", "r = 2; break;", "return;", "break; x = 1;", "break;\n        case 9: y = 2; break;"])
    mid = rng.choice(["", " ptr = 0;", " r = f(arg0, &D_800FDB9C);"]) if rng.random() < .2 else ""
    return f"    {label}: {pre}{call} {store}{mid} {tail}"


def args(rng):
    g = rng.choice(["D_800FDB9C", "D_800FDBA0", "gFlag"])
    ty = rng.choice(["u32", "volatile u32", "s16", "unsigned char", "u8 *", "int", "struct S", "volatile unsigned  int"])
    ext = f"extern {ty} {g};\n" if rng.random() < .93 else ""
    arms = "\n".join(arm(rng, rng.choice([f"case 0x{19 + i:X}", f"case {i}", "default", "case A ? 1 : 2"]), g if rng.random() < .85 else "D_other") for i in range(rng.randint(1, 4)))
    sw = f"    switch (cmd) {{\n{arms}\n    }}\n"
    if rng.random() < .1:
        sw += f"    switch (b) {{ case 1: foo(); {g} = 3; break; }}\n"
    name = rng.choice(["f"] * 19 + ["g"])
    return [f"{ext}extern int D_other;\nvoid {name}(int cmd) {{\n{sw}}}\n", rng.choice([name] * 19 + ["h"])]


FUNCTIONS = {"arm_global_store_pointer.variants": args}
