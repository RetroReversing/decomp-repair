"""Generators for flag_exit_repairs (tests/module_diff.py): m2c-shaped loops with flags, break/goto exits, call arms and step runs."""


def pick(rng, items):
    return rng.choice(items)


def fragments(rng):
    n = pick(rng, ["i", "t", "idx", "k"])
    p = pick(rng, ["p", "q", "ptr"])
    frag = []
    # flag_signed_byte
    if rng.random() < .6:
        frag.append(("decl", f"  u8 flag;\n"))
        sets = rng.choice(["flag = 0;", "flag = 1;", "flag = 2;", "flag += 1;", "flag |= 1;"])
        frag.append(("body", f"  {sets}\n  flag = {pick(rng, ['0', '1', '1'])};\n"))
        if rng.random() < .15:
            frag.append(("body", "  g = &flag;\n"))
    # loop_break_return
    if rng.random() < .6:
        frag.append(("body", f"L1:\n  if ({p} == NULL) {{\n    break;\n  }}\n  goto L1;\n" if rng.random() < .8 else
                     f"  if ({p} == NULL) {{ break; }} goto L1;\n"))
    # call_arm_scope
    if rng.random() < .6:
        arm = pick(rng, ["    sum = sum + 1;\n", "", "    do { x = 1; } while (0);\n"])
        frag.append(("body", f"  do {{\n    hit = func_80001000({p});\n  }} while (0);\n  if ((hit << 0x18) != 0) {{\n{arm}  }}\n"))
    # counter_step_last
    if rng.random() < .6:
        extra = pick(rng, ["", f"  {p} += 6;\n  q += 3;\n", f"  {p} += 6;\n  {n} += 2;\n", f"  {p} += {n};\n"])
        frag.append(("body", f"  while (c) {{\n    foo();\n  {n} += 1;\n{extra or '  q += 3;' + chr(10)}  }}\n"))
    # index_local_split
    if rng.random() < .6:
        frag.append(("decl", f"  s32 {n};\n"))
        frag.append(("body", f"  {n} = i; a[({n} * 6)] = b[({n} * 2)] + {n};\n"))
        if rng.random() < .8:
            frag.append(("body", f"  {n} = 0;\n"))
    # flag_read_split
    if rng.random() < .6:
        rd = pick(rng, [f"{p}->flags", f"*{p}", "g", f"{n} + 1"])
        frag.append(("body", f"  {n} = {rd};\n  t = {n} & 4;\n"))
        if rng.random() < .8:
            frag.append(("body", f"  {n} += 1;\n" if rng.random() < .7 else f"  {n}++;\n"))
    # loop_tail_scope
    if rng.random() < .7:
        steps = "".join(f"    {pick(rng, [n, p, 'q'])} += {pick(rng, ['1', '3', '6'])};\n" for _ in range(rng.randint(1, 3)))
        label = pick(rng, ["L2", "L2", "L3"])
        frag.append(("body", f"L2:\n  foo();\n{steps}  }}\n  if (c < d) {{\n    goto {label};\n  }}\n"
                     if rng.random() < .5 else f"L2:\n  while (e) {{\n    foo();\n{steps}  }}\n  if (c < d) {{ goto {label}; }}\n"))
    # closing return
    tail = pick(rng, ["  return x;\n", "  return (s32) x;\n", "  return 0;\n", "  return a + b;\n", ""])
    return frag, tail


def source(rng):
    frag, tail = fragments(rng)
    decls = "".join(t for k, t in frag if k == "decl")
    body = "".join(t for k, t in frag if k == "body")
    rng_order = list(frag)
    return "s32 fn(s32 a, s32 b) {\n  s32 x;\n  s32 hit;\n" + decls + body + tail + "}\n"


def args(rng):
    src = source(rng)
    if rng.random() < .1:
        src = src.replace("{", "", 1) if rng.random() < .5 else "#define Z 1\n" + src
    return [src, rng.choice(["fn"] * 30 + ["other"])]


FUNCTIONS = {"flag_exit_repairs.variants": args}
