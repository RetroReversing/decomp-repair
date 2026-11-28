"""Generators for entry_value_while (tests/module_diff.py): `t = E; v = t; if (t != Z) { ...; do { ... v = E; } while (v != Z); }`."""


def args(rng):
    e = rng.choice(["M2C_FIELD(p, s32 *, 0x10)", "p->next", "*q", "M2C_FIELD(p, s32 *, 8)", "foo(p)", "a[i]", "p->next + 1", "x = 1", "(s32) p->w"])
    z = rng.choice(["0", "0", "NULL", "-1", "0x10", "1.5f", "zz"])
    reload = e if rng.random() < .9 else e.replace("p", "r")
    copy = rng.choice(["    v = t;\n", "    v = t;\n", ""])
    v = "v" if copy else "t"
    pre = "".join(f"        {rng.choice(['k', 'off', 'n'])} = {rng.choice(['i * 0x8F0', 'i + 1', 'g()', 'j', 'n++'])};\n" for _ in range(rng.choice([0, 1, 1, 2])))
    use = rng.choice([f"use({v});", f"s = {v} + 1;", f"{v} = 3;", f"{v}++;", f"foo(); use({v});", f"use({v}); foo();", f"if ({v}) {{ go(); }}", "",
                      f"use(k + {v});", f"s += M2C_FIELD({v}, s32 *, 4);", "p = 0;", "goto out;", "continue;", "lab: s = 1;"])
    step = rng.choice(["p += 16;", "i++;", "q = q->next;", ""])
    do = f"        do {{\n            {use}\n            {step}\n            {v} = {reload};\n        }} while ({v} != {z});\n"
    els = rng.choice(["", "", "    else { z(); }\n"])
    guard_v = "t"
    if rng.random() < .08:
        guard_v = "u"
    body = f"    t = {e};\n{copy}    if ({guard_v} != {z}) {{\n{pre}{do}    }}\n{els}"
    decls = "    s32 t;\n    s32 v;\n    s32 k;\n    s32 off;\n    s32 n;\n"
    if rng.random() < .1:
        body += "    use(t);\n"
    src = f"void f(struct P *p, s32 i) {{\n{decls}{body}}}\n"
    return [src, rng.choice(["f"] * 15 + ["nope"]), ""]


FUNCTIONS = {"entry_value_while.variants": args}
