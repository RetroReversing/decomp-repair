"""Generators for compiler_shape_repairs: halfword+byte copies between byte arrays, typed record addresses, one-shot loops, void pointer scopes, array address sharing."""
from decomprepair import compiler_shape_repairs as csr

REC_TYPES = ["u8", "s16", "u16", "s32", "f32", "u32 *", "char", "int"]


def header(rng):
    if rng.random() < .25:
        return ""
    members = []
    for k in range(rng.randint(1, 5)):
        t = rng.choice(REC_TYPES)
        arr = rng.choice(["", "", "[4]", "[0x10]", "[010]"])
        members.append(f"    {t} m{k}{arr};")
    if rng.random() < .1:
        members.append("    Weird w;")
    pk = "#pragma pack(1)\n" if rng.random() < .05 else ""
    h = f"{pk}typedef struct Rec {{\n" + "\n".join(members) + "\n} Rec;\n"
    if rng.random() < .4:
        h += rng.choice(["u8 dst[8];\n", "extern char src[4];\n", "s8 dst[2];\n", "#define dst dst2\n", "volatile u8 src[8];\n"])
    return h


def body_lines(rng, hdr):
    lines = []
    for _ in range(rng.randint(1, 5)):
        k = rng.random()
        if k < .2:
            d, s = rng.choice([("dst", "src"), ("src", "dst"), ("dst", "dst")])
            t = rng.choice(["s16", "u16", "short", "unsigned short"])
            lines.append(f"    *({t} *){d} = *({t} *){s}; {d}[2] = {s}[2];")
        elif k < .45:
            ty = rng.choice(["u8", "s16", "int", "u32 *", "f32"])
            off = rng.choice(["0", "4", "8", "2", "0x10", "1", "012"])
            lines.append(f"    x = *({ty} *)((char *)p + {off});")
        elif k < .6:
            lines.append("    do {\n        a = 1;\n    } while (0);")
        elif k < .65:
            lines.append("    do {\n        int z;\n        a = 1;\n        if (c) break;\n    } while (0);")
        elif k < .8:
            v = rng.choice(["vp", "q"])
            lines.append(f"    {v} = &buf;\n    use({v});\n    use2({v});")
        else:
            idx = rng.choice([1, 2, 4, 9999])
            lines.append(f"    p1 = &arr[{idx}];\n    p2 = &arr[0];")
    return lines


def args(rng):
    name = rng.choice(["f"] * 9 + ["g"])
    hdr = header(rng)
    decls = rng.choice(["", "    void *vp;\n", "    void * vp;\n    u8 dst[8];\n"]) + rng.choice(["", "    s32 *p1;\n    s32 *p2;\n    s32 arr[8];\n", "    int *p1;\n    int *p2;\n    s32 arr[2];\n"])
    decls += rng.choice(["", "    u8 dst[8];\n    char src[4];\n", "    s8 dst[2];\n"])
    if rng.random() < .1:
        decls += "    volatile u8 y;\n"
    src = f"void {name}(Rec *p) {{\n{decls}" + "\n".join(body_lines(rng, hdr)) + "\n}\n"
    if rng.random() < .2:
        src = "char dst[16];\nu8 src[16];\n" + src
    arch = rng.choice(["mips", "mips", "ppc", "x86", "arm", "thumb", "sh", None])
    return src, name if rng.random() < .95 else "h", arch, hdr


def v_args(rng):
    s, n, a, h = args(rng)
    return [s, n, a, h]


def s_args(rng):
    s, n, a, h = args(rng)
    return [s, n, h]


def f_args(rng):
    return [header(rng)]


def d_args(rng):
    drafts = []
    for _ in range(rng.randint(0, 3)):
        s, n, a, h = args(rng)
        drafts.append([rng.choice(["m2c", "draft"]), s])
    s, n, a, h = args(rng)
    return [drafts, n, h]


WRAPPERS = {
    "compiler_shape_repairs.variants": lambda s, n, a, h: csr.variants(s, n, a, header=h),
    "compiler_shape_repairs.machine_draft_copies": lambda d, n, h: list(csr.machine_draft_copies([tuple(x) for x in d], n, h)),
}

FUNCTIONS = {
    "compiler_shape_repairs.variants": v_args,
    "compiler_shape_repairs.small_copies": s_args,
    "compiler_shape_repairs.fields": f_args,
    "compiler_shape_repairs.machine_draft_copies": d_args,
}
