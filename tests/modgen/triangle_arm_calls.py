"""Generators for triangle_arm_calls (tests/module_diff.py): m2c's halfword-or-byte triangle arms, mutated."""

CALL = "build(out, var_a1, M2C_FIELD(obj, s32 *, 0x34) + (var_a2 * 4), M2C_FIELD(obj, s32 *, 0x34) + (var_v0 * 0xC));"
SHARED = f'''void plane(void *obj, s32 i, void *out)
{{
    s32 var_a1;
    s32 var_a2;
    u16 var_v0;
    void *temp_v1;
    void *temp_v2;
    if (M2C_FIELD(obj, u8 *, 0x48) & 4) {{
        temp_v1 = M2C_FIELD(obj, u8 **, 0x3C) + (i * 6);
        var_a1 = M2C_FIELD(obj, s32 *, 0x34) + (M2C_FIELD(temp_v1, u16 *, 0) * 0xC);
        var_a2 = M2C_FIELD(temp_v1, u16 *, 2) * 3;
        var_v0 = M2C_FIELD(temp_v1, u16 *, 4);
    }} else {{
        temp_v2 = M2C_FIELD(obj, u8 **, 0x3C) + (i * 3);
        var_a1 = M2C_FIELD(obj, s32 *, 0x34) + (M2C_FIELD(temp_v2, u8 *, 0) * 0xC);
        var_a2 = M2C_FIELD(temp_v2, u8 *, 1) * 3;
        var_v0 = (u16) M2C_FIELD(temp_v2, u8 *, 2);
    }}
    {CALL}
}}
'''
IN_ARMS = SHARED.replace(f"    }}\n    {CALL}\n", "    }\n").replace("(i * 6);\n", "(i * 6);\n", 1)
IN_ARMS = IN_ARMS.replace("M2C_FIELD(temp_v1, u16 *, 4);\n", f"M2C_FIELD(temp_v1, u16 *, 4);\n        {CALL}\n").replace("M2C_FIELD(temp_v2, u8 *, 2);\n", f"M2C_FIELD(temp_v2, u8 *, 2);\n        {CALL}\n")

MUTATIONS = [
    ("(var_a2 * 4)", "(var_a2 * 8)"), ("temp_v2, u8 *, 1) * 3", "temp_v1, u8 *, 1) * 3"), ("(i * 3)", "(j * 3)"),
    ("var_a1 = M2C_FIELD(obj, s32 *, 0x34)", "var_a1 = M2C_FIELD(other, s32 *, 0x34)"), ("(u16) ", ""), ("u16 *, 4", "u16 *, 6"),
    ("build(out,", "build(out + 1,"), ("0x34) + (var_v0", "0x34) + (var_a1"), ("    s32 var_a1;\n", "    s32 var_a1;\n    volatile int q;\n"),
    ("else {", "else {\n        i++;"), ("    void *temp_v2;\n", "    void *temp_v2;\n#define X 1\n"), ("(M2C_FIELD(obj, u8 **, 0x3C) + (i * 6))", "x"),
    (";\n    }\n    build", ";\n    }\n    __tri(); build"),
]
INLINE = ("        temp_v1 = M2C_FIELD(obj, u8 **, 0x3C) + (i * 6);\n", "temp_v1", "(M2C_FIELD(obj, u8 **, 0x3C) + (i * 6))")


def args(rng):
    src = rng.choice([SHARED, SHARED, IN_ARMS])
    if rng.random() < .3:
        src = src.replace(INLINE[0], "").replace(INLINE[1], INLINE[2])
        src = src.replace("        temp_v2 = M2C_FIELD(obj, u8 **, 0x3C) + (i * 3);\n", "").replace("temp_v2", "(M2C_FIELD(obj, u8 **, 0x3C) + (i * 3))")
    if rng.random() < .25:
        a = src.index("    if (")
        b = src.rindex("}")
        body = src[a:b]
        src = src.replace(body, body + body)
    for _ in range(rng.choice([0, 0, 0, 1, 1, 2])):
        old, new = rng.choice(MUTATIONS)
        src = src.replace(old, new, 1)
    return [src, rng.choice(["plane"] * 15 + ["g"])]


FUNCTIONS = {"triangle_arm_calls.variants": args}
