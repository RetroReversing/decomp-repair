"""Generators for compare_run_for_break: m2c's goto form of a compare of two byte runs."""


def run(rng, n, sfx, indexed):
    ind = "    "
    cnt, a, b = f"c{sfx}", f"pa{sfx}", f"pb{sfx}"
    early = rng.choice([[], [b], [b], [a]])
    fence = rng.random() < .25
    sets = [f"{cnt} = 0;", f"{b} = arg3;", f"{a} = &sp20;"] if not indexed else [f"{cnt} = 0;"]
    if rng.random() < .3:
        rng.shuffle(sets)
    if fence and len(sets) > 1:
        pre = [f"do {{ {' '.join(sets)} }} while (0);"]
    else:
        pre = sets
    e = "".join(f"{ind}{x} += 1;\n" if rng.random() < .8 else f"{ind}{x}++;\n" for x in early)
    left, right = (f"*{a}", f"*{b}") if not indexed else (f"a[{cnt}]", f"b[{cnt}]")
    if rng.random() < .1:
        left = f"*{a} && 1"
    steps = [f"{cnt} += 1;"] + ([] if indexed else [f"{a} += 1;"]) + ([] if indexed or b in early else [f"{b} += 1;"])
    if rng.random() < .2:
        steps.reverse()
    again = rng.choice([f"if ({cnt} < 0x{n:x}) {{ goto L{sfx}; }}", f"if ({cnt} < {n}U) goto L{sfx};", f"if ({cnt} < {n}) {{ goto L{sfx}; }}"])
    cont = "\n".join(ind * 2 + s for s in steps + [again])
    exit_ = rng.choice([f"{ind*2}fail = 1;", f"{ind*2}fail = 1;\n{ind*2}k = {cnt};", f"{ind*2}goto out;", f"{ind*2}if (x) {{ y = 1; }}"])
    op = rng.choice(["==", "==", "!="])
    if op == "==":
        body = f"{ind}if ({left} == {right}) {{\n{cont}\n{ind}}} else {{\n{exit_}\n{ind}}}\n"
    else:
        body = f"{ind}if ({left} != {right}) {{\n{exit_}\n{ind}}} else {{\n{cont}\n{ind}}}\n"
    return "\n".join(ind + p for p in pre) + f"\nL{sfx}:\n" + e + body


def args(rng):
    ind = "    "
    runs = rng.randint(1, 3)
    share = rng.random() < .4
    text = ""
    decls = ["u8 *pa", "u8 *pb"]
    for i in range(runs):
        sfx = str(i)
        indexed = rng.random() < .25
        text += run(rng, rng.choice([16, 8, 4, 0x20]), sfx, indexed)
    d = ""
    for i in range(runs):
        d += f"{ind}u8 *pa{i};\n{ind}u8 *pb{i};\n{ind}s32 c{i};\n"
    d += f"{ind}u8 sp20[16];\n{ind}s32 fail;\n{ind}s32 k;\n{ind}s32 x;\n{ind}s32 y;\n"
    if share:
        text = text.replace("c1", "c0").replace("c2", "c0")
    src = f"s32 func_80001(u8 *arg3, u8 *a, u8 *b) {{\n{d}{text}out:\n{ind}return fail;\n}}\n"
    if rng.random() < .1:
        src = src.replace("goto L0;", "goto L0; goto L0;")
    return [src, rng.choice(["func_80001"] * 19 + ["other"])]


FUNCTIONS = {"compare_run_for_break.variants": args}
