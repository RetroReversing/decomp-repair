"""Generators for m2c_switch_loop (tests/module_diff.py): m2c's `loop_1:` label + `switch` with a shared `block_9:` tail."""


def args(rng):
    loop = rng.choice(["loop_1", "loop_1", "again"])
    blk = rng.choice(["block_9", "block_9", "tail"])
    nest = rng.choice([""] * 12 + ["            while (n) { n--; }\n", "            continue;\n", "            for (;;) { break; }\n"])
    default = "" if rng.random() < .05 else f"        default:\n            v = glyph + *x;\n{nest}            goto {blk};\n"
    zero = rng.choice(["        case 0:\n            break;\n"] * 5 + ["        case 0:\n            return total;\n", ""])
    mid = rng.choice(["", "", "        case 10:\n            goto %s;\n" % blk, "        case 11:\n            break;\n"] * 2 + [f"        case 12:\n            goto {loop};\n"])
    last = rng.choice(["            v = *x + 14.0f;\n"] * 5 + ["            v = *x + 14.0f;\n            break;\n", "            break;\n", "            return 1;\n"])
    tail = rng.choice([f"            *x = v;\n            p += 1;\n"] * 12 + ["            *x = v;\n            if (p) { q = 1; }\n            p += 1;\n", "            \n", "            int k;\n            p += 1;\n", "            *x = v;\n            goto out;\n",
                       "            lab2: p += 1;\n"])
    pre = rng.choice(["        c = *p;\n"] * 6 + ["        c = *p;\n        d = c + 1;\n"] * 2 + ["        int z;\n        c = *p;\n", "        if (c) goto out;\n"])
    asm = rng.choice([""] * 12 + ["    asm(\"nop\");\n"])
    after = rng.choice(["    return total;\n", "    return total;\n", ""])
    jump = f"            goto {loop};\n" if rng.random() < .93 else ""
    body = (f"{loop}:\n{pre}{asm}    switch (c) {{\n{zero}{mid}{default}        case 32:\n{last}{blk}:\n{tail}{jump}    }}\n{after}")
    if rng.random() < .1:
        body = body.replace("    switch", "    foo();\n    switch")
    src = rng.choice(["", "#define X 1\n"] if rng.random() < .05 else [""]) + "f32 draw(char *p, f32 *x) {\n    s32 c;\n    f32 v;\n    f32 total;\n" + body + "}\n"
    if rng.random() < .1:
        src += "void other(void) {\n  s32 q;\n}\n"
    return [src, rng.choice(["draw"] * 15 + ["nope", "other"])]


FUNCTIONS = {"m2c_switch_loop.variants": args}
