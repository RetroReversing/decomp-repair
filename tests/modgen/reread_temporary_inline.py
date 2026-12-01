"""Generators for reread_temporary_inline (tests/module_diff.py): a plain integer local set once, read twice or more after a call."""


def args(rng):
    typ = rng.choice(["s32", "s32", "s32", "u32", "s16", "u8", "int", "unsigned short", "signed  char"])
    value = rng.choice(["((u32) (raw & 0xFFFF) >> 8) + 0x266", "(raw >> 8) + 0x266", "raw + 1", "raw * 3", "(raw >> 6) + 0x266", "7", "-1", "raw", "foo(raw) + 1",
                        "out[3] + 1", "raw ? 1 : 2", "(s32) raw << 2", "raw + other", "*p + 1", "&raw", "raw++"])
    decls = f"    {typ} raw;\n    {typ} fast;\n"
    if rng.random() < .2:
        decls += f"    {typ} other;\n"
    reads = rng.choice(["        out[1] = (sine(out[3]) * fast) >> 9;\n        out[2] = (cosine(out[3]) * fast) >> 9;\n",
                        "        out[1] = sine(1) * fast;\n        out[2] = fast;\n", "        out[1] = fast;\n        out[2] = fast + 1;\n",
                        "        out[1] = (sine(out[3]) * fast) >> 9;\n        fast = 0;\n        out[2] = fast;\n",
                        "        out[1] = (sine(out[3]) * fast) >> 9;\n        out[2] = (cosine(out[3]) * fast) >> 9;\n        out[4] = fast;\n",
                        "        out[1] = fast;\n        out[2] = (c ? fast : 1);\n"] * 2 + ["        out[1] = (sine(out[3]) * fast) >> 9;\n"])
    mid = rng.choice([""] * 6 + ["        raw = 0;\n", "        other = 1;\n", "        out[0] = 1;\n", "        &fast;\n"])
    arm1 = f"        fast = {value};\n{mid}{reads}"
    second = ""
    if rng.random() < .6:
        arm2 = arm1.replace("fast", "slow").replace(">> 8", ">> 6")
        decls += f"    {typ} slow;\n"
        second = f" else {{\n{arm2}    }}"
    pre = rng.choice(["    raw = rand();\n"] * 8 + ["    raw = rand();\n    volatile s32 v;\n", "    raw = 1;\n    asm(\"nop\");\n"])
    src = f"void spawn(s32 *out)\n{{\n{decls}\n{pre}    if (out[0] != 0) {{\n{arm1}    }}{second}\n}}\n"
    if rng.random() < .15:
        src = src.replace("void spawn(s32 *out)", "void spawn(s32 *out, s32 other)")
    if rng.random() < .1:
        src = src.replace("raw = rand();", "raw = rand(); fast = 4; ")
    if rng.random() < .5:
        src = src.rstrip("\n")
    return [src, rng.choice(["spawn"] * 25 + ["z"])]


FUNCTIONS = {"reread_temporary_inline.variants": args}
