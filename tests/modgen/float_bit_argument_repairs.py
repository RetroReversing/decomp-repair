"""Generators for float_bit_argument_repairs (tests/module_diff.py): calls passing a float's bits to an integer parameter."""
import struct

BITS = [0x437A0000, 0x3F800000, 0x40A00000, 0x3F000000, 0x3A83126F, 0x41200000, 0, 0x7F800000, 0x12345678, 0x3DCCCCCD, 0x4B189680, 0x38D1B717, 0x477FFF00, 0x3F8CCCCD, 0x42C80000, 0x3E99999A]
FLAGS = [["-mgp32"], ["-mabi=32"], ["-mips2"], ["-meb"], ["-mips3"], ["-mgp32", "-mabi=eabi"], [], ["-meb", "-msoft-float"]]


def literal(rng, bits):
    t = rng.choice([hex(bits), str(bits), hex(bits).upper().replace("0X", "0x"), f"{hex(bits)}U", f"(short){hex(bits)}", "010"])
    return t


def variants_args(rng):
    callee = rng.choice(["g", "func_80001000", "setspeed"])
    params = rng.choice([["s32", "s32"], ["s32", "u32 b"], ["s32 a", "f32 b"], ["f32", "s32"], ["s32"], ["int a", "unsigned c"], ["s32", "s32", "s32"], ["s32", "..."], ["s32", "double d"], ["const int a", "s32"], []])
    proto = f"void {callee}({', '.join(params)});"
    if rng.random() < .1:
        proto = proto.replace("void", "extern void")
    n = len(params) or rng.randint(1, 3)
    calls = []
    same = rng.choice([BITS[0], BITS[1], BITS[2], BITS[3]])
    for _ in range(rng.randint(1, 3)):
        args = [str(rng.randint(0, 5)) if i == 0 else (literal(rng, same if rng.random() < .8 else rng.choice(BITS)) if rng.random() < .93 else "x") for i in range(n)]
        if len(params) == 1 and rng.random() < .5:
            args = [literal(rng, same)]
        if rng.random() < .05:
            args.append("9")
        calls.append(f"    {callee}({', '.join(args)});")
    name = rng.choice(["f", "f", "f", callee])
    src = f"{proto}\nvoid {name}(void)\n{{\n" + "\n".join(calls) + "\n}\n"
    if rng.random() < .15:
        src = src.replace(proto, proto + "\n" + proto.replace("void", "int"))
    header = rng.choice(["", "", f"void {callee}(s32 a);", "void other(int);"])
    return [src, rng.choice(["f"] * 12 + ["nope"]), header, rng.choice(["mips"] * 12 + ["arm"]), rng.choice(FLAGS)]


def target_args(rng):
    base = variants_args(rng)
    src = base[0]
    bits = rng.choice(BITS)
    import re
    m = re.search(r"\b(\w+)\(", src.split("\n")[2] if len(src.split("\n")) > 2 else "")
    callee = m[1] if m else "g"
    hi = hex(bits >> 16) if rng.random() < .5 else str(bits >> 16)
    target = f"lui $at, {hi}\nmtc1 $at, ${rng.choice(['f12', 'fa0', 'f14'])}\njal {callee}\nnop\n"
    candidate = f"jal {callee}\nlui $a0, {hi}\n" + rng.choice(["nop\n", "", "jr $ra"])
    if rng.random() < .1:
        candidate = candidate.replace("lui", "ori")
    rows = []
    for t in (target.split("\n") if rng.random() < .5 else [target]):
        rows.append(["row", t, ""])
    rows.append(["row", "", candidate if rng.random() < .5 else ""])
    for c in candidate.split("\n"):
        rows.append(["row", "", c])
    return base + [rows]


FUNCTIONS = {"float_bit_argument_repairs.variants": variants_args, "float_bit_argument_repairs.target_variants": target_args}
