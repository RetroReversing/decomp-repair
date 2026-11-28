"""Generators for rmw_result_local (tests/module_diff.py): m2c-style switch arms updating a word through a mask."""
from . import common


def arm(rng, k):
    var = rng.choice(["var_a0", "var_a0", "var_v1"])
    ld = rng.choice(["temp = *(u32 *)(p + 0x5C);", "temp = *(u32 *)(p + 0x5C);", "temp = (u32) *(s32 *)(p + 4);", "temp = x;", "temp = (*(u32 *)p);"])
    mask = rng.choice(["0xFF81FFFF", "0xFFu", "255", "0x00FF", "MASK"])
    store = rng.choice([f"*(u32 *)(p + 0x5C) = (u32)((temp & {mask}) | (x << 4));", f"*(u32 *)(p + 0x5C) = ((temp & {mask}) | (x << 4));",
                        f"*(s32 *)(p+8) = (int) ((temp & {mask}) | 0x10);", f"*(u32 *)(p + 0x5C) = (temp & {mask}) | y;",
                        f"*(u32 *)(p + 0x5C) = (temp  &  {mask})|(a | var_a0);", f"*(u16 *)p = ((temp & {mask}) | ({var} + 1));"])
    lines = [ld] if rng.random() < .85 else []
    if rng.random() < .3:
        lines.append(rng.choice(["x = 2;", "foo();", "var_a0 = 7;"]))
    lines.append(store)
    return "\n".join("        " + l for l in lines)


def variants(rng):
    names = ["var_a0", "var_v1", "temp", "x"]
    decls = [rng.choice(["    s32 var_a0;", "    u32 var_a0;", "    unsigned int var_a0;", "    register s32 var_a0;", "    s32 var_a0 = 1;"]),
             rng.choice(["    u32 temp;", "    s32 temp;", "    u8 temp;"]), "    s32 var_v1;"]
    if rng.random() < .2:
        decls.pop(0)
    body = []
    for _ in range(rng.randint(2, 7)):
        body.append(rng.choice(["        var_a0 = 3;", "        var_a0 = foo(1);", "    var_a0 = x;", "        var_v1 = 2;", "  var_a0 == 4;"]))
    arms = [arm(rng, i) for i in range(rng.randint(1, 3))]
    chunks = body + arms
    rng.shuffle(chunks)
    if rng.random() < .2:
        chunks.append(common.c_text(rng, 5))
    close = rng.choice(["}\n", "}\n", "}"])
    text = "void func_80001000(s32 p) {\n" + "\n".join(decls) + "\n" + "\n".join(chunks) + "\n" + close
    if rng.random() < .1:
        text = text.replace("temp", "#if 1\ntemp", 1)
    return [text, rng.choice(["func_80001000"] * 9 + ["zz"])]


FUNCTIONS = {"rmw_result_local.variants": variants}
