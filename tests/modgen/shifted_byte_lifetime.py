"""Generators for shifted_byte_lifetime (tests/module_diff.py): the three-statement shifted-byte shape, with its refusals."""
NAME = "run"


def variants(rng):
    ind = rng.choice(["    ", "\t", "  "])
    dst, other = rng.choice([("a", "b"), ("t", "u"), ("a", "b"), ("t", "u"), ("a", "a")])
    arr = rng.choice(["p", "arg0"])
    l, r = rng.choice([1, 8, 8, 16, 23, 8, 12, 24, 0]), rng.choice([1, 2, 31, 5, 7, 16, 9, 32, 0])
    decls = "".join(f"{ind}u32 {v};\n" for v in dict.fromkeys([dst, other]) if rng.random() < .98)
    stmt = (f"{ind}{dst} = ((u32) (((u8 *) {arr})[{rng.randint(0, 3)}] * q->k)) >> {r};\n"
            f"{ind}{dst} {rng.choice(['+='] * 9 + ['-='])} ((u8 *) {arr})[{rng.randint(0, 3)}] << {l};\n"
            f"{ind}{other} = {arr}->f;\n")
    extra = rng.choice(["", "", "", "", "", "", "", "    x = &" + dst + ";\n", "    __repair_shifted_byte = 1;\n", "    volatile int z;\n", "#define A 1\n", "    // c\n"])
    if rng.random() < .15:
        stmt = stmt + stmt.replace(other, "c")
    src = "void " + NAME + "(void)\n{\n" + decls + stmt + extra + "}\n"
    header = rng.choice(["", "", "", "", "", "volatile u32 zz;\n", "volatile u32 p;\nextern volatile s32 a[4], c;\n", "volatile int arg0[3];"])
    return [src, NAME if rng.random() < .95 else "other", header]


FUNCTIONS = {"shifted_byte_lifetime.variants": variants}
