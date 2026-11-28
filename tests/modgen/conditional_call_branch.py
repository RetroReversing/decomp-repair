"""Generators for conditional_call_branch: move a shared call into both arms of an adjacent conditional assignment."""
from . import common

NAMES = ["func_80001000", "step_voice", "dispatch"]
BASE_HDR = "typedef signed char s8;\ntypedef unsigned char u8;\ntypedef signed short s16;\ntypedef unsigned short u16;\ntypedef signed int s32;\ntypedef unsigned int u32;\n"


def source(rng, name):
    lines = []
    if rng.random() < 0.08:
        lines.append("#define COND_MACRO 1")
    if rng.random() < 0.06:
        lines.append("#define helper other_fn")
    cond_ty = rng.choice(["s32", "u8", "s16", "int", "char", "s32 *", "CustomType"])
    lines.append(f"void {name}({cond_ty} cond, s32 *out) {{")
    if rng.random() < 0.12:
        lines.append("    s32 x;")
    else:
        lines.append("    u32 x;")
    n_sites = rng.randint(1, 3)
    for k in range(n_sites):
        cond_name = "COND_MACRO" if (k == 0 and rng.random() < 0.08) else "cond"
        num = rng.choice(["1", "0x10U", "255L", "0"])
        if rng.random() < 0.15:
            lines.append(f"    if ({cond_name}) x = {num}; /* gap */")
        else:
            lines.append(f"    if ({cond_name}) x = {num};")
        call = rng.choice(["helper(out, x);", "foo(1, (2 + 3));", "if (1);", "sizeof(x);"])
        r = rng.random()
        if r < 0.35:
            lines.append(f"    {call}")
        elif r < 0.65:
            lines.append(f"    do {{ {call} }} while (0);")
        elif r < 0.85:
            lines.append(f"    do {{ do {{ {call} }} while (0UL); }} while (0);")
        else:
            depth = rng.choice([3, 14])
            lines.append("    " + "do { " * depth + call + " } while (0);" * depth)
    if rng.random() < 0.06:
        lines.append(rng.choice(["    asm(\"nop\");", "    setjmp(buf);", "    #pragma foo", "    int k = __LINE__;"]))
    if rng.random() < 0.12:
        lines.append("    " + common.c_text(rng, 3).replace("\n", " "))
    lines.append("}")
    return "\n".join(lines) + "\n"


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.92 else "other_fn"
    a = [source(rng, fn), name]
    if rng.random() < 0.25:
        return a
    hdr = rng.choice([BASE_HDR, BASE_HDR.replace("typedef signed int s32;\n", ""), "", None])
    a.append(hdr)
    return a


FUNCTIONS = {"conditional_call_branch.variants": args}
