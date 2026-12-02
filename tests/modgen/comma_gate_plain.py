"""Generators for comma_gate_plain (tests/module_diff.py): m2c's `(flag = E, rest)` gate and a held volatile read."""

VOL = "(*((volatile u32 *) (((char *) arg0) + 0x38)))"


def args(rng):
    expr = rng.choice(["sum < lim", "sum<lim", "a >= b", "g(arg0) < lim", "x++ < 2", "sum < lim && 1", "(sum) < (lim)"])
    flag = "flag"
    ways = []
    for k in range(rng.randint(1, 3)):
        e = expr if rng.random() < .85 else expr.replace("lim", "lim + 1")
        if rng.random() < .1:
            e = e.replace(" ", "  ")
        rest = rng.choice(["(*((u8 *) (((char *) arg0) + 1))) != 0", "(*((s32 *) (((char *) arg0) + 0x3C))) == 0", "byte != 0", "h() == 1", "z = 2", "w"])
        ways.append(f"(({flag} = {e}, {rest}))")
    joined = rng.choice([" || ", " && "]).join(ways)
    test = rng.choice(["(flag == 0)", "flag == 0", "flag != 0", "!flag", "! flag", "(flag != 0)", "flag"])
    lead = rng.choice(["", f"{VOL} != 0 && ", "held != 0 && "])
    cond = f"{lead}({joined}) && {test}" if len(ways) > 1 or rng.random() < .5 else f"{lead}{joined} && {test}"
    decls = ["    u32 held;", "    u32 sum;", rng.choice(["    s32 flag;", "    s32 *flag;", "    s32 flag, other;", "    u32 flag;"])]
    pre = []
    if rng.random() < .8:
        pre.append(f"    sum = {VOL} + (*((u32 *) (((char *) arg0) + 0x38)));")
    if rng.random() < .8:
        pre.append(rng.choice([f"    held = {VOL};", "    held = *((volatile u32 *) (((char *) arg0) + 0x38));", "    held = *((u32 *) arg0);"]))
    if rng.random() < .3:
        pre.insert(rng.randint(0, len(pre)), rng.choice(["    g(arg0);", "    sum = 1;", "    held2 = " + VOL + ";", "    if (1) { sum = 3; }"]))
    post = rng.choice(["", "        flag = 1;\n", "        g(flag);\n"]) if rng.random() < .15 else ""
    inner = f"    if (({VOL} != 0) && {cond}) {{\n        g(arg0);\n{post}    }}" if rng.random() < .3 else f"    if ({cond}) {{\n        g(arg0);\n{post}    }}"
    if rng.random() < .3:
        inner += f"\n    if ({VOL} == 2) {{ g(0); }}"
    src = "s32 g(void *);\n\nvoid f(void *arg0, u32 lim) {\n" + "\n".join(decls) + "\n\n" + "\n".join(pre) + "\n" + inner + "\n}\n"
    return [src, rng.choice(["f"] * 25 + ["nope"])]


FUNCTIONS = {"comma_gate_plain.variants": args}
