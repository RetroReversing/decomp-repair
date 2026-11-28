"""Generators for float_bit_argument_repairs (tests/module_diff.py): calls passing a float's bits to an integer parameter."""
import struct

BITS = [0x437A0000, 0x3F800000, 0x40A00000, 0x3F000000, 0x3A83126F, 0x41200000, 0, 0x7F800000, 0x12345678, 0x3DCCCCCD, 0x4B189680, 0x38D1B717, 0x477FFF00, 0x3F8CCCCD, 0x42C80000, 0x3E99999A]
FLAGS = [["-mgp32"], ["-mabi=32"], ["-mips2"], ["-meb"], ["-mips3"], ["-mgp32", "-mabi=eabi"], [], ["-meb", "-msoft-float"]]


def literal(rng, bits):
    t = rng.choice([hex(bits), str(bits), hex(bits).upper().replace("0X", "0x"), f"{hex(bits)}U", f"(short){hex(bits)}", "0x10"])
    return t if rng.random() > .02 else "010"


def variants_args(rng):
    callee = rng.choice(["g", "func_80001000", "setspeed"])
    params = rng.choice([["s32", "s32"]] * 3 + [["s32", "u32 b"]] * 2 + [["s32"]] * 2 + [["int a", "unsigned c"], ["s32 a", "f32 b"], ["f32", "s32"], ["s32", "s32", "s32"], ["s32", "..."], ["s32", "double d"], ["const int a", "s32"], []] * 1)
    proto = f"void {callee}({', '.join(params)});"
    if rng.random() < .1:
        proto = proto.replace("void", "extern void")
    n = len(params) or rng.randint(1, 3)
    calls = []
    same = rng.choice([BITS[0], BITS[1], BITS[2], BITS[3], BITS[4], BITS[5], BITS[9], BITS[10], BITS[11]])
    for _ in range(rng.randint(1, 3)):
        args = [str(rng.randint(0, 5)) if i == 0 else (literal(rng, same if rng.random() < .95 else rng.choice(BITS)) if rng.random() < .97 else "x") for i in range(n)]
        if len(params) == 1 and rng.random() < .5:
            args = [literal(rng, same)]
        if rng.random() < .05:
            args.append("9")
        calls.append(f"    {callee}({', '.join(args)});")
    name = rng.choice(["f", "f", "f", callee])
    src = f"{proto}\nvoid {name}(void)\n{{\n" + "\n".join(calls) + "\n}\n"
    if rng.random() < .05:
        src = src.replace(proto, proto + "\n" + proto.replace("void", "int"))
    header = rng.choice(["", "", "", "", "", "", f"void {callee}(s32 a);", "void other(int);"])
    return [src, rng.choice(["f"] * 12 + ["nope"]), header, rng.choice(["mips"] * 20 + ["arm"]), rng.choice(FLAGS[:4] * 4 + FLAGS)]


def target_args(rng):
    callee = rng.choice(["g", "func_80001000", "setspeed"])
    hi_bits = rng.choice([0x437A, 0x3F80, 0x40A0, 0x3F00, 0x4120, 0x42C8, 0x7F80, 0x0001])
    bits = hi_bits << 16
    lit = rng.choice([hex(bits), str(bits)])
    n = rng.choice([1, 1, 2])
    proto = f"void {callee}({'s32' if n == 1 else 's32, s32'});"
    args = ", ".join([lit] if n == 1 else ["1", lit])
    src = f"{proto}\nvoid f(void)\n{{\n    {callee}({args});\n}}\n"
    hi = rng.choice([hex(hi_bits), str(hi_bits)])
    target = [f"lui $at, {hi}", f"mtc1 $at, ${rng.choice(['f12', 'fa0', 'f14'])}", f"jal {callee}", "nop"]
    candidate = [f"jal {callee}", f"lui $a0, {hi}", rng.choice(["nop", "jr $ra"])]
    if rng.random() < .1:
        candidate[1] = candidate[1].replace("lui", "ori")
    if rng.random() < .1:
        target.pop(rng.randrange(3))
    rows = [["row", t, ""] for t in target] + [["row", "", c] for c in candidate]
    rng.shuffle(rows) if rng.random() < .05 else None
    flags = rng.choice([["-mgp32"], ["-mabi=32"], ["-meb"], ["-mgp32", "-msoft-float"], ["-mips3"]])
    return [src, "f", rng.choice(["", "", f"void {callee}(s32 a);"]), "mips", flags, rows]


FUNCTIONS = {"float_bit_argument_repairs.variants": variants_args, "float_bit_argument_repairs.target_variants": target_args}
