"""Generators for call_result_carrier_reuse: m2c's sum, bias, call-result carriers (the module's own test shape)."""
from . import common

TYPES = ["s32", "s16", "u32", "u16", "s8", "float", "u8"]


def variants(rng):
    root, carrier, result, other = "temp_s3", "bias", "temp_s3_2", "temp_s0"
    rt = rng.choice(["u32", "s32", "s16", "u16", "u32", "float"])
    ct = rng.choice(["s32", "s32", "s16"])
    rest = rng.choice(["s16", "s16", "s32", "u8", "u16"])
    decl = [f"    {rest} {result};", f"    s32 {other};", f"    {rt} {root};", f"    {ct} {carrier};"]
    rng.shuffle(decl)
    if rng.random() < .1:
        decl.append("    s32 temp_s3_3;")
    bias = rng.choice([f"{carrier} = (s32) ({root} + ({root} >> 0x1F));", f"{carrier} = ({root} + ({root} >> 31));",
                       f"{carrier} = {root} + 1;", f"{carrier} = (s32) ({root} + ({root} >> 0x1F)) + {other};"])
    args = rng.choice([f"0x100, {carrier} >> 1", f"0x100, {carrier}", f"{carrier} >> 1", f"1, 2", f"{carrier} >> 1, {carrier}"])
    body = [f"    {root} = ((*(s16 *)((s8 *)arg2 + 0)) + (*(s16 *)((s8 *)arg2 + 4))) - D;",
            f"    {bias}" if False else f"    {bias}",
            f"    {other} = (s32) ((*(s16 *)((s8 *)arg2 + 2)) - D) / 2;",
            f"    {result} = f({args});",
            f"    sp10[0] = f(0x100, {other});",
            rng.choice([f"    sp10[1] = -{result};", f"    sp10[1] = {result};", f"    {result} = 1;", f"    h({root});"]),
            "    h(sp10);"]
    if rng.random() < .25:
        body.insert(rng.randint(0, 6), f"    {rng.choice([root, carrier, other])} = 2;")
    if rng.random() < .1:
        body.insert(3, "    asm(\"nop\");")
    proto = rng.choice(["s16 f(s32, s32);", "u8 f(s32, s32);", "extern short f(s32, s32);", "s32 f(s32, s32);", ""])
    src = proto + "\nextern s32 D;\nvoid g(void *arg2) {\n    s16 sp10[3];\n" + "\n".join(decl) + "\n\n" + "\n".join(body) + "\n}\n"
    if rng.random() < .05:
        src += common.c_text(rng, 4)
    return [src, rng.choice(["g"] * 12 + ["h"])]


FUNCTIONS = {"call_result_carrier_reuse.variants": variants}
