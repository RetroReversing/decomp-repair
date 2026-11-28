"""Generators for measured_word_drafts (tests/module_diff.py): spimdisasm-shaped assembly for the three word shapes
(typed index lookup, indexed word comparison, mapped store) and m2c-style drafts."""

REGS = ["$v0", "$v1", "$t0", "$t1", "$t2", "$a2", "$a0", "$a1"]


def asm(lines):
    return "\n".join(f"/* {i * 4:X} {0x80000000 + i * 4:08X} {0x8C830000 + i:08X} */  {l}" for i, l in enumerate(lines)) + "\n"


def num(rng, v):
    return rng.choice([hex(v), str(v)]) if rng.random() < .7 else hex(v)


def lookup_case(rng):
    obj, idx, tab = rng.sample(REGS[:6], 3)
    if rng.random() < .05:
        idx = obj
    o, t, st = rng.choice([(0x10, 0x20, 0x14), (8, 0x18, 0xC)])
    z = rng.choice(["0", "", "0x0"])
    lines = [f"lw {obj}, {o}($a0)", f"lbu {idx}, {z}($a1)", f"lw {tab}, {t}({obj})", f"sll {idx}, {idx}, {rng.choice(['2', '0x2'])}",
             f"addu {idx}, {idx}, {tab}", f"lw {idx}, {z}({idx})", f"addu {obj}, {obj}, {idx}", "addiu $v0, $a1, 1", "jr $ra", f"sw {obj}, {st}($a0)"]
    if rng.random() < .1:
        lines.pop(rng.randrange(len(lines)))
    o2, t2, st2 = (o, t, st) if rng.random() < .85 else (o + 4, t, st)
    sig_ok = rng.random() < .9
    sig = "void *arg0, u8 *arg1" if sig_ok else "void *arg0, u8 arg1"
    src = (f"void *f({sig})\n{{\n    void *temp;\n" if False else "") + \
        f"void *f({sig})\n{{\n    temp = M2C_FIELD(arg0, void **, {hex(o2)});\n    M2C_FIELD(arg0, void **, {hex(st2)}) = (void *)(temp + *((*arg1 * 4) + M2C_FIELD(temp, s32 *, {hex(t2)})));\n    return arg1 + 1;\n}}\n"
    src = src.replace("temp", "local")
    return [src, "f", asm(lines), ""]


def comparison_case(rng):
    f, b, s = rng.sample(["$v0", "$v1", "$t0", "$t1"], 3)
    sym = rng.choice(["D_80100000", "gTable"])
    off = rng.choice([0x10, 0x20, 8])
    z = rng.choice(["0", "", "0x0"])
    lines = [f"lbu {f}, {z}($a0)", f"lui {b}, %hi({sym} + {num(rng, off)})", f"addiu {b}, {b}, %lo({sym} + {num(rng, off)})", f"lbu {s}, {z}($a1)",
             f"sll {f}, {f}, 2", f"addu {f}, {f}, {b}", f"sll {s}, {s}, 2", f"addu {s}, {s}, {b}", f"lw {f}, {z}({f})", f"lw {s}, {z}({s})", "jr $ra", f"sltu $v0, {s}, {f}"]
    if rng.random() < .1:
        lines.pop(rng.randrange(len(lines)))
    cast = rng.choice(["", "(char *)", "(char *) "])
    off2 = off if rng.random() < .9 else off + 4
    decl = rng.choice(["void *base;", "void *base;", "int base;"])
    src = (f"u32 f(u8 *x, u8 *y)\n{{\n    {decl}\n    base = {cast}&{sym} + {hex(off2)};\n    return (u32) *((*y * 4) + base) < (u32) *((*x * 4) + base);\n}}\n")
    if rng.random() < .1:
        src = src.replace("u8 *y", "u8 y")
    return [src, "f", asm(lines), rng.choice(["", "", "int __repair_score;"])]


def store_case(rng):
    base, addr, val = rng.sample(["$v0", "$v1", "$t0", "$a0", "$a1"], 3)
    lines = [f"lui {base}, %hi(D_A0000000)", f"or {base}, {addr}, {base}", f"sw {val}, %lo(D_A0000000)({base})"]
    if rng.random() < .15:
        lines.insert(0, "nop")
    if rng.random() < .1:
        lines += lines[-3:]
    t = rng.choice(["s32", "u32"])
    store = rng.choice(["*(addr | (s32) &D_A0000000)", "*( addr | (s32)&D_A0000000 )", "*(addr | (s32) &D_A0000000)"])
    decl = rng.choice(["extern M2C_UNK D_A0000000;", "extern M2C_UNK D_A0000000 ;", "extern s32 D_A0000000;"])
    body = f"    {store} = value;\n" + ("    D_A0000000;\n" if rng.random() < .08 else "")
    src = f"{decl}\nvoid f({t} addr, {rng.choice(['s32', 'u32', 'int'])} value)\n{{\n{body}}}\n"
    return [src, "f", asm(lines), rng.choice(["", "", "extern int D_A0000000;"])]


def args(rng):
    case = rng.choice([lookup_case, comparison_case, store_case])
    a = case(rng)
    if rng.random() < .05:
        a[2] = ""
    if rng.random() < .05:
        a[0] = a[0].replace("*(", "(")
    if rng.random() < .05:
        a[1] = "g"
    return a


FUNCTIONS = {"measured_word_drafts.variants": args}
