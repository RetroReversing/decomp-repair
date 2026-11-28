"""Generators for float_stack_call_reuse (tests/module_diff.py): a three-load float copy through a helper plus the MIPS stack-store assembly."""
from . import common


def asm(rng):
    a0, a1 = rng.choice([("$fa0", "$fa1"), ("$f12", "$f14")])
    base = "$a1"
    t = "$f4"
    lines = [f"lwc1 {a0}, {rng.choice(['0', '0x0', ''])}({base})", f"swc1 {a0}, {rng.choice(['0x10', '16'])}($sp)",
             f"lwc1 {t}, {rng.choice(['4', '0x4'])}({base})", f"swc1 {t if rng.random() < .93 else '$f6'}, 0x14($sp)",
             f"lwc1 {a1}, {rng.choice(['8', '0x8'])}({base})", "jal func_80001000", f"swc1 {a1}, 0x18($sp)"]
    if rng.random() < .1:
        del lines[rng.randint(0, 6)]
    sep = rng.choice(["\n", "\n", "\n  ", "\n/* 1 */\n"])
    return sep.join(lines)


def source(rng):
    fl = rng.choice(["float", "f32"])
    h = "rd"
    first, mid, last = rng.sample(["x", "y", "z", "w"], 3)
    if rng.random() < .1:
        last = first
    base = rng.choice(["p", "v"])
    off = rng.choice(["offset", "o"])
    helper = (f"static const {fl} {h}(const {fl} *b, int {off})\n{{\n    return *((const {fl} *)(((char *)b) + {off}));\n}}\n"
              if rng.random() < .85 else f"static const float {h}(const float *b, int o)\n{{\n    return b[o];\n}}\n")
    if "(((char" in helper and rng.random() < .1:
        helper = helper.replace("b)", "q)", 1)
    if rng.random() < .1:
        helper = helper.replace(f"{off}));", f"{off}) );")
    sep = rng.choice([" ", "\n    "])
    decl = "".join(f"    volatile {rng.choice(['float', 'f32'])} {n};\n" if rng.random() < .93 else "" for n in (first, mid, last))
    params = f"const {rng.choice(['float', 'f32'])} *{base}" if rng.random() < .9 else f"float *{base}"
    r2 = rng.choice([0, 4]) if rng.random() < .1 else 4
    copy = f"{first} = {h}({base}, 0);{sep}{mid} = {h if rng.random() < .93 else 'rx'}({base}, {r2});{sep}{last} = {h}({base}, 8);"
    nxt = rng.choice([f"res = g({mid}, k({base}[0], {base}[2]));", f"res = g({mid}, k({base}[0], {base}[1]));", f"res = h({mid}, k( {base} [ 0 ] , {base} [ 2 ] ) );",
                      f"res = m(1) + g({mid}, k({base}[0], {base}[2]));", f"res = g({last}, k({base}[0], {base}[2]));", "res = 0;"])
    body = decl + "    " + copy + "\n    " + nxt + "\n" + (common.c_text(rng, 3) if rng.random() < .2 else "")
    return f"{helper}\nvoid f({params})\n{{\n{body}}}\n"


def variants(rng):
    return [source(rng), rng.choice(["f"] * 19 + ["g"]), rng.choice(["mips"] * 19 + ["ppc"]), asm(rng)] + ([rng.choice(["", "__repair_float_x", "int __repair_float_z_;"])] if rng.random() < .3 else [])


FUNCTIONS = {"float_stack_call_reuse.variants": variants}
