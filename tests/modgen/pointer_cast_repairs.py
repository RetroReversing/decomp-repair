"""Generators for pointer_cast_repairs (tests/module_diff.py): functions that cast a declared pointer to an integer more than once."""
from . import common

PTRS = ["p", "q", "buf", "dst", "next"]
TYPES = ["s32", "u32", "int", "unsigned int", "unsigned  int", "s16"]
DECLS = ["void *{}", "char *{}", "u8 *{}", "s16 * {}", "unsigned char *{}", "unsigned short* {}", "float *{}", "int *{}"]


def cast(rng, ptr, typ):
    ex = rng.choice([ptr, ptr, ptr, f"obj->{ptr}", f"a -> b -> {ptr}", f"{ptr}[0]", f"{ptr}->x"]) if rng.random() < .3 else ptr
    t = f"({typ})" if rng.random() < .8 else f"( {typ} )"
    tail = rng.choice([";", " + 1;", ")", "[0];", ".x;", "++;", " (", "->y;", " - 4;"] if rng.random() < .25 else [";", " + 1;", " & 3;", ", 1);"])
    return f"{t}{ex}{tail}", ex


def source(rng):
    ptrs = rng.sample(PTRS, rng.randint(1, 3))
    params = ", ".join(rng.choice(DECLS).format(p) for p in ptrs)
    if rng.random() < .1:
        params += ", " + rng.choice(DECLS).format(ptrs[0])
    typ = rng.choice(TYPES[:4] * 3 + TYPES)
    lines = [f"int f({params})", "{"]
    if rng.random() < .1:
        lines.append(rng.choice(["#define X 1", "volatile int v;", "int __repair_pointer_bits;"]))
    for _ in range(rng.randint(1, 5)):
        p = rng.choice(ptrs + ["z"] * (1 if rng.random() < .3 else 0))
        c, _ = cast(rng, p, typ if rng.random() < .8 else rng.choice(TYPES))
        lines.append("    " + rng.choice(["x = ", "return ", "y += ", "foo("]) + c)
        if rng.random() < .2:
            lines.append(common.c_text(rng, 3))
    lines.append("}")
    return "\n".join(lines)


def variants(rng):
    return [source(rng), rng.choice(["f"] * 19 + ["g"]), rng.choice(["mips"] * 5 + ["ppc", "x86", "arm", "thumb", "sh"])]


FUNCTIONS = {"pointer_cast_repairs.variants": variants}
