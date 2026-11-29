"""Generators for masked_stride_loop_weight: `stride = (arg & 0xFFFF) * 100;` before a backward-goto loop of indexed reloads, with spoilers."""
from . import common

NAMES = ["f", "func_80001234", "step"]
EDITS = [
    ("    stride =", "    arg++;\n    stride ="), ("    stride =", "    use(&arg);\n    stride ="),
    ("    stride =", "    if (arg)\n    stride ="), ("    s32 stride;", "    s32 stride;\n    { int x, stride; use(stride); }"),
    ("extern unsigned char table[];", "extern volatile unsigned char table[];"), ("(arg & 0xFFFF)", "(arg & 0xFFF)"),
    ("* 100;", "* 0x64;"), ("* 100;", "* 7;"), ("s32 arg", "u32 arg"), ("s32 arg", "int arg"), ("    s32 stride;\n", "    s32 stride;\n    s32 stride2;\n"),
    ("    s32 stride;\n", ""), ("    s32 stride;\n", "    s32 stride;\n    s32 stride;\n"), ("stride =", "arg ="), ("    call();\n", "    call(arg);\n"),
    ("    call();\n", "#ifdef X\n    call();\n#endif\n"), ("    call();\n", "    asm(\"nop\");\n"), ("loop: {", "loop: if (x) {"),
    ("stride =", "case 1: stride ="), ("table + stride", "table + stride * 2"), ("0xFFFF", "0xffff"), ("&&", "&"),
    ("    int value;", "    int value; int __repair_stride_mask;"), ("    int value;", "    int value, stride;"),
    ("void f", "int g(int a) { return a; }\nvoid f"), ("do", "do"),
]


def source(rng, name):
    arg = rng.choice(["arg", "a0", "idx"])
    s = rng.choice(["stride", "off"])
    mask = rng.choice(["0xFFFF", "0xFFFF", "0xffff"])
    mul = rng.choice(["100", "100", "0x64"])
    loads = "\n".join(f"    value = *(table + {s});\n    call();" for _ in range(rng.randint(1, 3)))
    src = (f"typedef signed int s32;\nextern unsigned char table[];\nvoid {name}(s32 {arg}) {{\n    s32 {s};\n    int value;\n"
           f"    {s} = ({arg} & {mask}) * {mul};\nloop: {{\n{loads}\n    value = *(table + {s});\n}}\n    if (value) goto loop;\n}}\n")
    src = src.replace("arg", arg) if arg != "arg" else src
    return common.mutate(rng, src, [(o.replace("arg", arg).replace("stride", s), n.replace("arg", arg).replace("stride", s)) for o, n in EDITS])


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.95 else "zz"
    a = [source(rng, fn), name]
    r = rng.random()
    if r < 0.2:
        return a
    hdr = rng.choice(["", "typedef int s32;", '#include "a.h"', "#define arg other", "#define int long", "#define __repair_stride_mask 1", "class C;"])
    a.append(hdr)
    if r < 0.55:
        return a
    a.append(rng.choice([None, [], ["-O1", "-G0"], [rng.choice(["-DX=1", "@rsp", "-include", "-Wp,x"])]]))
    return a


FUNCTIONS = {"masked_stride_loop_weight.variants": args}
