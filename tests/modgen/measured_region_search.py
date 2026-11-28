"""Generators for measured_region_search (tests/module_diff.py): m2c's rectangle-list search and the target's assembly rows."""

NAMES = ["x", "y", "cur", "res", "head", "pt", "lab"]


def field(obj, kind, off):
    return f"M2C_FIELD({obj}, {kind} *, {off})"


def source(rng, names, offs, sig_name):
    x, y, c, r, h, p, lab = names
    xmin, xmax, ymin, ymax, nxt = offs
    body = (f"    s32 {x};\n    s32 {y};\n    void *{c};\n    void *{r};\n    {c} = {h};\n    {x} = {field(p, 's32', 0)};\n"
            f"{lab}: if (({x} < {field(c, 's32', xmin)}) || ({field(c, 's32', xmax)} < {x}) || ({y} = {field(p, 's32', 8)}, (({y} < {field(c, 's32', ymin)}) != 0)) || "
            f"({r} = {c}, (({field(c, 's32', ymax)} < {y}) != 0))) {{\n        {c} = M2C_FIELD({c}, void **, {nxt});\n        {r} = NULL;\n"
            f"        if (((s32) {c} != (s32) {h}) & ({c} != NULL)) {{\n            goto {lab};\n        }}\n    }}\n    return {r};\n")
    if rng.random() < .1:
        body = body.replace("return", "/* c */ return", 1)
    if rng.random() < .1:
        body = body.replace("NULL;", "0;", 1)
    return f"void *{sig_name}(void *{h}, void *{p}) {{\n{body}}}" + rng.choice(["", "", "", "\n"])


def rows(rng, offs):
    def o(v):
        return rng.choice([hex(v), str(v)])
    r = ["lw $a3, ($a1)", f"lw $v0, {o(offs[0])}($a2)", "slt $v0, $a3, $v0", f"lw $v0, {o(offs[1])}($a2)", "slt $v0, $v0, $a3",
         f"lw $v0, {o(offs[2])}($a2)", "lw $v1, 8($a1)", "slt $v0, $v1, $v0", f"lw $v0, {o(offs[3])}($a2)", f"lw $v0, {o(offs[4])}($a2)", "jr $ra"]
    out = [("", "  ".join(x.split(" ")) if rng.random() < .2 else x, "") for x in r]
    if rng.random() < .1:
        out.pop(rng.randrange(len(out)))
    if rng.random() < .1:
        out.insert(0, ("", "", ""))
    return out


def args(rng):
    names = rng.sample(NAMES, 7) if rng.random() < .93 else ["x", "y", "x", "res", "head", "pt", "lab"]
    offs = [rng.choice([0, 4, 8, 12, 16, 0x14, 0x18, 0x20, 100]) for _ in range(5)]
    sig = "f" if rng.random() < .9 else "g"
    header = rng.choice(["", "", "", "#define cur 3", "#define M2C_FIELD(a,b,c) 0", "s32 __repair_y_min;"])
    return [source(rng, names, offs, "f"), sig, header, rows(rng, offs)]


FUNCTIONS = {"measured_region_search.variants": args}
