"""Generators for member_width_local (tests/module_diff.py): a record loop with a word `last` local, plus struct headers."""
from . import common

MEMBERS = ["bank", "page", "kind", "flag", "count"]
TYPES = ["u8", "s8", "u16", "s16", "unsigned char", "signed char", "unsigned short", "short", "signed short", "s32", "int", "f32", "u8 ", "u32"]


def header(rng):
    out = []
    for _ in range(rng.randint(0, 3)):
        ms = "".join(f"    {rng.choice(TYPES[:4] * 3 + TYPES)} {m};\n" for m in MEMBERS[:rng.randint(2, 5)])
        out.append(rng.choice(["typedef struct {\n", "struct Rec {\n", "union {\n", "struct {\n", "struct Rec2 {\n"]) + ms + "};\n")
    if rng.random() < .05:
        out.append("struct Bad { u8 x\n")
    return "".join(out)


def source(rng, name):
    ls = [rng.choice(["last", "prev", "cur"]) for _ in range(2)]
    decls = "".join(f"    {rng.choice(['s32', 's32', 'int', 'signed int', 'u32', 's16'])} {l};\n" for l in dict.fromkeys(ls))
    stmts = []
    m0 = rng.choice(MEMBERS)
    for l in dict.fromkeys(ls):
        for _ in range(rng.randint(0, 3)):
            v = rng.choice([f"rec.{m0}"] * 6 + [f"p->{m0}"] * 4 + ["0", "-1", "0xFF", "5"] * 2 + [f"rec.{rng.choice(MEMBERS)}", f"p->{rng.choice(MEMBERS)}", f"a[i].{rng.choice(MEMBERS)}", "0", "-1", "0xFF", "300", "70000",
                            "-129", "0x80", "x + 1", "f()", "p -> bank", "b[1]->page", "255U", "- 3", "-0x10"] + (["010"] if rng.random() < .05 else []))
            stmts.append(f"        {l} = {v};")
        if rng.random() < .2:
            stmts.append("        " + rng.choice([f"{l}++;", f"{l} += 1;", f"&{l};", f"g(&{l});", f"if ({l} == 2) {{ }}", f"x = {l} & 1;"]))
    if rng.random() < .1:
        stmts.append("        " + common.c_text(rng, 4))
    return f"void {name}(void) {{\n{decls}    while (1) {{\n" + "\n".join(stmts) + "\n    }\n}\n"


def args(rng):
    name = rng.choice(["func_80001000", "load"])
    return [source(rng, name if rng.random() < .95 else "other"), name, header(rng) if rng.random() < .85 else ""]


def members_args(rng):
    return [header(rng) + rng.choice(["", common.c_text(rng, 4)])]


FUNCTIONS = {"member_width_local.variants": args, "member_width_local.member_types": members_args}
