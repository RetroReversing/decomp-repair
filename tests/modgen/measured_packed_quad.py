"""Generators for measured_packed_quad (tests/module_diff.py): `void f(void *obj, s32 a, s32 b, s32 c, u16 d)` staging two packed command words
through a cursor stored in the object, the target's 14-line sequence with the cursor `lw`/`sw`, and the compiler flags / endianness."""
from .wave3_m_common import NAME

TARGET = ["andi $a1, $a1, 31", "sll $a1, $a1, 17", "andi $a2, $a2, 31", "sll $a2, $a2, 9", "or $a2, $a1, $a2", "andi $a3, $a3, 31", "sll $a3, $a3, 1",
          "or $a2, $a2, $a3", "lui $v0, 1792", "or $a2, $a2, $v0", "sw $a2, ($v1)", "lhu $v0, 18($sp)", "sll $a3, $a3, 8", "or $a1, $a1, $a3"]


def args(rng):
    obj, a, b, c, d = rng.choice([("obj", "a", "b", "c", "d"), ("o", "x", "y", "z", "w")])
    high, bits, cursor, rec = "high", "bits", "cursor", "Rec"
    if rng.random() < .05:
        bits = high
    off = rng.choice(["4", "0x4", "8"])
    body = (f"    s32 {high};\n    s32 {bits};\n    void *{cursor};\n    {cursor} = M2C_FIELD({obj}, void **, {off});\n    {high} = ({a} & 0x1F) << 0x11;\n"
            f"    {bits} = ({c} & 0x1F) * 2;\n    (({rec}*){cursor})->field_0 = (s32) ({high} | (({b} & 0x1F) << 9) | {bits} | 0x07000000);\n"
            f"    (({rec}*){cursor})->field_4 = (s32) ({high} | ({bits} << 8) | (({d} & 0x1F) * 2));\n"
            f"    M2C_FIELD({obj}, void **, {off}) = (void *) (M2C_FIELD({obj}, void **, {off}) + 8);\n")
    r = rng.random()
    if r < .05:
        body = body.replace("0x07000000", "0x07000001")
    elif r < .08:
        body = "    /* c */\n" + body
    param_d = rng.choice(["u16"] * 18 + ["s32"])
    src = (f"typedef struct {{ int field_0; int field_4; }} {rec};\nvoid {NAME}(void *{obj}, s32 {a}, s32 {b}, s32 {c}, {param_d} {d}) {{\n" + body + "}"
           + rng.choice(["", "\n"]))
    if rng.random() < .05:
        src += f"\nvoid g(void) {{ {NAME}(0, 1, 2, 3, 4); }}"
    left = ["addiu $sp, $sp, -8", f"lw $v1, {int(off, 0)}($a0)"] + list(TARGET) + [f"sw $v1, {int(off, 0)}($a0)", "jr $ra"]
    if rng.random() < .08:
        left.pop(rng.randrange(2, 12))
    if rng.random() < .05:
        left[1] = "lw $v1, 12($a0)"
    if rng.random() < .1:
        left[4] = left[4].replace("17", "0x11")
    rows = [[rng.choice([" ", "<", ">"]), l, l] for l in left]
    flags = rng.choice([["-mgp32"], ["-mabi=32", "-O2"], ["-mgp32", "-mabi=n32"], ["-O2"], [], None, ["-mgp32", "-m64"]])
    hdr = rng.choice([""] * 12 + [f"#define {rng.choice([obj, high, 'x'])} 1\n", "int __repair_word;"])
    return [src, NAME if rng.random() < .97 else "g", hdr, rows, flags, rng.random() < .95]


FUNCTIONS = {"measured_packed_quad.variants": args}
