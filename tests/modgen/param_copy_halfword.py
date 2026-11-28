"""Generators for param_copy_halfword (tests/module_diff.py): a digit drawer copying word parameters into locals masked at the call."""
from . import common

MASKS = ["0xFFFF", "0xffff", "65535", "0XFFFF", "0xFFF", "0xFFFFF", "0xFFFF"]


def source(rng, name):
    ptype = [rng.choice(["s32", "s32", "u32", "int", "unsigned int", "unsigned", "f32", "s16", "s64"]) for _ in range(4)]
    pnames = ["arg0", "arg1", "arg2", "arg3"]
    params = ", ".join(f"{t} {n}" for t, n in zip(ptype, pnames))
    if rng.random() < .05:
        params = "void *p, " + params
    ls = [("s1", "arg1"), ("s2", "arg2"), ("s3", rng.choice(["arg3", "arg1"]))]
    decl = "".join(f"    {rng.choice(['s32', 'u32', 'int', 's32'])} {l};\n" for l, _ in ls)
    if rng.random() < .1:
        decl = decl.replace("s3;", "s3, x;")
    copies = "".join(f"    {l} = {p};\n" for l, p in ls if rng.random() < .9)
    mask = lambda: rng.choice(MASKS)
    call = rng.choice([f"g(&val, s1 & {mask()}, s2 & {mask()}, s3 & {mask()});", f"g(s1 & {mask()}, s2 & {mask()});",
                       f"g(&val, s1 & {mask()}, s2);", f"g(s1, s1 & {mask()});", f"g(x = s1 & {mask()});", f"g(s1 &{mask()} , s2 & {mask()})"])
    adds = "".join(f"        {l} += {rng.choice(['arg3', 'arg0', 'x', 'arg1'])};\n" for l in ["s1", "s2"] if rng.random() < .7)
    loop = rng.choice([f"    do {{\n        {call}\n{adds}    }} while (--arg0 > 0);\n", f"    {call}\n{adds}"])
    extra = rng.choice(["", "", "    " + common.c_text(rng, 3) + "\n", "#ifdef X\n    s1 = 0;\n#endif\n"])
    return f"void {name}({params}) {{\n{decl}{copies}{extra}{loop}}}\n"


def args(rng):
    name = rng.choice(["func_80001000", "draw"])
    return [source(rng, name if rng.random() < .95 else "other"), name]


FUNCTIONS = {"param_copy_halfword.variants": args}
