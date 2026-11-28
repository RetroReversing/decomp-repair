"""Generators for return_case_tail (tests/module_diff.py)."""

NAMES = ["handle", "func_8000E000", "state"]


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.93 else "other"
    ret = "void" if rng.random() < 0.9 else "s32"
    in_hdr = rng.random() < 0.3
    ext = "extern volatile s32 gState;\nextern u8 *gPtr;\n"
    src_ext = "" if in_hdr else ext
    hdr_ext = ext if in_hdr else ""
    collision = "    s32 __repair_return_case;\n" if rng.random() < 0.15 else ""
    vla = "    s32 late_var;\n" if rng.random() < 0.12 else ""
    n_cases = rng.choice([2, 3, 5])
    arms = []
    for k in range(n_cases):
        lbl = "default:" if k == n_cases - 1 and rng.random() < 0.4 else f"case {k}:"
        extra = rng.choice([
            "        gState = 1;\n        return;\n",
            "        gState = param + top;\n        return;\n",
            "        if (sizeof(s32)) gState = 2;\n        return;\n",
            "        call_it();\n        return;\n",
            "        gState = p->x;\n        return;\n",
            "        gState = 3;\n        break;\n",
        ])
        trail = "    \n" if rng.random() < 0.25 else ""
        arms.append(f"    {lbl}\n{extra}{trail}")
    shadow = "        s32 top;\n" if rng.random() < 0.12 else ""
    src = (
        f"{src_ext}{ret} {fn}(s32 param) {{\n"
        f"    s32 top;\n{collision}"
        f"    switch (param) {{\n{shadow}" + "".join(arms) + f"    }}\n{vla}"
        f"}}\n"
    )
    r = rng.random()
    if r < 0.2 and not in_hdr:
        return [src, name]
    if r < 0.28 and not in_hdr:
        return [src, name, None]
    hdr = hdr_ext + rng.choice(["", "#define X 1\n", "#include \"h.h\"\n"])
    if r < 0.5:
        return [src, name, hdr]
    fl = rng.choice([None, [], ["-O1"], ["-DTEST"], ["@flags.rsp"]])
    return [src, name, hdr, fl]


FUNCTIONS = {"return_case_tail.variants": args}
