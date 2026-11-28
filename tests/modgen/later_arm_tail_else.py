"""Generators for later_arm_tail_else (tests/module_diff.py): m2c `goto block_4;` from one `if` into the tail of a later one."""


def args(rng):
    label = rng.choice(["block_4", "block_4", "tail"])
    wrap = rng.random() < .5
    dead_n = rng.choice([0, 1, 1, 1, 2])
    dead = "".join(f"    {rng.choice(['dead', 'dead2', 'ret', 'live'])} = {rng.choice(['0x20', '-1', '5'])};\n" for _ in range(dead_n))
    first_arm = rng.choice(["        A();\n", "        A();\n        b = 1;\n", ""])
    tail = rng.choice([f"    *out = size;\n    dead = total;\n", "    *out = size;\n    ret = total;\n", "    ;\n", "", "    int q;\n    *out = size;\n", "    foo: x = 1;\n", "    goto other;\n"])
    mid = rng.choice(["", "", "        B();\n"])
    brk = rng.choice(["", "", "break;"])
    first = f"    kind = p->kind;\n    if (kind == 0) {{\n{first_arm}        goto {label};\n    }}\n"
    if wrap:
        first = f"    do {{\n    kind = p->kind;\n    if (kind == 0) {{\n{first_arm}        goto {label};\n    }}\n    {brk}\n    }} while (0);\n"
    call = rng.choice(["", "    setup();\n", "    do { setup(); } while (0);\n"])
    second = f"    if (kind == 1) {{\n{mid}{label}:\n{tail}    }}\n"
    if rng.random() < .1:
        second = second.replace("    }\n", "    } else { z(); }\n", 1)
    ret = rng.choice(["    return ret;\n", "    return ret;\n", "    return 0;\n"])
    decl = "    s32 kind;\n    s32 dead;\n    s32 dead2;\n    s32 ret;\n    s32 live;\n    s32 b;\n"
    if rng.random() < .1:
        decl = decl.replace("    s32 dead;\n", "")
    src = f"s32 f(struct P *p, s32 *out, s32 size, s32 total) {{\n{decl}{call}{first}{dead}{second}{ret}}}\n"
    if rng.random() < .08:
        src = src.replace("goto", "goto", 1).replace(label + ":", label + ": ;", 1)
    return [src, rng.choice(["f"] * 15 + ["nope"]), rng.choice(["", ""])]


FUNCTIONS = {"later_arm_tail_else.variants": args}
