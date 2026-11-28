"""Generators for compare_load_weight (tests/module_diff.py): `if (G == K)` on a file-scope global, with parameters and locals as non-candidates."""

GLOBALS = ["D_800B2FE0", "gMode", "state", "D_80001000"]
TESTS = ["{g} == 1", "{g} != 0", "{g}==0x10", "{g} != -3", "{g} == 5u", "{g} == x", "{g} < 2", "{p} == 1", "{l} != 2", "{g} == 1L"]


def args(rng):
    g = rng.sample(GLOBALS, 2)
    decls = ""
    for x in g:
        decls += rng.choice([f"extern int {x};\n", f"int {x};\n", f"s32 {x} = 3;\n", f"extern u8 {x}[4];\n", f"static int {x};\n", "", f"extern int {x};\n"])
    stmts = []
    for _ in range(rng.randint(1, 4)):
        t = rng.choice(TESTS).format(g=rng.choice(g), p="arg", l="loc")
        pre = rng.choice(["", "", "call();\n    ", "} else "])
        stmt = f"if ({t}) {{ y = 1; }}"
        if pre.startswith("}"):
            stmts.append(f"if (z) {{ w = 2; {pre}{stmt} }}")
        else:
            stmts.append(pre + stmt)
    params = rng.choice(["int arg", "void", f"int arg, int {g[0]}", "int  arg"])
    local = rng.choice(["    int loc;\n", "    int loc, mode;\n", f"    int {g[1]};\n", ""])
    src = decls + f"void f({params}) {{\n{local}    " + "\n    ".join(stmts) + "\n}\n"
    if rng.random() < .1:
        src = src.replace("if (", "  if (", 1)
    return [src, rng.choice(["f"] * 9 + ["h"])]


FUNCTIONS = {"compare_load_weight.variants": args}
