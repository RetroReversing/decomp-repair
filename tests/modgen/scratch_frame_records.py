"""Generators for scratch_frame_records (tests/module_diff.py): m2c's `u8 sp[N]` frame with `#define spXX` slots and two copy loops
(the draft of tests/test_scratch_frame_records.py with offsets, sizes, slot types and uses varied)."""

COPY = """    {d} = {dest};
    {s} = {src};
    do {{
        M2C_FIELD({d}, s32 *, 0) = M2C_FIELD({s}, s32 *, 0);
        M2C_FIELD({d}, s32 *, 4) = (s32) M2C_FIELD({s}, s32 *, 4);
        M2C_FIELD({d}, s32 *, 8) = (s32) M2C_FIELD({s}, s32 *, 8);
        M2C_FIELD({d}, s32 *, 0xC) = (s32) M2C_FIELD({s}, s32 *, 0xC);
        {s} += 0x10;
        {d} += 0x10;
    }} while ({s} != ({src} + {end}));
"""
USES = ["    sp40 = 1;\n", "    sp44 = 2;\n", "    take(&(&sp10[0])[index()], &(&sp40)[index()]);\n", "    take(sp10, &sp44);\n", "    x = sp44 + sp40;\n",
        "    take(sp + 0x60, 0);\n", "    sp[3] = 1;\n", "    take(&sp10[2]);\n", "    sp48 = 7;\n", "    y = sp10[1];\n", "    take(sp);\n"]


def args(rng):
    end1 = rng.choice(["0x30"] * 6 + ["0x20", "0x40", "0x10"])
    end2 = rng.choice(["0x20"] * 6 + ["0x30", "0x10"])
    second = rng.choice(["0x40"] * 8 + ["0x30", "0x38", "0x44"])
    d2 = rng.choice(["&sp40", "&sp40", "&sp40[0]", "sp40", "(&sp40)", "&spXX"])
    kinds = [rng.choice(["s32", "s32", "s32", "u8", "s16", "f32", "u16", "u32"]) for _ in range(3)]
    macros = [f"#define sp10 ((s32 *)(sp + 0x10))", f"#define sp40 (*({kinds[0]} *)(sp + {second}))",
              f"#define sp44 (*({kinds[1]} *)(sp + {rng.choice(['0x44', '0x44', '0x45', '0x48'])}))",
              f"#define sp48 (*({kinds[2]} *)(sp + 0x48))"]
    if rng.random() < .1:
        macros[0] = "#define sp10 ((s32 *)(sp + 0x010))"
    if rng.random() < .05:
        macros[1] = macros[1].replace("(sp + ", "(sp+").replace(") (", ")(")
    macros = [m for m in macros if rng.random() < .93]
    body = ("extern char gFirst[];\nextern char gSecond[];\n\n" + "\n".join(macros) + "\nvoid fill(void) {\n    "
            + rng.choice(["u8 sp[104];"] * 8 + ["u8 sp[0x68];", "char sp[104];", "s8 sp[104];", "s32 sp[104];", "u8 other[104];"])
            + "\n    s32 *var_v0;\n    s32 *var_v0_2;\n    char *var_v1;\n    char *var_v1_2;\n\n"
            + COPY.format(d="var_v1", dest="&sp10[0]", s="var_v0", src="gFirst", end=end1)
            + COPY.format(d="var_v1_2", dest=d2, s="var_v0_2", src=rng.choice(["gSecond"] * 9 + ["gFirst"]), end=end2)
            + "    M2C_FIELD(var_v1_2, s32 *, 0) = M2C_FIELD(var_v0_2, s32 *, 0);\n")
    for use in rng.sample(USES, rng.choice([1, 2, 2, 3, 4])):
        body += use
    body += "}\n"
    if rng.random() < .1:
        body = body.replace("void fill(void) {", "void fill(void) {\n    u8 sp2[8];", 1)
    return [body, rng.choice(["fill"] * 15 + ["nope"])]


FUNCTIONS = {"scratch_frame_records.variants": args}
