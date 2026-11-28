"""Generators for target_call_order_repairs (tests/module_diff.py): runs of calls to one function and the assembly giving the target's order."""


def args(rng):
    callee = rng.choice(["g"] * 8 + ["h", "Foo::g"])
    offs = rng.sample([0x40, 0x44, 0x48, 0x14, 0x0, 0x10], rng.randint(2, 4) if rng.random() < .95 else 1)
    if rng.random() < .1:
        offs.append(offs[0])
    base = rng.choice(["temp_s0", "temp_v1", "arg0"])
    lines = []
    if rng.random() < .8:
        lines.append("    temp_v1 = (*(void **)((char *)(arg0) + 0x68));")
        lines.append(rng.choice(["    temp_s0 = (char *)(temp_v1) + 0x14;", "    temp_s0 = (char *)(temp_v1) + 20;", "    temp_s0 = (char *)(temp_v1) + 0x10;"
                                 if rng.random() < .05 else "    temp_s0 = (char *)(temp_v1) + 0x20;"]))
    calls = []
    for o in offs:
        shape = rng.random()
        o_s = rng.choice([hex(o), hex(o), str(o)]) if rng.random() < .98 else "0" + str(o)
        if shape < .8:
            calls.append(f"    {callee}((*(s32 *)((char *)({base}) + {o_s})), arg1, (*(s32 *)((char *)(temp_v1) + 0x14)) & 1);")
        elif shape < .9:
            calls.append(f"    {callee}(arg1, (*(s32 *)((char *)({base}) + {o_s})));")
        else:
            calls.append(f"    {callee}();")
    if rng.random() < .15:
        calls.insert(rng.randint(0, len(calls)), "    h(arg0);")
    sep = rng.choice(["\n"] * 6 + ["\n\n"])
    src = "s32 g();\nvoid f(void *arg0, s32 arg1) {\n" + "\n".join(lines + [""] if lines else []) + sep.join(calls) + "\n}\n"
    order = offs[:]
    rng.shuffle(order)
    if rng.random() < .85:
        for _ in range(5):
            if order != offs:
                break
            rng.shuffle(order)
            rng.shuffle(order)
    if rng.random() < .1:
        order = order[:-1]
    rows = []
    for o in order:
        rows.append(rng.choice([f"lw         $a0, {hex(o)}($s0)"] * 6 + [f"/* 1A 2B */ lw $a0, {o}($s1)", f"/* 2 */ lw $a0,{hex(o)}($v0)"] * 2 + ["lw $a1, 4($s0)"] * (rng.random() < .1)))
        if rng.random() < .1:
            rows.append("nop")
        rows.append(rng.choice([f"jal        {callee}"] * 12 + ["jal g", "jal        gx", "jal h"]))
    asm = rng.choice(["\n", "\r\n"]).join(rows) + rng.choice(["\n", ""])
    if rng.random() < .05:
        asm = ""
    return [src, rng.choice(["f"] * 40 + ["zz"]), asm]


FUNCTIONS = {"target_call_order_repairs.variants": args}
