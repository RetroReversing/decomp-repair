"""Generators for unknown32_float_repairs: m2c output with M2C_UNK32 fields and assembly with float loads/stores at matching or other offsets."""
from . import common

NAMES = ["func_80001234", "foo", "bar"]
OFFS = ["0x0", "0x4", "0x8", "0xC", "12", "4", "16", "0x10", "00", "0x4", "0x8", "0xC"]


def source(rng, name):
    lines = []
    for _ in range(rng.randint(0, 4)):
        off = rng.choice(OFFS)
        k = rng.random()
        if k < .6:
            lines.append(f"    temp_v0 = M2C_FIELD(arg0, M2C_UNK32 *, {off});")
        elif k < .75:
            lines.append(f"    /* M2C_UNK32 *, {off}) */")
        elif k < .85:
            lines.append(f"    M2C_FIELD(arg0, M2C_UNK32*,{off}) = temp_v0;")
        else:
            lines.append("    " + common.c_text(rng, 4))
    head = rng.choice(["void", "s32"]) + " " + name + "(void *arg0)"
    decl = "    M2C_UNK32 temp_v0;\n" if rng.random() < .7 else ""
    pre = rng.choice(["", "typedef int M2C_UNK32;\n"]) if rng.random() < .3 else ""
    text = f"{pre}{head} {{\n{decl}" + "\n".join(lines) + "\n}\n"
    return text if rng.random() < .95 else text.replace("{", "", 1)


def asm(rng):
    out = []
    for _ in range(rng.randint(1, 3)):
        off = rng.choice(["0x0", "0x4", "0x8", "0xc", "0xC", "12", "4", "-4", "-0x10", "16", "0x10", "0x4", "0x8"] + (["010"] if rng.random() < .03 else []))
        op = rng.choice(["lwc1", "swc1", "lw", "sw", "lwc1", "swc1"])
        out.append(f"/* 1234 */ {op} $f0, {off}($a0)" if rng.random() < .5 else f"{op} $f{rng.randint(0, 9)}, {off}($v0)")
    return "\n".join(out)


def args(rng):
    name = rng.choice(NAMES)
    return [source(rng, name if rng.random() < .9 else "other"), name, asm(rng) if rng.random() < .93 else ""]


FUNCTIONS = {"unknown32_float_repairs.variants": args}
