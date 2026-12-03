"""Generators for aligned_stack_read (tests/module_diff.py): KMC assembly with an aligned stack buffer and the m2c drafts of it."""
from .common import mutate


def _asm(rng):
    shift = rng.choice([4] * 12 + [3, 5, 6])
    inp = rng.choice(["$s3", "$s3", "$s4"])
    cur = "$s2" if rng.random() < .97 else "$s3"
    addr = rng.choice([39] * 10 + [40, 23, 71, 12])
    frame = rng.choice([72] * 10 + [40, 100])
    islot = rng.choice([60] * 10 + [24])
    cslot = islot - 4 if rng.random() < .95 else islot - 8
    rslot = islot + 4 if rng.random() < .95 else islot + 8
    length = rng.choice([4] * 8 + [8, 40, 0x1f])
    off = rng.choice([2] * 10 + [4, 0, 3])
    mv = lambda d, s: rng.choice([f"move {d}, {s}", f"addu {d}, {s}, $zero"])
    lines = [f"addiu $sp, $sp, -{frame}", f"sw {inp}, {islot}($sp)", mv(inp, "$a0"), f"sw {cur}, {cslot}($sp)",
             f"addiu {cur}, $sp, {addr}", f"srl {cur}, {cur}, {shift}", f"sll {cur}, {cur}, {shift if rng.random() < .93 else shift + 1}",
             mv("$a1", cur), f"sw $ra, {rslot}($sp)", "jal fetch", f"addiu $a2, $zero, {length}",
             mv("$a0", "$zero") if rng.random() < .93 else "nop", f"lhu {cur}, {off}({cur})", "jal allocate", f"sw {cur}, 16($sp)",
             mv("$a0", inp if rng.random() < .93 else "$s5"), mv("$a1", "$v0")]
    if rng.random() < .3:
        lines.append("nop")
    lines += ["jal fetch" if rng.random() < .95 else "jal other", mv("$a2", cur)]
    asm = "\n".join(lines) + "\n"
    if rng.random() < .3:
        asm = "glabel load\n" + "\n".join(f"/* {i:X} 00000000 {0x27bdffb8 + i:08X} */ {l}" if rng.random() < .3 else l for i, l in enumerate(lines)) + "\nendlabel load\n"
    return asm, shift, length, off


def _draft(rng, shift, length, off):
    t = rng.choice(["M2C_UNK", "s32", "u32"])
    arg = rng.choice(["handle", "h"])
    with_arg = rng.random() < .5
    sh = shift if rng.random() < .97 else 5
    al = (1 << sh) if rng.random() < .97 else 3
    ln = length if rng.random() < .97 else length + 1
    callarg = f"{arg}, " if with_arg else ""
    other = rng.choice([f"fetch({arg}, dest, size);"] * 8 + [f"fetch({arg}, a, b);", "other();"])
    field_off = off if rng.random() < .93 else 6
    src = f"void load(s32 {arg}) {{\n    {t} stack_slot;\n    s32 input;\n    s32 size;\n    s32 dest;\n\n" \
          f"    input = ((u32) &stack_slot >> {sh}) * {hex(al)};\n    fetch({callarg}input, {ln});\n" \
          f"    size = M2C_FIELD(input, u16 *, {field_off}) * 8 + 4;\n    dest = allocate(size);\n    {other}\n}}\n"
    if rng.random() < .1:
        src = src.replace("    input = ", "    input = ", 1) + src.split("input = ")[0][0:0]
    if rng.random() < .08:
        src = src.replace("M2C_FIELD", "FIELD")
    if rng.random() < .1:
        src = src.replace("    input = ((u32) &stack_slot >> %d) * %s;\n" % (sh, hex(al)), "    input = ((u32) &stack_slot >> %d) * %s;\n    input = ((u32) &stack_slot >> %d) * %s;\n" % ((sh, hex(al)) * 2))
    return mutate(rng, src, [("stack_slot;", "stack_slot; /* x */"), ("void load", "static void load"), ("(s32 ", "(u32 ")], (0, 0, 0, 1))


def rewrite(rng):
    asm, shift, length, off = _asm(rng)
    return [_draft(rng, shift, length, off), rng.choice(["load"] * 15 + ["other"]), asm]


def applies(rng):
    return [_asm(rng)[0]]


FUNCTIONS = {"aligned_stack_read.rewrite": rewrite, "aligned_stack_read.applies": applies}
