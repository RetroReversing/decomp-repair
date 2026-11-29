"""Generators for masked_range_equalities (tests/module_diff.py): a byte local with one range test and masked equalities."""


def lit(rng, v):
    return rng.choice([str(v), hex(v), hex(v).upper().replace("X", "x"), "0X%X" % v])


def source(rng, name):
    ty = rng.choice(["s8", "u8", "char", "signed char", "unsigned char", "s16", "int"] * 1 + ["s8"] * 4)
    low = rng.choice([9, 9, 0, 5, 100, 126, 127, 20])
    span = rng.choice([2, 2, 3, 4, 4, 5, 1])
    ind = rng.choice(["    ", "\t", ""])
    var = rng.choice(["t", "val", "c"])
    rng_test = f"((u32)({var} - {lit(rng, low)}) < {span}{rng.choice(['U', 'u', ''])})"
    if rng.random() < .1:
        rng_test = rng_test + " || " + rng_test
    masks = " || ".join(f"(({var} & {rng.choice(['0xFF', '0xff', '0XFF'])}) == {lit(rng, rng.choice([low + span, 11, 3, 200, 0xB]))})"
                        for _ in range(rng.choice([1, 1, 2, 0])))
    cond = rng_test + (" || " + masks if masks else "")
    if rng.random() < .1:
        cond = masks + " || " + rng_test if masks else cond
    decl2 = rng.choice(["", "", f"{ind}{ty} other;\n"])
    return (f"void {name}(u8 *p) {{\n{ind}{ty} {var};\n{decl2}{ind}{var} = M2C_FIELD(p, u8 *, 0x82);\n"
            f"{ind}if ({cond}) {{\n{ind}    p[0] = 1;\n{ind}}}\n}}\n")


def args(rng):
    return [source(rng, "f"), rng.choice(["f"] * 19 + ["g"]), rng.choice(["", "x"])][:rng.choice([2, 3, 3])]


FUNCTIONS = {"masked_range_equalities.variants": args}
