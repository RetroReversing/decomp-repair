"""Generators for guarded_exit_for_loop (tests/module_diff.py): m2c's guarded counted loops (`for (;;)` with a goto exit, or `do { } while`)."""


def args(rng):
    kind = rng.choice(["for", "for", "do"])
    floor = rng.choice(["4", "4", "4", "4", "0", "1", "0x10", "4U", "lo", "lo", "010"])
    i0 = floor if floor != "lo" else "4"
    guard = rng.choice([f"if (count > {floor}) {{", f"if (count > {floor}) {{", f"if ({floor} < count) {{", f"if (count > {floor})\n    {{", f"if (count > {floor}) {{", f"if (count > {floor}) {{", "if (count) {"])
    pre = [f"    i = {i0};", "    p = base;"]
    if floor == "lo":
        pre.insert(0, "    lo = 4;" if rng.random() < .8 else "    lo = 5;")
    if rng.random() < .15:
        pre.append("    f(p);")
    if rng.random() < .1:
        pre.insert(0, "    i = 9;")
    L = ["s32 f(s32 count, struct S *base)", "{", "    s32 i;", "    struct S *p;", "    struct S *q;", "    s32 lo;", "    s32 other;"]
    L += pre
    L.append("    " + guard)
    copy = rng.random() < .85
    if copy:
        L.append("        q = p;")
    body = []
    body.append(rng.choice(["        if (q->active == 0) {\n            return q->id;\n        }", "        x = q->v;", "        g(q->v);"]))
    if rng.random() < .2:
        body.append("        " + rng.choice(["i += 1;", "i = i + 1;", "i++;", "x = i;", "i = 2;"]))
    step = rng.choice(["i += 1;", "i += 1;", "i++;", "i = i + 1;"])
    body.append("        " + step if rng.random() < .95 else "        i += 2;")
    body.append(rng.choice(["        if (q->owner != NULL) {\n            g(q);\n        }", "        y = q->w;", "        goto elsewhere;" if rng.random() < .2 else "        y = 1;"]))
    for c in rng.sample(["q += 0x13C;", "p += 0x13C;", "r += 4;", "i += 3;", "count += 1;"], rng.randint(0, 3)):
        body.append("        " + c)
    L2 = []
    for b in body:
        L2 += b.split("\n")
    brace = "{"
    if kind == "for":
        L.append("        for (;;)" + (" {" if rng.random() < .5 else "\n        {"))
        for b in L2:
            L.append("    " + b)
        L.append("            if (i >= count) {\n                goto block_12;\n            }".replace("\n", "\n"))
        L.append("            continue;")
        if rng.random() < .9:
            L.append("            break;")
        L.append("        }")
    else:
        L.append("        do")
        L.append("        {")
        for b in L2:
            L.append("    " + b)
        L.append(rng.choice(["        } while (i < count);", "        }\n        while (i < count);", "        } while (i < other);"]))
    L.append("    }")
    if kind == "for":
        L.append(rng.choice(["block_12:", "block_12:", "block_12: return 0;", "block_13:"]))
    L.append("    return 0;")
    if rng.random() < .1:
        L.insert(-1, "    goto block_12;")
    L.append("}")
    src = "\n".join(L) + "\n"
    if rng.random() < .05:
        src = src.replace("s32 i;", "volatile s32 i;")
    return [src, rng.choice(["f"] * 30 + ["nope"])]


FUNCTIONS = {"guarded_exit_for_loop.variants": args}
