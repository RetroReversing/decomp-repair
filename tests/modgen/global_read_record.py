"""Generator for global_read_record.variants (tests/module_diff.py): extern scalars and arrays used in a loop."""
from . import common, jcommon

TYPES = ["s16", "u16", "u8", "s32", "unsigned  char", "signed short", "float", "f32", "char", "int", "Foo", "u64"]


def case(rng):
    names = rng.sample(["D_80100000", "D_80100010", "D_80100020", "D_80100030", "tbl", "g_a"], 4)
    decl = []
    for i, n in enumerate(names):
        t = rng.choice(TYPES)
        shape = rng.choice([f"extern {t} {n};", f"extern {t} {n}[];", f"extern {t} {n}[ ];", f"extern  {t}\t{n} ;", f" extern {t} {n};", f"extern {t} {n}[4];"])
        decl.append(shape)
    s, a, b, c = names
    uses = [f"if ({s} != 0) {{", f"{b}[{a}[i]] = 0;", f"x = {s};", f"{s} = 3;", f"g(&{c});", f"y = {a}[i] + {a}[j];", f"{a}[i][0] = 1;",
            f"z = {a}[{a}[1]];", f"w = {s}.value;", f"/* {s} */", f"q = &{a}[2];", f"x = a & {s};", f"x = a &{s};", f"{c} += 1;", f"v = {b}[0];", "}"]
    body = "\n        ".join(rng.choice(uses) for _ in range(rng.randint(1, 6)))
    src = "\n".join(decl) + f"\n\nvoid f(void) {{\n    s32 i;\n\n    for (i = 0; i < 4; i++) {{\n        {body}\n    }}\n}}\n"
    if rng.random() < .1:
        src = jcommon.mutate(rng, src, [("extern", ["static", "extern"]), ("void f", ["void g"])], .5)
    if rng.random() < .05:
        src += common.c_text(rng, 4)
    header = rng.choice(["", "", "", f"extern u8 {rng.choice(names)};", "int zz;"])
    return [src, rng.choice(["f"] * 9 + ["g"]), header]


FUNCTIONS = {"global_read_record.variants": case}
