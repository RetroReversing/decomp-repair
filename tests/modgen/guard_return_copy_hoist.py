"""Generators for guard_return_copy_hoist (tests/module_diff.py): `idx = f(); if (idx == -1) { ...; return 1; } start = idx;` and its spoilers."""


def source(rng):
    idx, start, other = rng.sample(["idx", "start", "i", "n", "cur", "p"], 3)
    ty = rng.choice(["s32", "int", "u32", "s32 *"])
    decls = f"    {ty} {idx};\n    {ty} {start};\n    s32 {other};\n"
    cond = rng.choice([f"{idx} == -1", f"{idx} < 0", f"{idx} == -1 || {other}", f"{start} == 0", f"({idx} = g()) == 0",
                       f"{idx}++ > 2", f"{other} && {idx}"])
    arm = rng.choice(["        g();\n        return 1;\n", "        return;\n", "        return 0;\n", "        g();\n",
                      "        goto out;\n        return 1;\n", f"        {start} = 1;\n        return 1;\n",
                      "        if (z) break;\n        return 1;\n", "        return -1;\n"])
    tail = rng.choice([f"{start} = {idx};", f"{start} = (s32) {idx};", f"{start} = ({ty.split()[0]} *) {idx};", f"{start} = {idx} + 1;",
                       f"{start} = {start};", f"{other} = {idx};", f"{start} = g();", f"{idx} = {idx};", f"{start} = ({ty}) {idx};"])
    els = rng.choice(["", "", "", " else {\n        g();\n    }"])
    ind = rng.choice(["    ", "    ", "", "\t"])
    sp = rng.choice(["\n", "\n", " ", "\n\n"])
    pre = rng.choice(["", "", "    volatile s32 vv;\n"])
    body = f"    {idx} = g();\n{ind}if ({cond}) {{\n{arm}    }}{els}{sp}    {tail}\n    h({start}, {other});\n"
    if rng.random() < .25:
        body += f"    if ({other} == 3) {{\n        return 2;\n    }}\n    {start} = {idx};\n"
    return "s32 f(s32 z) {\n" + decls + pre + body + "}" + rng.choice(["", "\n"])


def variants(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"guard_return_copy_hoist.variants": variants}
