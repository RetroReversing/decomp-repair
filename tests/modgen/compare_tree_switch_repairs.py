"""Generators for compare_tree_switch_repairs (tests/module_diff.py): m2c compare trees and carried-constant leaves."""


def tree(rng, var, keys, depth, ind):
    pad = " " * ind
    if not keys:
        return f"{pad}return {rng.choice(['0', '-1', 'var_v0', '1'])};\n"
    k = keys[0]
    num = rng.choice([hex(k), str(k), f"{k}U", hex(k) + "u"])
    op = rng.choice(["==", "==", "==", "!=", "<"])
    inner = tree(rng, var, keys[1:], depth + 1, ind + 2)
    ret = f"{pad}  return {rng.choice(['k_' + str(k), str(k * 3), '(s32) ' + var])};\n"
    style = rng.random()
    if style < .6:
        return f"{pad}if ({var} == {num}) {{\n{ret}{pad}}}\n{inner}"
    if style < .85:
        return f"{pad}if ({var} == {num}) {{\n{ret}{pad}}} else {{\n{inner}{pad}}}\n"
    return f"{pad}if ({var} {op} {num}) {{\n{ret}{pad}}}\n{inner}"


def carried(rng):
    k = rng.choice(["4", "0x10", "-1", "010"])
    guard = "  if (arg1 != 0) {\n    return 0;\n  }\n" if rng.random() < .5 else ""
    comment = "  /* duplicate return node #3. */\n" if rng.random() < .4 else ""
    return f"  var_v0 = {k};\n{guard}{comment}  return var_v0;\n"


def args(rng):
    var = rng.choice(["arg0", "arg0", "x"])
    keys = rng.sample([0, 1, 2, 3, 5, 0x10, 7], rng.randint(1, 5))
    k = rng.random()
    if k < .6:
        body = tree(rng, var, keys, 0, 2)
    elif k < .85:
        body = "  if (" + var + " == 4) {\n    return 1;\n  }\n" + carried(rng)
    else:
        body = carried(rng)
    pre = rng.choice(["", "", "  s32 var_v0;\n", "  s32 var_v0;\n  s32 other;\n"])
    if rng.random() < .1:
        body = body.replace("arg0", "other", 1)
    if rng.random() < .1:
        body = "  foo();\n" + body
    src = "s32 handler(s32 arg0, s32 arg1)\n{\n" + pre + body + "}\n"
    return [src, rng.choice(["handler"] * 20 + ["nope"])]


FUNCTIONS = {"compare_tree_switch_repairs.variants": args}
