"""Generators for counter_companion_repairs: do-while loops with a counter and companions stepped as the last statements."""


def args(rng):
    ind = "    "
    nvars = rng.randint(1, 3)
    names = ["k", "f", "q"][:nvars]
    ptr = {n: rng.choice(["", "*", "*", "void *", "u8 *"]) for n in names}
    decl = [f"{ind}s32 j;"]
    for n in names:
        t = ptr[n]
        decl.append(f"{ind}s32 {n};" if not t else f"{ind}{'s32 *' if t == '*' else t}{n};")
    first = rng.choice(["0", "0", "0", "-4", "1", "0x10"])
    inits = []
    for n in names:
        base = rng.choice(["&D_800E6A84", "0", "D_800E5AC4", "&tab", "arr", "0x70", "-0x70"])
        inits.append(f"{ind}{n} = {base};")
    if rng.random() < .7:
        pre = [f"{ind}j = {first};"] + inits
    else:
        pre = inits + [f"{ind}j = {first};"]
    if rng.random() < .15:
        pre.insert(0, f"{ind}foo();")
    reads = [f"{ind}    *{n} = *({names[0]}) + 1;" for n in names] if rng.random() < .5 else [f"{ind}    bar(*{n}, {n}[0]);" for n in names]
    stride = {n: rng.choice(["0xFF8", "4", "0x1C", "8U", "010" if rng.random() < .05 else "16"]) for n in names}
    steps = []
    for n in names:
        steps.append(rng.choice([f"{n} += {stride[n]};", f"{n} = {n} + {stride[n]};", f"{n} += {stride[n]};"]))
    steps.insert(rng.randint(0, len(steps)), rng.choice(["j++;", "j += 1;", "j = j + 1;", "j += 2;"]))
    if rng.random() < .25:
        steps = ["{ " + " ".join(steps[:2]) + " }"] + steps[2:]
    cond = rng.choice(["8U > j", "j < 8", "j != 8", "k < 3"])
    after = rng.choice(["", "", f"{ind}baz({names[0]});", f"{ind}baz(&{names[-1]});"])
    body = "\n".join(reads + [f"{ind}    {s}" for s in steps])
    src = ("void func_80001(void) {\n" + "\n".join(decl) + "\n" + "\n".join(pre) + f"\n{ind}do {{\n" + body
           + f"\n{ind}}} while ({cond});\n" + after + "\n}\n")
    return [src, rng.choice(["func_80001"] * 19 + ["other"])]


FUNCTIONS = {"counter_companion_repairs.variants": args}
