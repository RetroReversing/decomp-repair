"""Generators for target_call_argument_stage (tests/module_diff.py): `pan = helper(..); ... final(a, b, c, f(x, y), g(pan), d, M2C_FIELD(..));` with target assembly that has the witness."""
from modgen.common import mutate

SOURCE = '''void f(s32 arg0) {
    s32 pan;
    s32 carrier;
    s32 other;
    carrier = arg0 + 1;
    pan = helper(arg0);
    final(1, 2, 3, mix(arg0, other), pan, 5, M2C_FIELD(arg0, s32, 24));
}
'''
EDITS = [("    s32 carrier;\n", "    u32 carrier;\n"), ("    s32 pan;\n", "    s16 pan;\n"), ("    carrier = arg0 + 1;\n", ""),
         ("    carrier = arg0 + 1;\n", "    carrier = arg0 + 1;\n    carrier = 2;\n"), ("mix(arg0, other)", "mix(arg0)"), ("mix(arg0, other)", "mix(arg0, carrier)"),
         ("mix(arg0, other)", "arg0"), ("), pan,", "), arg0,"), ("M2C_FIELD(arg0, s32, 24)", "arg0->x"), ("M2C_FIELD(arg0, s32, 24)", "M2C_FIELD(arg0, s32, 24)++"),
         ("M2C_FIELD(arg0, s32, 24)", "M2C_FIELD(arg0, s32, carrier)"), ("5, M2C", "5, 6, M2C"), ("1, 2, 3,", "1, 2,"),
         ("    final(", "    for (;;) final("), ("    s32 other;\n", "    s32 other;\n    s32 note_vol;\n"), ("    s32 other;\n", "    volatile s32 other;\n"),
         ("    final(", "    use(carrier);\n    final("), ("    final(1, 2, 3, mix(arg0, other), pan, 5, M2C_FIELD(arg0, s32, 24));\n", "    final(1, 2, 3, mix(arg0, other), pan, 5, M2C_FIELD(arg0, s32, 24));\n    use(carrier);\n"),
         ("    pan = helper(arg0);", "    pan = helper(arg0);\n    other = other;\n"), ("void f", "void g"), ("    s32 other;\n", "    s32 other;\n    s32 second;\n    second = 3;\n"),
         ("pan = helper(arg0);", "pan = helper(arg0, 1);"), ("final(", "other(")]
HEADERS = ["", "", "", "", "#define s16 short", "typedef volatile int s32;", "#define note_vol 1"]
WITNESS = ["/* 1 */ sll $v0, $v0, 0x10", "sw $t0, 0x18($sp)", "/* 2 */ jal final", "/* 3 */ sra $a3, $v0, 0x10", "jal other", "  SW  $a0, 24($sp)",
           "sll $v0,$v0,16", "nop", "sra $a3, $v0, 16", "JAL final", "/* 9 */ addu $a0, $a0, $a1"]


def asm(rng, callee):
    if rng.random() < .15:
        return rng.choice(["", None, "\n".join(rng.choice(WITNESS) for _ in range(rng.randint(0, 5)))])
    rows = ["sll $v0, $v0, 0x10", "sw $t0, 0x18($sp)", "nop", f"jal {callee}", "sra $a3, $v0, 0x10"]
    if rng.random() < .8:
        rows = ["/* 0 */ " + r if rng.random() < .3 else r for r in rows]
        for _ in range(rng.choice([0, 0, 1, 2])):
            rows.pop(rng.randrange(len(rows)))
    rows = rows[:]
    if rng.random() < .1:
        rows.insert(rng.randrange(len(rows) + 1), rng.choice(WITNESS))
    return "\n".join(rows)


def args(rng):
    src = mutate(rng, SOURCE, EDITS, (0, 0, 0, 1, 1, 2))
    callee = rng.choice(["final"] * 8 + ["other", "helper"])
    return [src, rng.choice(["f"] * 20 + ["g"]), asm(rng, callee), rng.choice(HEADERS)]


FUNCTIONS = {"target_call_argument_stage.variants": args}
