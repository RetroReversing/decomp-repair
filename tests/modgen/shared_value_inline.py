"""Generators for shared_value_inline (tests/module_diff.py): m2c temporaries holding an index, its scaled form and a table element."""

VALUES = ["i", "temp_v0 * 4", "ids.data[i]", "i * 4", "a + 1", "foo(1)", "*p", "&i", "i << 2", "0x10", "ids.data[temp_v0]", "D_800 + 1", "i >> 1", "temp_a0"]
TYPES = ["s32", "s32", "u32", "int", "u8"]


def args(rng):
    n = rng.randint(2, 5)
    names = ["temp_v0", "temp_a0", "temp_v1", "temp_t0", "temp_t1"][:n]
    decls = "".join(f"    {rng.choice(TYPES)} {nm};\n" for nm in names)
    decls += rng.choice(["    struct { s32 data[4]; } ids;\n", "    s32 names[4];\n", "    s32 other;\n"])
    sets = ""
    prev = ["i", "a"]
    for nm in names:
        v = rng.choice(VALUES + prev * 3 + ["temp_v0 + 1"])
        sets += f"    {nm} = {v};\n"
        prev.append(nm)
    uses = ""
    for _ in range(rng.randint(1, 4)):
        nm = rng.choice(names)
        uses += rng.choice([f"    if (({nm} - 0x13A) < 3U) {{\n        x = {nm};\n    }}\n", f"    x = *(s32 *)({nm} + names);\n", f"    {nm}++;\n", f"    foo(&{nm});\n",
                            f"    y = {nm} + {rng.choice(names)};\n", f"    {nm} = 1;\n", "    if (a) { x = 2; }\n"])
    src = f"void f(s32 i, s32 a, s32 *p) {{\n{decls}    s32 x;\n    s32 y;\n{sets}{uses}}}\n"
    return [src, rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"shared_value_inline.variants": args}
