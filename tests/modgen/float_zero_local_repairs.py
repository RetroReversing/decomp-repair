"""Generators for float_zero_local_repairs (tests/module_diff.py): float zero stores, with assembly holding `mtc1 $zero` and stack swc1 rows."""
from .wave5_l_common import wrap, noise

NAME = "func_80001234"


def asm(rng, loop=False):
    rows = []
    if rng.random() < .9:
        rows.append("mtc1 $zero, $f%d" % (0 if loop else rng.choice([0, 2])))
    if loop:
        reg = "$f0"
        base = rng.choice([0x20, 0x30, 16])
        rows[:0] = ["mtc1 $zero, $f0"] if "mtc1 $zero, $f0" not in rows else []
        for _ in range(rng.randint(3, 4)):
            for s in (0, 4, 8):
                off = base + s
                rows.append("swc1 %s, %s($sp)" % (rng.choice([reg] * 9 + ["$f2"]), hex(off) if rng.random() < .7 else str(off)))
    rows += [rng.choice(["lw $v0, 0($a0)", "nop", "/* 1 2 */ swc1 $f0, 0x1c($sp)", "swc1 $f0, 010($sp)" if rng.random() < .04 else "nop"]) for _ in range(rng.randint(0, 3))]
    rng.shuffle(rows)
    return "\n".join(rows) if rng.random() < .97 else ""


def make(rng):
    body = ["    f32 *v;", "    f32 x;"]
    for _ in range(rng.randint(1, 4)):
        body.append("    " + rng.choice(["v[0] = 0.0f;", "x = 0.0;", "x = 0.0f ;", "x = 1.0f;", "v->y = 0;", "x == 0.0f;", "x=0.0f;"]))
    body += noise(rng, rng.randint(0, 2))
    if rng.random() < .1:
        body.append("    y = __repair_fzero;")
    return [wrap(rng, NAME, "\n".join(body)), NAME if rng.random() < .95 else "other", asm(rng)]


def make_loop(rng):
    z = rng.choice(["zero", "z", "__repair_loop_fzero"])
    arr = rng.choice(["vec", "a"])
    body = ["    f32 %s[%s];" % (arr, rng.choice(["3", "4", "2", "12"])), "    s32 i;"]
    if rng.random() < .1:
        body.append("    f32 %s[3];" % arr)
    gap = rng.choice(["\n        ", " ", "\n"])
    inner = "%sf32 %s = 0.0f;%s%s[2] = %s;%s%s[1] = %s;%s%s[0] = %s;" % (rng.choice(["", "register "]), z, gap, arr, z, gap, arr, z, gap, arr, z)
    inner = inner.replace("f32 " + z, rng.choice(["f32 ", "float "]) + z, 1)
    loop = ["    do {%s{ %s }" % (gap, inner)]
    for _ in range(rng.randint(1, 4)):
        loop.append("        %s[2] = 0.0f; %s[1] = 0.0f; %s[0] = 0.0f;" % (arr, arr, arr))
    if rng.random() < .1:
        loop.append("lbl:")
    loop.append("    } while (i < 3);")
    body += loop
    body += noise(rng, rng.randint(0, 1))
    hdr = rng.choice(["", "", "extern f32 __repair_loop_fzero;"])
    return [wrap(rng, NAME, "\n".join(body)), NAME if rng.random() < .95 else "other", asm(rng, True), hdr]


FUNCTIONS = {"float_zero_local_repairs.variants": make, "float_zero_local_repairs.loop_variants": make_loop}
