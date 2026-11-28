"""Generators for measured_parameter_clock_load (tests/module_diff.py): the measured rows and a function with the m2c expansion."""
from . import common


def num(rng, v):
    return rng.choice([str(v), hex(v), hex(v), "0x%X" % v]) if rng.random() < .97 else rng.choice(["0%d" % v, "00", "0"])


def variants(rng):
    unit, clock, delay, kind, field = (rng.choice([4, 8, 0x1c, 0x20]), rng.choice([0x10, 0x14, 0xc]), rng.choice([0x30, 0x34]),
                                       rng.choice([1, 2, 5]), rng.choice([0x1a, 0x1c]))
    tl = [f"lw $v0, {num(rng, unit)}($s1)", f"lw $v1, {num(rng, clock)}($a0)", f"lw $a2, {num(rng, delay)}($v0)", "move $a1, $s3",
          f"addiu $v0, $zero, {num(rng, kind)}", f"sh $v0, {num(rng, field)}($s0)"]
    cl = [tl[0], tl[2], tl[3], tl[4], tl[5], f"lw $v1, {num(rng, clock)}($a0)"]
    if rng.random() < .1:
        cl[rng.randrange(6)] = rng.choice(["nop", "lw $v1, 99($a0)"])
    if rng.random() < .08:
        tl[1] = f"lw $v1, {clock + 4}($a0)"
    rows = [(" ", " ".join(["", l, ""]) if rng.random() < .1 else l, "") for l in tl]
    rows = [(" ", l, "") for l in tl] + [(" ", "", l) for l in cl]
    if rng.random() < .3:
        rows = [(" ", l, c) for l, c in zip(tl + [""] * 3, cl + tl[:3] * 0 + [""] * 3)]
        rows += [(" ", "", l) for l in cl[len(tl):]]
    voice, owner, param, dv = rng.sample(["a0", "a1", "voice", "owner", "p", "delay"], 4)
    if rng.random() < .05:
        owner = voice
    fm = lambda o, t, n: f"M2C_FIELD({o}, {t}, {n})"
    st = lambda v: rng.choice([hex(v), str(v)])
    u = unit if rng.random() < .9 else unit + 4
    stmt = (f"{dv} = {fm(fm(voice, 'void **', st(u)), 's32 *', st(delay))};\n    {fm(param, 's16 *', st(field))} = {st(kind)};\n    "
            f"{fm(param, 's32 *', '0x10')} = (s32) ({fm(owner, 's32 *', st(clock))} + {dv});")
    decl = f"s32 {dv};" if rng.random() < .93 else ""
    if rng.random() < .1:
        stmt = rng.choice(["/* c */ ", "// c\n    ", ""]) + stmt + rng.choice(["", f"\n    {stmt}"])
    body = f"    {decl}\n    {stmt}"
    if rng.random() < .1:
        body += rng.choice(["\n    volatile s32 q;", "\n    asm(\"nop\");", "\n" + common.c_text(rng, 3)])
    sig = f"void func_80001234(void *{voice}, void *{owner}, void *{param}) {{" if rng.random() < .9 else "void func_80001234(s32 a) {"
    header = rng.choice(["", "", "#define a0 1", "extern s32 __repair_clock;", f"#define {dv} 1"])
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [sig + "\n" + body + "\n}\n", name, header, [tuple(r) for r in rows]]


FUNCTIONS = {"measured_parameter_clock_load.variants": variants}
