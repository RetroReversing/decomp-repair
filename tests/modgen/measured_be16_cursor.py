"""Generators for measured_be16_cursor.variants: the m2c big-endian halfword reader, the M2C_FIELD macro and the measured rows."""
from . import common

OBJS = ["arg0", "obj", "dst"]
SRCS = ["arg1", "src", "p"]
NUMS = ["0", "2", "4", "0x4", "0x10", "6", "8UL", "0x8u", "3", "12"]
MACRO = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))"


def ws(rng):
    return rng.choice(["", "", " ", "\n    "])


def body(rng, obj, src, slot, clear):
    w = lambda: ws(rng)
    ret = f"return {src} + 1 + 1;" if rng.random() < .94 else rng.choice([f"return {src} + 2;", f"return {src};"])
    first = f"M2C_FIELD({obj}, s16 *, {slot}) = (s16) (M2C_FIELD({src}, u8 *, 1) | (M2C_FIELD({src}, u8 *, 0) << 8));"
    if rng.random() < .04:
        first = first.replace("<< 8", "<< 9")
    second = f"M2C_FIELD({obj}, s16 *, {clear}) = 0;"
    out = f"{w()}{first}{w()}{second}{w()}{ret}{w()}"
    if rng.random() < .03:
        out = "    // c\n" + out
    return out


def source(rng):
    obj, src = rng.choice(OBJS), rng.choice(SRCS)
    if rng.random() < .04:
        src = obj
    slot, clear = rng.choice(NUMS), rng.choice(NUMS)
    if rng.random() < .6:
        slot, clear = "0x4", "0x2" if rng.random() < .7 else "0x6"
    sig = rng.choice(["void *f(void *%s, void *%s)"] * 14 + ["void *f(void *%s, u8 *%s)", "s32 f(void *%s, void *%s)"]) % (obj, src)
    return f"{sig} {{{body(rng, obj, src, slot, clear)}}}\n", obj, src, slot, clear


def rows(rng, slot, clear, good):
    from decomprepair.integer_repair_support import integer
    s, c = integer(slot), integer(clear)
    target = ["lbu $v1, ($a1)", "addiu $a1, $a1, 1", "lbu $v0, ($a1)", f"sh $zero, {c}($a0)", "sll $v1, $v1, 8", "or $v0, $v0, $v1",
              f"sh $v0, {s}($a0)", "jr $ra", "addiu $v0, $a1, 1"]
    prior = ["lbu $v1, 1($a1)", "lbu $v0, ($a1)", "sll $v1, $v1, 8", "nop"]
    if not good:
        r = rng.random()
        if r < .4:
            target[rng.randrange(len(target))] = rng.choice(["nop", "addiu $v0, $a1, 2"])
        elif r < .6:
            prior[rng.randrange(2)] = "lbu $v1, 2($a1)"
        elif r < .8:
            target.pop()
        else:
            target.insert(rng.randrange(len(target)), "nop")
    if rng.random() < .3:
        target = [t.replace(f"{s}(", f"0x{s:x}(").replace(f"{c}(", f"0x{c:x}(") for t in target]
    n = max(len(target), len(prior))
    out = []
    for k in range(n):
        out.append([rng.choice(["i", ""]), (target[k] if k < len(target) else "") if rng.random() < .97 or k == 3 else "",
                    prior[k] if k < len(prior) else ""])
    if rng.random() < .05:
        out.insert(2, ["i", "", ""])
    return out


def variants(rng):
    src, obj, srcn, slot, clear = source(rng)
    header = rng.choice([MACRO] * 12 + ["", MACRO + "\n" + MACRO, "#define M2C_FIELD(a, b, c) x", MACRO + "\n#define " + rng.choice([obj, srcn]) + " 1",
                                         "typedef volatile u8 vu; typedef volatile s16 vs;", "// " + MACRO])
    if rng.random() < .05:
        header += "\nint f(int);"
    return [src, "f", header, rows(rng, slot, clear, rng.random() < .85)]


FUNCTIONS = {"measured_be16_cursor.variants": variants}
