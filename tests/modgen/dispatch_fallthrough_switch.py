"""Generators for dispatch_fallthrough_switch: m2c's nested-if dispatch tree whose last case is the code after it."""


def tree(rng, lo, hi, depth, ind):
    """A dispatch tree over `v` for the values [lo, hi): each leaf returns, goes to a block label or runs on."""
    return None


def args(rng):
    ind = "    "
    k = rng.choice([3, 4, 5, 8])
    label_a, label_b = "block_15", "block_16"
    shape = rng.random()
    cond0 = rng.choice(["v != 1", "v != 0", "v != 2"])
    n0 = int(cond0.split()[-1])
    leaf_x = rng.choice(["f();\n" + ind * 3 + "return;", "return;", "g(v);\n" + ind * 3 + "return;", f"s = 1;\n{ind*3}goto {label_a};", f"goto {label_b};"])
    leaf_y = rng.choice(["return;", "f();\n" + ind * 3 + "return;", f"goto {label_a};", f"s = 3;\n{ind*3}goto {label_b};"])
    gt = rng.choice([">= 2", "> 2", "<= 1", "< 3"])
    op2 = rng.choice(["!= 2", "!= 3", "== 4"])
    deep = rng.random() < .5
    mid = ""
    if deep:
        mid = f"{ind*2}if (v {gt}) {{\n{ind*3}if (v {op2}) {{\n{ind*4}return;\n{ind*3}}}\n{ind*3}{leaf_x}\n{ind*2}}}\n"
    mid += f"{ind*2}if (v != {rng.choice([0, 3])}) {{\n{ind*3}return;\n{ind*2}}}\n{ind*2}{leaf_y}\n"
    if rng.random() < .15:
        mid = mid.replace("v !=", "(s32) v !=", 1)
    tree_ = f"{ind}if ({cond0}) {{\n{mid}{ind}}}\n"
    tail_parts = [f"{ind}if (x < {k}) {{ x++; }}\n{ind}else {{ s = 2;\n{ind}{label_a}: store = s; }}\n" if rng.random() < .8 else f"{ind}x++;\n",
                  f"{ind}{label_b}:\n" if rng.random() < .8 else "", f"{ind}tail();\n"]
    if rng.random() < .1:
        tail_parts.insert(1, f"{ind}while (t) {{ t--; }}\n")
    if rng.random() < .1:
        tree_ = tree_.replace("return;", "return 0x10;", 1)
    if rng.random() < .1:
        tree_ = tree_.replace("v != ", "v != 010 + ", 1) if False else tree_.replace("!= 2", "!= 010", 1)
    src = f"void func_80001(s32 v) {{\n{ind}s32 x;\n{ind}s32 s;\n{ind}s32 store;\n{ind}s32 t;\n{tree_}{''.join(tail_parts)}}}\n"
    if rng.random() < .05:
        src = "#define A 1\n" + src
    return [src, rng.choice(["func_80001"] * 19 + ["other"])]


FUNCTIONS = {"dispatch_fallthrough_switch.variants": args}
