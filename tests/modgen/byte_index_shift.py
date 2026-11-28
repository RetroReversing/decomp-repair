"""Generators for byte_index_shift (tests/module_diff.py): `(M2C_FIELD(p, u8 *, N) * K)` products with the m2c macro and u8 typedef, and assembly with or without the matching `sll`."""

MACRO = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))"
FACTORS = ["2", "4", "8", "0x10", "0X20", "64", "128", "256", "3", "1", "0", "010", "00", "6", "0x80", "5"]


def args(rng):
    name = rng.choice(["f"] * 9 + ["Foo::bar"])
    body = ""
    for _ in range(rng.randint(0, 5)):
        off = rng.choice(["0", "4", "0x10", "12"])
        v = rng.choice(["p", "arg0", "q"])
        k = rng.choice(FACTORS)
        sp = rng.choice(["", " ", "  "])
        body += f"    x += ({sp}M2C_FIELD({v}, u8 *, {off}) *{sp}{k}{sp});\n"
    macro = MACRO if rng.random() < .9 else MACRO.replace("s8", "s16")
    typedef = rng.choice(["typedef unsigned char u8;\n"] * 8 + ["", "typedef unsigned char u8;\ntypedef unsigned char u8;\n"])
    extra = rng.choice(["", "", "", "#define u8 unsigned char\n"])
    src = f"{typedef}{extra}{macro}\ns32 {name}(void *p) {{\n    s32 x = 0;\n{body}    return x;\n}}\n"
    if rng.random() < .3:
        header, src = src.split("s32 ", 1)[0], "s32 " + src.split("s32 ", 1)[1]
    else:
        header = rng.choice(["", "", "typedef unsigned char u8;"])
    shifts = rng.sample(["1", "2", "3", "0x4", "5", "6", "7", "0x7", "4"], rng.randint(0, 4))
    asm = "\n".join(f"/* {i} */ sll $v0, $a0, {s}" for i, s in enumerate(shifts)) + rng.choice(["", "\nnop", "\n sll $t0,$t1,3"])
    return [src, name if rng.random() < .95 else "g", asm, header]


FUNCTIONS = {"byte_index_shift.variants": args}
