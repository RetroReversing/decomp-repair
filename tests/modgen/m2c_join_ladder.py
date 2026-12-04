"""Generators for m2c_join_ladder (tests/module_diff.py): m2c's goto ladders, saved registers, byte-table halfword reads, argument registers."""
from . import common


def ladder(rng, label="block_9"):
    n = rng.randint(1, 4)
    ks = rng.sample(range(0, 8), n + 1)
    kind = rng.random()
    arms = []
    for i in range(n):
        arms.append(f"    if (k == {ks[i]}) {{\n        v = f{i}();\n        goto {label};\n    }}")
    default = rng.choice(["x = v & 0xFF;", "x = saved_reg_s2 & 0xFF;", "x = v;"])
    if kind < .6:
        last = f"    if (k == {ks[n]}) {{\n        v = h();\n    {label}:\n        {rng.choice(['x = v & 0xFF;', 'x = v;'])}\n    }}"
        return "\n".join(arms) + f"\n    {default}\n" + last
    # arm chain: no default, the last arm too ends in the labelled statements
    last = f"    if (k == {ks[n]}) {{\n        v = {rng.choice(['3', '0x10', 'h()'])};\n    {label}:\n        X = v;\n        Y = 2;\n    }}"
    arms = [a.replace("v = f", "v = " + str(i + 1) + ";//").replace("();", "") if rng.random() < .6 else a for i, a in enumerate(arms)]
    return "\n".join(arms) + "\n" + last


def source(rng, name):
    params = rng.choice(["s32 k", "s32 k", "s32 k, s32 arg1", "s32 k, void *arg1", "s32 arg0, s32 arg1", "s32 k, f32 arg1"])
    decls = "    s32 v;\n    s32 x;\n" + rng.choice(["", "    s32 saved_reg_s2;\n", "    s32 var_s2;\n    s32 saved_reg_s2;\n", "    s32 var_a1;\n"])
    body = ladder(rng, rng.choice(["block_9", "block_45", "case"])) if rng.random() < .8 else "    x = 1;"
    if rng.random() < .15:
        body = body.replace("x = v & 0xFF;", "var_a1 = f();\n    x = arg1 & 0xFF;", 1)
    if rng.random() < .3:
        body += rng.choice(["\n    x = *(u16 *)((k * 2) + table);", "\n    x = (u16) *((k * 2) + table);", "\n    x = (s32) *((k * 4) + table);", "\n    x = (u16) *((k * 2) + other);",
                           "\n    x = (u16) *(table + (k * 2));", "\n    x = (u16) *(k * 4 + table) + (s16) *(k * 2 + table);"])
    if rng.random() < .3:
        body = body.replace("v = ", "var_s2 = ", 1) if rng.random() < .3 else body
    ret = rng.choice(["void", "void", "s32"])
    pre = rng.choice(["", "", "extern u8 table[];\n", "extern s8 table[4];\n", "extern u16 table[];\n"])
    return f"{pre}{ret} {name}({params}) {{\n{decls}{body}\n}}\n"


def args(rng):
    name = rng.choice(["func_80001234", "foo"])
    return [source(rng, name if rng.random() < .96 else "other"), name, rng.choice(["", "", "extern u8 table[];"])]


FUNCTIONS = {"m2c_join_ladder.variants": args}
