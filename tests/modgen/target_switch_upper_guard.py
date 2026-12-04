"""Generators for target_switch_upper_guard (tests/module_diff.py): a no-default switch on an integer local and target assembly that compares the selector with a bound."""
from modgen.common import mutate

SOURCE = '''void f(s32 arg0) {
    s32 sel;
    sel = arg0;
    use(1);
    switch (sel) {
    case 7:
        use(7);
        break;
    case 10:
        use(10);
        break;
    case 0x10:
        use(16);
        break;
    }
    use(2);
}
'''
EDITS = [("    s32 sel;\n", "    u8 sel;\n"), ("    s32 sel;\n", "    unsigned int sel;\n"), ("    s32 sel;\n", "    float sel;\n"), ("    s32 sel;\n", "    s32 sel;\n    s32 sel;\n"),
         ("    s32 sel;\n", "    s32 sel = 1;\n"), ("case 10:", "case 25:"), ("case 10:", "case 0x15:"), ("case 7:", "case x:"), ("case 7:", "default:"),
         ("    use(1);\n", "    goto out;\n"), ("    use(1);\n", "    if (arg0)\n"), ("    use(1);\n", ""), ("    use(1);\n", "    use(1);\n    asm(\"\");\n"),
         ("    }\n    use(2);", "    } else use(3);\n    use(2);"), ("    }\n    use(2);", "    }\n    else use(2);"), ("    }\n    use(2);", "    }\n"),
         ("        break;\n    case 10", "    case 10"), ("        use(7);", "        switch (arg0) { case 3: break; }"), ("    switch (sel) {", "    switch (sel + 1) {"),
         ("    switch (sel) {", "    switch (arg0) {"), ("case 7:", "case 007:"), ("case 7:", "case 7 :"), ("void f", "void g"), ("    use(1);\n    switch", "    {\n    switch"),
         ("    use(1);\n    switch", "    label:\n    switch"), ("    sel = arg0;\n", "    sel = arg0;\n    volatile int q;\n")]
HEADERS = ["", "", "", "", "#define sel arg0", "#define s32 int", "typedef volatile int s32;", "#undef s32"]
ROWS = ["/* 1 */ sltiu $v0, $a0, 0x14", "/* 2 */ beqz $v0, .L1", "sltiu $t0, $a1, 20", "beqz $t0, .L2", "sltu $v0, $a0, $a1", "bnez $v0, .L3", "/* 3 */ slti $v0, $a0, 0x1d",
        "sltiu $v0, $a0, 0x8", "beqz $v1, .L1", "bnez $v0, .L9", "nop", "sltiu $v0, $a0, 0", "sltiu $v0, $a0, 40000", "sltiu $v0, $a0, 0x7", "beqz $v0, .L5 /* c */", "sltiu $v0, $a0, 010"]


def asm(rng):
    out = []
    for _ in range(rng.choice([0, 1, 1, 2, 3])):
        reg = rng.choice(["$v0", "$t0"])
        value = rng.choice(["0x14", "20", "0x18", "0x20", "9", "0x11", "32768", "0xA", "0x7fff", "8", "0x0"])
        out.append(f"/* x */ sltiu {reg}, $a0, {value}")
        out.append(rng.choice([f"beqz {reg}, .L1", f"beqz {reg}, .L2", "beqz $v1, .L1", f"bnez {reg}, .L3", "nop"]))
    if rng.random() < .3:
        out.insert(rng.randint(0, len(out)), rng.choice(ROWS))
    return "\n".join(out)


def args(rng):
    return [mutate(rng, SOURCE, EDITS, (0, 0, 0, 0, 1, 1)), rng.choice(["f"] * 20 + ["g"]), rng.choice([asm(rng), asm(rng), asm(rng), None]), rng.choice(HEADERS)]


FUNCTIONS = {"target_switch_upper_guard.variants": args}
