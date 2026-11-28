"""Generators for division_in_place: m2c's signed-division sign-bias block with the quotient in a local of its own."""
import random


def args(rng):
    name = rng.choice(["f"] * 9 + ["Foo::bar"])
    k = rng.choice([12, 12, 4, 8, 1, 3, 12, 4, 30, 31, 0])
    bias = (1 << k) - 1 if rng.random() < .93 else rng.choice([0, 7, 1 << k])
    num = lambda n: rng.choice([hex(n), hex(n), str(n), hex(n).upper().replace("0X", "0x"), f"{n}u", f"0x{n:x}L"])
    v, q = rng.choice([("var_s1", "temp_s1"), ("v", "q"), ("var_s1", "temp_s1"), ("v", "q"), ("a", "a"), ("v", "w")])
    ty = rng.choice(["s32", "int", "s16", "short", "signed int", "s32", "int", "u32", "unsigned int", "float"])
    e = rng.choice([f"{v} * 0x10CC", "x + 1", "(a + b) * 3", "foo(x)", f"{v} * 3", f"{v} * 0x10CC", "-x", "(x)", "x = 2", "f(1, 2)"])
    cast = rng.choice(["", "", "(s32) ", "(s32)"])
    braces = rng.random() < .65
    ifs = f"if ({v} < 0) {{\n        {v} += {num(bias)};\n    }}" if braces else f"if ({v} < 0)\n        {v} += {num(bias)};"
    site = f"    {v} = {e};\n    {ifs}\n    {q} = {cast}{v} >> {num(k)};\n"
    pre = rng.choice(["", "", "", "    g();\n", f"    {q} = 0;\n", "    if (x)\n"])
    post = rng.choice([f"    use({q});\n", f"    use({q});\n", f"    use({q});\n    use({v});\n", f"    {v} = {q} + 2;\n", "", f"    use({q} * 2);\n    use({q});\n"])
    decls = f"    {ty} {v};\n"
    if q != v:
        decls += rng.choice([f"    {ty} {q};\n", f"    {ty} {q};\n", f"    {ty} {q}; {ty} z;\n", f"    {rng.choice(['s16', 'int'])} {q};"])
    if rng.random() < .15:
        decls += "\n"
    src = f"void {name}(s32 x, s32 a, s32 b) {{\n{decls}{pre}{site}{post}}}\n"
    if rng.random() < .25:
        site2 = site.replace(v, "t1").replace(q, "t2")
        src = src.replace(post, "") + f"    {ty} t1;\n    {ty} t2;\n" if False else src
    return [src, name if rng.random() < .95 else "g"]


FUNCTIONS = {"division_in_place.variants": args}
