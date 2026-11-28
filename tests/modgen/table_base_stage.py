"""Generators for table_base_stage: `v = &sTable[(s16) id];` statements with local pointers and extern arrays in source or header."""

IDX = ["(s16) id", "(u8)i", "(s16)a + 1", "id", "(unsigned char) k * 2", "i, j", "n"]


def args(rng):
    ptypes = ["Slot *", "Slot  *", "u8 *", "struct Foo *", "int"]
    nloc = rng.randint(1, 3)
    names = [f"p{i}" for i in range(nloc)]
    decl = ""
    for n in names:
        t = rng.choice(ptypes + ["Slot *"] * 4)
        decl += f"    {t}{'' if t.endswith('*') else ' '}{n};\n" if rng.random() < .93 else ""
    stmts = []
    for _ in range(rng.randint(1, 4)):
        v = rng.choice(names)
        sym = rng.choice(["sTable", "sOther", "sNone"])
        idx = rng.choice(IDX)
        form = rng.choice(["{v} = &{s}[{i}];"] * 6 + ["{v} == &{s}[{i}];", "{v} = & {s} [ {i} ] ;", "{v} = {s}[{i}];"])
        s = form.format(v=v, s=sym, i=idx)
        stmts.append(s)
        if rng.random() < .3:
            stmts.append("foo();")
    body = "\n".join("    " + s for s in stmts)
    if rng.random() < .3:
        body = "    if (a) {\n    " + body.replace("\n", "\n    ") + "\n    }"
    ext = "".join(f"extern Slot {a}[{rng.choice(['', '8'])}];\n" for a in ["sTable", "sOther"] if rng.random() < .7)
    use_header = rng.random() < .5
    pre = "" if use_header else ext
    src = f"{pre}void f(int id) {{\n{decl}{body}\n}}\n"
    return [src, rng.choice(["f"] * 12 + ["g"]), ext if use_header else rng.choice(["", ""])]


FUNCTIONS = {"table_base_stage.variants": args}
