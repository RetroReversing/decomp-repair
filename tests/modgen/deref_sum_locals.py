"""Generators for deref_sum_locals: nested `(char *)((base + (i * 2)))` field reads and `((u16 (*)[0x1]) base)[i][0xde]` grids in statements."""
NAME = "func_80001234"
SUMS = ["((base + (i * 2)))", "(base + (i * 8))", "((base + (var_s1 * 0x10)))", "(base + i)", "(base + (i * 2) + 4)", "((tbl + (idx * 4)))", "(foo(1) + (i * 2))", "(base + (i * 010))"]
GRIDS = ["((u16 (*)[0x1]) base)[i][0xde]", "((s32 (*)[0x4]) tbl)[idx][0x10]", "((f32 (*)[2]) base)[i][3]", "((u8 (*)[0x1]) base)[i][0x1]",
         "((u16 (*)[0x1]) base)[i + 1][0xde]"]


def statement(rng):
    kind = rng.random()
    if kind < .01:
        site = "((s16 (*)[0x1]) base)[i][010]"
    elif kind < .5:
        site = f"(*(s16 *)((char *){rng.choice(SUMS)} + 0x1BC))"
    elif kind < .6:
        site = f"*(u8 *)((char *){rng.choice(SUMS)} + 4)"
    else:
        site = rng.choice(GRIDS)
    return rng.choice([f"    if ({site} < limit[i * 2]) {{\n        x = 1;\n    }}\n", f"    x = {site};\n", f"    foo({site}, {site});\n",
                       f"    for (i = 0; {site} < 3; i++) {{\n        x = 2;\n    }}\n", f"    else x = {site};\n", f"    return {site};\n",
                       f"    x = {site} + {site};\n"])


def args(rng):
    body = "".join(statement(rng) for _ in range(rng.randint(1, 4)))
    extra = rng.choice([""] * 12 + ["#define Z 1\n", "    volatile int v;\n"])
    src = f"void {NAME}(s32 i) {{\n    s32 x;\n{extra}{body}}}\n"
    return [src, rng.choice([NAME] * 15 + ["zz"])]


FUNCTIONS = {"deref_sum_locals.variants": args}
