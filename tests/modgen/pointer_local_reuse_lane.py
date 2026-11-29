"""Generators for pointer_local_reuse_lane: functions whose pointer locals have disjoint lives (branch arms, sequential phases), with
overlaps, header macros and volatile typedefs that must refuse."""
HEADERS = ["", "", "", "", "#define K 3\n", "typedef volatile int vint;\n", "#define GET(x) get_##x\n", "#define P a\n"]


def source(rng):
    n = rng.randint(2, 5)
    names = rng.sample(["a", "b", "c", "result", "__repair_phase", "p"], n)
    ty = rng.choice(["void *", "void *", "Foo *", "u8 *"])
    lines = [f"void f(int mode) {{"] + [f"    {ty}{v};" for v in names]
    if rng.random() < .15:
        lines.append(f"    s32 {rng.choice(['x', 'y'])};")
    shape = rng.choice(["arms", "arms", "seq", "mixed"])
    if shape == "arms":
        for i, v in enumerate(names):
            kw = "if" if i == 0 else "} else if"
            lines.append(f"    {kw} (mode == {i}) {{" if i < n - 1 or True else "")
            lines.append(f"        {v} = get_{v}();")
            lines.append(f"        use({v});")
            if rng.random() < .15:
                lines.append(f"        use({rng.choice(names)});")
        lines.append("    }")
    elif shape == "seq":
        for v in names:
            lines.append(f"    {v} = get_{v}();")
            lines.append(f"    use({v});")
            if rng.random() < .2:
                lines.append(f"    use({rng.choice(names)});")
    else:
        lines.append(f"    {names[0]} = get();")
        lines.append(f"    use({names[0]});")
        lines.append("    while (mode) {")
        lines.append(f"        {names[1]} = get();")
        lines.append(f"        use({names[1]});")
        lines.append("        mode--;")
        lines.append("    }")
        if n > 2:
            lines.append(f"    {names[2]} = get();")
            lines.append(f"    use({names[2]});")
    if rng.random() < .06:
        lines.append(f"    use(&{rng.choice(names)});")
    lines.append("}")
    return "\n".join(lines) + "\n"


def args(rng):
    return [source(rng), rng.choice(["f"] * 20 + ["g"]), rng.choice(HEADERS)]


FUNCTIONS = {"pointer_local_reuse_lane.variants": args}
