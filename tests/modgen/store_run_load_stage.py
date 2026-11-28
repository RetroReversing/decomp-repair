"""Generators for store_run_load_stage (tests/module_diff.py): runs of `M2C_FIELD(p, T *, OFF) = value;` ending in a load from another base."""
from . import common

NAME = "func_80001000"


def field(base, ty, off):
    return f"M2C_FIELD({base}, {ty} *, {off})"


def block(rng, indent):
    p = rng.choice(["p", "q"])
    lines = []
    if rng.random() < .5:
        lines.append(f"do {{ {field(p, 's32', '0x80')} = (s32) {field('a', 's32', '0x80')}; }} while (0);")
    for off in rng.sample(["0x7A", "0x74", "0x70", "0x6A", "8", "0x10"], rng.randint(1, 4)):
        v = rng.choice(["2", "temp", "0x10", "-1", "(s16) x", "1.5f", "f(1)", "x++"])
        lines.append(f"{field(p, rng.choice(['s8', 's16', 'u8', 'f32']), off)} = {v};")
    ty = rng.choice(["u16", "s32", "f32", "u8"])
    off = rng.choice(["0x6A", "0x6a", "8", "0x80", "010" if rng.random() < .03 else "0x10"])
    pre = rng.choice([f"(s16) ({field('a', ty, off)} - 2)", f"{field('a', ty, off)}", f"{field(p, ty, off)} + 1", f"({field('a', ty, off)} + {field('b', ty, off)})", f"g({field('a', ty, off)})", f"{field('a', 'const ' + ty, off)}"])
    lines.append(f"{field(p, rng.choice(['s16', 'u16', 's32']), rng.choice(['0x6A', '0x68', '0x7A']))} = {pre};")
    return "".join(f"{indent}{l}\n" for l in lines)


def variants(rng):
    name = NAME
    body = block(rng, "    ")
    if rng.random() < .4:
        body += "    if (c) {\n" + block(rng, "        ") + "    }\n"
    if rng.random() < .1:
        body += "    temp_load2 = 0;\n"
    if rng.random() < .05:
        body += "    {\n"
    src = "void %s(void) {\n%s}\n" % (name, body)
    if rng.random() < .1:
        src += common.c_text(rng, 3)
    return [src, name if rng.random() < .96 else "zz"]


FUNCTIONS = {"store_run_load_stage.variants": variants}
