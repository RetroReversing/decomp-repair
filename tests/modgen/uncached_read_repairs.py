"""Generators for uncached_read_repairs (tests/module_diff.py): a measured uncached-read listing, mutated, and its C draft.

`resolve` (a callable or None) travels as a table of [symbol, address] pairs or `none`; WRAPPERS runs the Python with `dict(table).get`."""
from decomprepair import uncached_read_repairs as module
from . import common


def listing(rng):
    reg = rng.choice(["$s0", "$s1", "$s3", "$16", "$17"])
    out = rng.choice(["$s2", "$s1", "$s4", "$18"])
    if rng.random() < .02:
        out = reg
    delay = rng.choice(["nop"] * 4 + [f"addu {out}, $a1, $zero", f"move {out}, $a1"] * 2 + [f"move {out}, $a1, $zero", "move $s5, $a1"])
    callee = rng.choice(["osPiRawStartDma", "func_80001000", "helper"])
    value = rng.choice(["$v1"] * 6 + ["$t0", "$zero", "$v0", "$3"])
    L = []
    mv0 = rng.choice([f"addu {reg}, $a0, $zero", f"move {reg}, $a0"] * 5 + [f"move {reg}, $a2"])
    mv1 = rng.choice([f"addu {out}, $a1, $zero", f"move {out}, $a1"])
    if delay == "nop":
        L += [mv0, mv1]
    else:
        L += [mv0, "sw $ra, 20($sp)"]
        if rng.random() < .1:
            L.insert(1, "bnez $a1, .L9")
    if rng.random() < .05:
        L.append(mv0)
    L += [f"jal {callee}", delay, "bnez $v0, .L80001234", "addiu $v0, $zero, -1",
          "lui $v0, %hi(D_A0000000)", f"or $v0, {reg}, $v0", f"lw {value}, %lo(D_A0000000)($v0)",
          rng.choice(["addu $v0, $zero, $zero", "move $v0, $zero"]), f"sw {value}, {rng.choice(['0x0', '0', ''])}({out})", ".L80001234:", "jr $ra"]
    if rng.random() < .03:
        L[rng.randrange(len(L))] = "nop"
    if rng.random() < .2:
        L = [f"/* {i:04X} {0x80000000 + 4 * i:08X} 00000000 */ {l}" if rng.random() < .5 else l + rng.choice([" # c", "  ", ""]) for i, l in enumerate(L)]
    return "\n".join(L) + rng.choice(["", "\n"]), callee, out, reg


def source(rng, callee):
    status = rng.choice(["status", "ret"])
    addr, out = rng.choice([("arg0", "arg1")] * 3 + [("a", "b"), ("arg1", "arg0")])
    sig = rng.choice([f"s32 func_80001234(s32 {addr}, s32 *{out})"] * 4 + [f"s32 func_80001234(s32 {addr}, s32 * {out})", f"s32 func_80001234(s32 {addr}, s32 {out})"])
    load = rng.choice([f"*(s32 *)({addr} | 0xA0000000)", f"*({addr} | (s32) &D_A0000000)", f"*(s32 *)({addr} | 0xA0000000U)", f"*({addr} | 0xA0000000)"])
    callee2 = callee if rng.random() < .95 else "other"
    pre = rng.choice(["", "    if (g() != 0) {\n        return 1;\n    }\n", "    x = 1;\n"])
    body = f"    {status} = -1;\n    if ({callee2}() == 0) {{\n        {status} = 0;\n        *{out} = {load};\n    }}\n    return {status};\n"
    decl = rng.choice([f"    s32 {status};\n"] * 8 + [f"    u32 {status};\n", ""])
    if rng.random() < .1:
        pre += f"    use({status});\n"
    src = f"{sig} {{\n{decl}{pre}{body}}}\n"
    if rng.random() < .9:
        src = "extern u8 D_A0000000;\n" + src
    return src


def variants(rng):
    asm, callee, out, reg = listing(rng)
    table = [["D_A0000000", rng.choice([0xA0000000] * 8 + [0x1000, 0x80000000])], ["D_80000000", 0x80000000]] if rng.random() < .8 else None
    return [source(rng, callee), "func_80001234" if rng.random() < .96 else "missing", asm, table]


def applies(rng):
    return [listing(rng)[0]]


FUNCTIONS = {"uncached_read_repairs.rewrite": variants, "uncached_read_repairs.applies": applies}
WRAPPERS = {"uncached_read_repairs.rewrite": lambda src, name, asm, table: module.rewrite(src, name, asm, None if table is None else dict(map(tuple, table)).get)}
