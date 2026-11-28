"""Generators for for_header_companion_index: `for (i = 0, px = x; i < n; px += w, i++)` loops with hostile variations."""


def args(rng):
    name = rng.choice(["f"] * 12 + ["g"])
    i = rng.choice(["i", "i", "n"])
    v = rng.choice(["px", "p"])
    init = rng.choice(["x", "0x10", "base + 4", "arr[2]", "g(1)", f"{i}", "a = 1", "y * 2"])
    stride = rng.choice(["w", "4", "0x8", "step", i, "a+b", "w2"])
    ilist = [f"{i} = 0", f"{v} = {init}"]
    slist = [f"{v} += {stride}", rng.choice([f"{i}++", f"{i}++", f"++{i}", f"{i} += 1", f"{i} ++"])]
    if rng.random() < .5:
        ilist.reverse()
    if rng.random() < .5:
        slist.reverse()
    if rng.random() < .1:
        ilist[0] = f"{i} = 1"
    cond = rng.choice([f"{i} < 5", f"{i} < n", f"{i} < (m + 1)"])
    head = f"for ({', '.join(ilist)}; {cond}; {', '.join(slist)})"
    stmts = [rng.choice([f"f({v});", f"s[{v}] = {i};", f"{v}", f"out({v}, {v} + 1);", "other();", f"/* {v} */ g({v});"]) for _ in range(rng.randint(1, 2))]
    if rng.random() < .1:
        stmts.append(f"{v} = 3;")
    if rng.random() < .08:
        stmts.append(f"{stride} = 2;")
    body = "\n        ".join(s if s.endswith(";") else s + ";" for s in stmts)
    decl = rng.choice([f"    s32 {v};\n", f"    int {v};\n", "", f"    u16 {v};\n"]) + f"    s32 {i};\n"
    after = rng.choice(["", "", f"    use({v});\n"])
    pre = rng.choice(["", "    if (z) {}\n"])
    brace = rng.choice([" {\n        " + body + "\n    }", " {\n        " + body + "\n    }", " " + stmts[0]])
    src = f"void {name}(s32 x) {{\n{decl}{pre}    {head}{brace}\n{after}}}\n"
    return [src, name if rng.random() < .95 else "h"]


FUNCTIONS = {"for_header_companion_index.variants": args}
