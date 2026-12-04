"""Generators for returned_gfx_loop: m2c display-list routines `void *f(void *arg0)` whose commands are written before, inside and after a goto loop
through chained locals, a loop cursor and its reduced-address words pointer (the docstring's shape), with spoilers (a missing word, mismatched steps,
calls in values, a leading-zero literal, an extra use of a chain local, a wrong return)."""
import random

VALUES = ["0xE7000000", "0x111", "0", "0xDA380001", "temp_x | 0x5000000", "(s32) (*(s32 *)var_t0 | 0x5000000)", "0x300000", "arg1", "0xE3000A01", "(s32) arg1"]


def args(rng):
    p = rng.choice(["arg0", "arg0", "gfx"])
    ptr = rng.choice(["void", "void", "u8", "char"])
    hn = rng.choice([1, 2, 2, 3])
    tn = rng.choice([1, 1, 2])
    start = 8 * hn
    # chain: split start into steps of multiples of 8
    steps, left = [], hn
    while left:
        s = rng.randint(1, left)
        steps.append(8 * s)
        left -= s
    names = ["temp_a1", "temp_a2", "temp_a3"][:len(steps) - 1] + ["var_a2"]
    chain, offs, base = [], {p: 0}, p
    for nm, st in zip(names, steps):
        chain.append(f"    {nm} = {base} + {st};")
        offs[nm] = offs.get(base, 0) + st
        base = nm
    cursor = "var_a2"
    bias = rng.choice([-4, -4, -4, -8, 0])
    chain.append(f"    var_a3 = {cursor} {'-' if bias <= 0 else '+'} {abs(bias) if bias else 4};")
    if bias == 0:
        bias = 4
    # head stores: words 0..start
    head = []
    for at in range(0, start, 4):
        cands = [n for n, o in offs.items() if o <= at and n != cursor]
        b = rng.choice(cands) if cands else p
        head.append(f"    M2C_FIELD({b}, s32 *, {at - offs[b]}) = {rng.choice(VALUES)};")
    rng.shuffle(head) if rng.random() < .3 else None
    runs = rng.choice([1, 1, 2])
    loop_body = []
    for _ in range(runs):
        k = rng.choice([1, 1, 2])
        run = []
        for j in range(k):
            run += [f"            var_a3 += 8;", f"            var_a2 += 8;"] if j == 0 else []
        stores = []
        for j in range(k):
            lo = -bias + 8 * j - 8 * 0
            stores.append(f"            M2C_FIELD(var_a3, s32 *, -4) = {rng.choice(VALUES)};")
            stores.append(f"            M2C_FIELD(var_a3, s32 *, 0) = {rng.choice(VALUES)};")
            if j + 1 < k:
                stores += ["            var_a3 += 8;", "            var_a2 += 8;"]
        loop_body.append("        if (*(s32 *)var_t0 != 0) {\n" + "\n".join(run + stores) + "\n        }")
    tail = []
    for j in range(tn):
        tail += [f"    M2C_FIELD(var_a2, s32 *, {8 * j}) = {rng.choice(VALUES)};", f"    M2C_FIELD(var_a2, s32 *, {8 * j + 4}) = {rng.choice(VALUES)};"]
    src = (f"extern s32 D_count;\nextern s32 *D_table;\n\n{ptr} *f({ptr} *{p}) {{\n    char *var_t0;\n"
           + "".join(f"    void *{n};\n" for n in names[:-1]) + "    void *var_a2;\n    void *var_a3;\n    s32 var_v0;\n    s32 temp_x;\n\n"
           + "\n".join(chain) + "\n    var_v0 = 0;\n    var_t0 = D_table;\n" + "\n".join(head)
           + "\nloop_1:\n    if (var_v0 < D_count) {\n" + "\n".join(loop_body) + "\n        var_v0 += 1;\n        var_t0 += 4;\n        goto loop_1;\n    }\n"
           + "\n".join(tail) + f"\n    return var_a2 + {8 * tn};\n}}\n")
    if rng.random() < .15:
        src = src.replace("M2C_FIELD(var_a3, s32 *, 0)", "M2C_FIELD(var_a3, s32 *, 0)", 1)
    for _ in range(rng.choice([0, 0, 0, 1, 1, 2])):
        old, new = rng.choice([
            ("var_a2 += 8;", "var_a2 += 0x10;"), ("var_t0 += 4;", "var_t0 += 4;\n        D_count = var_a2;"), ("= 0x111;", "= g();"), ("return var_a2 + 8;", "return var_a2 + 16;"),
            ("return var_a2 + 8;", "return var_a2 + 4;"), ("var_a3 = var_a2 - 4;", "var_a3 = var_a2 - 08;"), ("void *var_a3;", "void *var_a3;\n    void *var_z;"),
            ("    var_v0 = 0;", "    var_v0 = 0;\n    D_count = arg0;"), ("goto loop_1;", "goto loop_1;\n        return 0;"), ("var_a3 += 8;", "var_a3 += 8;\n            var_a3 += 0;"),
            (", s32 *, 0) =", ", s32 *, 00) ="), ("temp_a1 = arg0 + 8;", "temp_a1 = arg0 + 0x8;"), ("var_a3 -", "var_a3 +"), ("loop_1:", "loop_1:\n    var_v0 += 0;"),
            ("M2C_FIELD(arg0, s32 *, 0)", "M2C_FIELD(arg0, s32 *, 2)"), ("0xE7000000", "~0xE7000000"), ("arg0", "arg9"), ("var_t0", "var_t1"),
        ])
        src = src.replace(old, new, 1)
    return [src, "f" if rng.random() < .97 else "g", rng.choice(["", "", "typedef int s32;"])]


FUNCTIONS = {"returned_gfx_loop.variants": args}
from decomprepair import returned_gfx_loop as _m
WRAPPERS = {"returned_gfx_loop.variants": lambda s, n, h: _m.variants(s, n, h)}
