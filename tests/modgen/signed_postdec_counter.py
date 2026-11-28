"""Generators for signed_postdec_counter (tests/module_diff.py): unsigned counters tested by postdecrement, varied."""
from . import common

TYPES = ["u32", "unsigned", "unsigned int", "unsigned  int", "s32", "int", "u16", "u32", "u32", "u32"]
USES = ["n-- != 0", "n-- == 0", "(n--)", "n != 0", "n-- != 1", "n -- != 0", "n--!=0"]
EXTRA = ["x + 1", "y", "x", "3", "x - n", "n + 1", "n ? 1 : 0", "n < 100", "n > 1", "n <= 3", "n >= 0", "n / 2", "n % 4", "n >> 1", "n << 1", "g(&n)", "x & n", "x && n", "100 > n", "x < n", "x >= n",
         "&n & 1", "n & 1", "n >>= 1", "a = n"]


def variants(rng):
    decls = [f"    {rng.choice(TYPES)} {n};" for n in rng.sample(["n", "a", "m"], rng.randint(1, 3))]
    if "n" not in "".join(decls):
        decls.append(f"    {rng.choice(TYPES)} n;")
    stmts = []
    for _ in range(rng.randint(1, 3)):
        u = rng.choice(USES)
        stmts.append(rng.choice([f"    if ({u}) {{ do {{ a = *in++; }} while ({u}); }}", f"    while ({u}) {{ a = 1; }}", f"    if ({u} && {rng.choice(EXTRA)}) a = 2;"]))
    if rng.random() < .3:
        stmts.append(f"    use({rng.choice(EXTRA)});")  # an ordering or address of n makes the counter keep its sign
    body = "\n".join(decls + stmts)
    if rng.random() < .1:
        body = "    volatile int q;\n" + body
    if rng.random() < .1:
        body = body.replace("    ", "    { ", 1) + " }"
    if rng.random() < .1:
        body += "\n" + common.c_text(rng, 5)
    src = "void f(u8 *out, u32 *in) {\n" + body + "\n}\n"
    header = rng.choice([""] * 4 + ["typedef unsigned int u32;", "typedef unsigned long u32;", "typedef int u32;", "typedef signed int s32;\ntypedef unsigned int u32;"])
    return [src, rng.choice(["f"] * 9 + ["missing"]), header]


FUNCTIONS = {"signed_postdec_counter.variants": variants}
