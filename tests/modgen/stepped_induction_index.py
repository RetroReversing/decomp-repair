"""Generators for stepped_induction_index: do { ... i += 1; p += 0x20; off += 0xC; } while (cond) loops with starts before."""


def args(rng):
    ind = "    "
    steps = ["i += 1;"] if rng.random() < .85 else ["i++;"]
    cands = [("p", "0x20", "u8 *", "list"), ("off", "0xC", "s32 ", "0"), ("q", "4", "s32 *", "arr + 8"), ("r", "1", "s32 ", "x & 0xFF"),
             ("b", "2", "char *", "base")]
    if rng.random() < .04:
        cands.append(("t", "0x10U", "s32 ", "0"))
    chosen = rng.sample(cands, rng.randint(1, 3))
    decls = [f"{ind}s32 i;"]
    starts = [f"{ind}i = 0;" if rng.random() < .9 else f"{ind}i = 1;"]
    uses = []
    for v, k, ty, init in chosen:
        decls.append(f"{ind}{ty}{v};" if rng.random() < .93 else f"{ind}{ty}{v}, z;")
        starts.append(f"{ind}{v} = {init};")
        uses.append(rng.choice([f"*{v}", f"{v}[0]", f"foo({v})", f"{v} + 1"]))
        steps.append(f"{v} += {k};" if rng.random() < .95 else f"{v}++;")
    if rng.random() < .2:
        starts = starts[::-1]
    body = [f"{ind*2}x = {u};" for u in uses]
    if rng.random() < .15:
        body.append(f"{ind*2}{chosen[0][0]} = 0;")
    if rng.random() < .1:
        body.append(f"{ind*2}x = &{chosen[0][0]};")
    order = steps[:]
    if rng.random() < .3:
        rng.shuffle(order)
    body += [f"{ind*2}{s}" for s in order]
    cond = rng.choice(["*p >= 0", "i < 10", "i < n"])
    after = rng.choice(["", f"{ind}return;", f"{ind}x = {chosen[0][0]};"])
    src = "void func_80001(void) {\n" + "\n".join(decls) + "\n" + "\n".join(starts) + f"\n{ind}do {{\n" + "\n".join(body) + f"\n{ind}}} while ({cond});\n" + after + "\n}\n"
    return [src, rng.choice(["func_80001"] * 9 + ["other"])]


FUNCTIONS = {"stepped_induction_index.variants": args}
