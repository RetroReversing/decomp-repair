"""Generators for unaligned_word_memcpy (tests/module_diff.py): m2c unaligned word copies in assorted address shapes."""
from .wave5_l_common import wrap, noise

NAME = "func_80001234"
LHS = ["*(s32 *)(temp + D_80072A30)", "*(u32 *)(arg0)", "*(s32 *)arg0", "M2C_FIELD(arg0, s32 *, 0x10)", "M2C_FIELD(a + b, u32 *, 4)",
       "D_80072A30", "D_arr", "D_other", "*(s32 *)(x) + 1", "*(int *)((a) + (b))", "*(s16 *)arg0", "M2C_FIELD(arg0, s32 *, -8)"]
RHS = ["D_8000429C", "D_arr", "*(s32 *)(src + 4)", "M2C_FIELD(arg1, s32 *, 0)", "D_other", "foo(1)", "*(u32 *)arg1", "unknown"]


def make(rng):
    pre = ["extern s32 D_8000429C;", "extern s32 D_80072A30;", "extern char D_arr[8];"]
    rng.shuffle(pre)
    body = ["    s32 temp;"]
    for _ in range(rng.randint(1, 3)):
        mark = rng.choice(["M2C_UNALIGNED32", "M2C_UNALIGNED32", "M2C_UNALIGNED16"])
        sp = rng.choice(["", " ", "  "])
        body.append("    %s =%s%s(%s)%s;" % (rng.choice(LHS), sp, mark, rng.choice(RHS), rng.choice(["", " "])))
        body += noise(rng, rng.randint(0, 1))
    src = wrap(rng, NAME, "\n".join(body), pre="\n".join(pre[:rng.randint(0, 3)]) + "\n")
    return [src, NAME if rng.random() < .95 else "other"]


FUNCTIONS = {"unaligned_word_memcpy.variants": make}
