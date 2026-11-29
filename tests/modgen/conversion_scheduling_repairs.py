"""Generators for conversion_scheduling_repairs.variants: one function holding some of the four shapes (a braced-arm assignment under -g with mfc1,
a narrow cast copied before a call whose prototype is narrow, a shared `n << K` temporary read as `<< K'`, narrow zero tests under sll/sra), with
the guards that stop each (macros, volatile, wrong arch, flags, mismatched prototypes)."""

TYPES = ["s32", "int", "u32", "unsigned int", "s16", "u8"]


def src(rng):
    decl, body = [], []
    names = ["a", "b", "c"]
    if rng.random() < .6:  # conversion tail
        t = rng.choice(["s32", "int", "u32", "float", "s16"])
        decl.append(f"    {t} v;\n")
        body.append(f"if (n > 1) {{\n        v = {rng.choice(['f1 * 2.0f', '(int) g', 'n + 1', 'sizeof(g)'])};\n    }}")
    if rng.random() < .6:  # delayed capture
        nt = rng.choice(["u8", "s8", "u16", "s16", "unsigned char", "int"])
        decl.append(f"    s32 d;\n")
        body.append(f"{rng.choice(['s32', 'int'])} d2 = ({nt}) {rng.choice(['n', 'a', 'zz'])};")
        r = rng.random()
        call = rng.choice(["use_narrow(d2);", "r = use_narrow(d2);", "use_narrow(d2, d2);", "use_narrow(d2, n);", "other(d2);", "use_narrow(&d2);", "use_narrow(d2 + 1);"])
        body.append(call)
        if r < .15:
            body.insert(len(body) - 1, "n = 3;")
        elif r < .25:
            body.insert(len(body) - 1, "{ s32 inner;")
    if rng.random() < .6:  # shared shift mask
        t = rng.choice(["u32", "s32", "int", "u8"])
        body.append(f"{t} idx = {rng.choice(['n << 2', 'n * 4', 'n * 8', 'a << 1', 'call(n) * 4', 'n * 3'])};")
        for _ in range(rng.randint(1, 3)):
            body.append(rng.choice([f"use(idx << {rng.randint(1, 3)});", "use(idx);", "tab[idx << 2] = 0;", "idx++;", "use(&idx);", f"if (n) {{\n        use(idx << 4);\n    }}"]))
    if rng.random() < .6:  # narrow zero tests
        t = rng.choice(["s8", "s16", "signed char", "u8", "short"])
        body.append(f"if ((({t}) a) == 0) {{\n        use(1);\n    }}")
        if rng.random() < .85:
            body.append(f"if ((({t}) a) != 0) {{\n        use(2);\n    }}")
        if rng.random() < .3:
            body.append(f"if ((({rng.choice(['s8', 's16'])}) b) == 0) {{\n        use(3);\n    }}")
    names_decl = "    s32 a;\n    s32 b;\n    s32 zz;\n    s32 r;\n"
    text = f"void f(s32 n, f32 f1) {{\n{names_decl}" + "".join(decl) + "".join(f"    {b}\n" for b in body) + "}\n"
    if rng.random() < .05:
        text = text.replace("    s32 a;", "    volatile s32 a;")
    if rng.random() < .05:
        text = "#define LINE __LINE__\n" + text
    return text


def args(rng):
    hdr = rng.choice(["void use_narrow(u8 x);\n", "void use_narrow(s16 x);\n", "void use_narrow(u8 x, u8 y);\n", "void use_narrow(u8 x, s32 y);\n", "", "void use_narrow(int x);\n",
                      "int use_narrow(u8 x);\n", "void use_narrow(unsigned char x);\n", "void use_narrow(s8 x);\n"])
    if rng.random() < .85:
        hdr = ("typedef signed int s32;\ntypedef unsigned int u32;\ntypedef signed char s8;\ntypedef unsigned char u8;\ntypedef short s16;\ntypedef unsigned short u16;\n"
               if rng.random() < .9 else "typedef signed int s32;\ntypedef long s16;\n") + hdr
    arch = rng.choice(["mips"] * 6 + ["arm", ""])
    asm = rng.choice(["mfc1 $v0, $f0\nsll $v0, $a0, 24\nsra $v0, $v0, 24\n", "sll $v0, $a0, 16\nsra $v0, $v0, 16\nmfc1 $v1, $f2\n", "mfc1 $v0, $f0\n", "", "sll $v0,$a0,0x18\nsra $v1,$v0,0x18\n"])
    flags = rng.choice([["-g"], ["-g2", "-O2"], ["-O2", "-g0"], ["-O2"], [], ["-g3", "-g0"], ["-g1"]])
    return [src(rng), rng.choice(["f"] * 24 + ["nope"]), hdr, arch, asm, flags]


FUNCTIONS = {"conversion_scheduling_repairs.variants": args}
