"""Generators for gbi_macro_commands (tests/module_diff.py): m2c's display-list stores in the shapes of tests/test_gbi_macro_*.py
(a global cursor read into locals, M2C_FIELD uses of the global, a word stored in both arms, a parameter cursor, trailing
call arguments), built from a table of commands and mutated (a word dropped, a statement moved, a call between)."""
from decomprepair import gbi_macro_commands as g
from decomprepair.display_cursor_record_repairs import _records

CMDS = [
    ("0xE7000000", "0"), ("0xE6000000", "0"), ("0xE8000000", "0"), ("0xE9000000", "0"), ("0xDF000000", "0"), ("0xFD900000", "gTex"),
    ("0xFF100000", "(s32) img"), ("0xFE000000", "gTex"), ("0xF7000000", "0x00010001"), ("0xF5900000", "0x070C0300"),
    ("0xF2000000", "(((w * 4) & 0xFFF) << 0xC) | ((h * 4) & 0xFFF)"), ("0xF2000000", "0x000FC03C"),
    ("0xF4000000", "(((w * 4) & 0xFFF) << 0xC) | ((h * 4) & 0xFFF)"), ("0xF3000000", "0x073FF100"), ("0xF3000000", "(s32) (temp_a2 | 0x800)"),
    ("0xFA000000", "(((gTex >> 0x18) << 0x18) | (gTex & 0xFF0000) | (gTex & 0xFF00) | (gTex & 0xFF))"), ("0xFB000000", "0xFF80C0FF"),
    ("0xF9000000", "gTex"), ("0xF8000000", "0xFF000000"), ("0xE3001001", "lrs << 3"), ("0xE2001E01", "0x0C184B50"), ("0xDE000000", "gList"),
    ("0xDE010000", "gList + 8"), ("0xFC127E24", "0xFFFFF3FE"), ("0xF6000000", "0"), ("(w & 0xFF) | 0xF6000000", "(h & 0xFF) << 8"),
    ("0xD7000000", "0xFFFF8000"), ("0xD7000000 | (lvl << 0xB)", "(w << 0x10) | (h & 0xFFFF)"), ("0xF0000000", "(tile << 0x18) | 0x03FC000"),
    ("(arg0 & 0xFF) | 0x12000000", "arg1"), ("(((w * 4) & 0xFFF) << 0xC) | ((h * 4) & 0xFFF)", "w"), ("0xE1000000", "0"), ("temp_v0 << 0x10", "0"),
    ("(s32) (u8) gTex | 0xFA000000", "0x40"), ("0xFA00", "((w & 0xF) * 0x10)"),
]
RECTS = [
    [("0xE4000000 | (((w * 4) & 0xFFF) << 0xC) | ((h * 4) & 0xFFF)", "(((w * 4 + 32) & 0xFFF) << 0xC) | ((h * 4 + 32) & 0xFFF)"),
     ("0xE1000000", "(t3 << 0x10)"), ("0xF1000000", "0x04000400")],
    [("0xE4101010", "0x00202020"), ("0xE1000000", "0"), ("0xF1000000", "0x04000200")],
    [("0xE5101010", "0x00202020"), ("0xE1000000", "0"), ("0xF1000000", "0x04000200")],
    [("0xE4101010", "0x00202020"), ("0xB4000000", "0"), ("0xB3000000", "0x04000200")],
    [("0xE4101010", "0x00202020"), ("0xE1000000", "0"), ("0xF2000000", "0x04000200")],
]
HEADS = ["s32 w, s32 h, void *img", "s32 w, s32 h", "u8 *glyph, s32 w, s32 h"]
LOCALS = "    s32 *temp_v1;\n    s32 *temp_a3;\n    void *temp_a1;\n    s32 temp_a0;\n    s32 temp_a2;\n    s32 t3;\n    s32 lrs;\n    s32 temp_v0;\n"
FORMS = ["*((s32 *) (((char *) {p}) + {o})) = {v};"] * 4 + ["M2C_FIELD({p}, s32 *, {o}) = {v};", "*({p}) = {v};", "*((s32 **) (((char *) {p}) + {o})) = NULL;",
                                                              "*((s32 *) ((char *) ({p} + 8) + {o2})) = {v};"]


def hexo(rng, o):
    return rng.choice([hex(o), str(o), hex(o), "0%d" % o if rng.random() < .01 else str(o)])


def words(rng, cmds):
    out = []
    for w0, w1 in cmds:
        out.append((w0, w1))
    return out


def run_lines(rng, cur, local, cmds, adv_style, first_read=True):
    """One run on `local` (read from `cur`): the stores in m2c's order and the advances."""
    lines = [f"    {local} = {cur};"] if first_read else []
    stores = []
    for k, (w0, w1) in enumerate(cmds):
        for off, v in ((8 * k, w0), (8 * k + 4, w1)):
            form = rng.choice(FORMS)
            if off == 0 and "{o2}" in form:
                form = FORMS[0]
            if "{o2}" in form and off < 8:
                form = FORMS[0]
            if form.startswith("*({p})") and off != 0:
                form = FORMS[0]
            stores.append((off, form.format(p=local, o=hexo(rng, off), o2=hexo(rng, off - 8), v=v)))
    if rng.random() < .5:
        rng.shuffle(stores)
    elif rng.random() < .5:
        stores.sort(key=lambda s: (s[0] // 8, -s[0]))
    adv = []
    for k in range(len(cmds)):
        total = 8 * (k + 1)
        if adv_style == 0:
            adv.append(f"    {cur} = {local} + {hexo(rng, total)};")
        elif adv_style == 1:
            adv.append(f"    {cur} = {local} + {hexo(rng, total // 4)};")
        else:
            adv.append(f"    {cur} = {local} + {hexo(rng, total // 8)};" if rng.random() < .5 else f"    {cur} = {local} + {hexo(rng, total)};")
    out = lines
    n = len(stores)
    for i, (_, s) in enumerate(stores):
        out.append("    " + s)
        if rng.random() < .35 and adv:
            out.append(adv.pop(0))
    out += adv
    return out


def draft(rng):
    ctype = rng.choice(["s32 *", "s32 *", "void *", "Gfx *", "u8 *", "char *", "volatile s32 *"])
    ctype = ctype.replace("volatile s32 *", "s32 * volatile")
    cur = rng.choice(["sCursor", "gCursor"])
    size = 4 if ctype.startswith("s32") else 1
    adv_style = rng.choice([0, 0, 1, 2]) if size == 4 else rng.choice([0, 0, 0, 2])
    name = "f"
    nruns = rng.choice([1, 1, 1, 2, 2, 3])
    body = []
    for r in range(nruns):
        local = rng.choice(["temp_v1", "temp_a3", "temp_v1", "temp_a1"])
        cmds = [rng.choice(CMDS) for _ in range(rng.randint(1, 4))]
        if rng.random() < .3:
            cmds += rng.choice(RECTS)
            if rng.random() < .3:
                cmds.insert(0, rng.choice(CMDS))
        if rng.random() < .15:
            body.append("    temp_a0 = w >> 4;")
        if rng.random() < .15:
            body.append("    lrs = (w * h) & 0x7FF;")
        if rng.random() < .1:
            body.append("    temp_a2 = (((w * h) & 0x7FF) << 0xC) | 0x07000000;")
        body += run_lines(rng, cur, local, cmds, adv_style, first_read=rng.random() < .93)
        if rng.random() < .15:
            body.append(rng.choice(["    g2(w);", "    temp_v0 = g2(w);", f"    g3(0x60, {local}, temp_a2);", f"    g3(0x60, {local});"]))
    if rng.random() < .15:
        body.insert(rng.randrange(len(body) + 1), rng.choice(["    lrs = w;", "    t3 = glyph[0] << 5;", "    temp_v0 = w + 1;"]))
    if rng.random() < .12:  # a branch with a word in each arm
        i = rng.randrange(len(body) + 1)
        body.insert(i, "    if (w > 0) {\n        *((s32 *) (((char *) temp_a3) + 4)) = (s32) (temp_a2 | 1);\n    } else {\n        *((s32 *) (((char *) temp_a3) + 4)) = (s32) (temp_a2 | 2);\n    }")
    if rng.random() < .12:  # the global itself as the base
        i = rng.randrange(len(body) + 1)
        body.insert(i, rng.choice([f"    M2C_FIELD({cur}, s32 *, 8) = 0xE7000000;", f"    temp_v1 = {cur} + 8;", f"    M2C_FIELD({cur}, s32 *, 0) = 0xFD900000;\n    M2C_FIELD({cur}, s32 *, 4) = (s32) img;"]))
    if rng.random() < .1:
        i = rng.randrange(len(body) + 1)
        body.insert(i, rng.choice(["    if (w) {", "    }", "    label:", "    case 1:", "    return;", "    while (h) {"]))
    typedef = rng.choice(["", "", "", "typedef struct { s32 w0; s32 w1; } Rec;\n", "typedef struct { s32 w0; s32 w1; } Gfx;\n"])
    macro = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))\n" if rng.random() < .4 else ""
    proto = rng.choice(["", "", "M2C_UNK g3(M2C_UNK, void *, s32); /* extern */\n", "s32 g3(s32, void *);\n", "void g3(s32 a, void *b, s32 c);\n"])
    src = f"{macro}{typedef}{proto}extern {ctype}{cur};\nextern s32 gTex;\nvoid {name}({rng.choice(HEADS)})\n{{\n{LOCALS}" + "\n".join(body) + "\n}\n"
    return src, name, cur, ctype.strip(" volatile").replace(" ", "") if False else "void"


def source_args(rng):
    if rng.random() < .5:
        return seed_args(rng)
    src, name, cur, kind = draft(rng)
    return src, name if rng.random() < .97 else "zz", rng.choice(["", "", "", "typedef struct { s32 w0, w1; } Gfx;", "int words;"])


def param_source(rng):
    cmds = [rng.choice(CMDS) for _ in range(rng.randint(1, 3))]
    lines = ["    temp_a3 = *arg0;", "    temp_a3_2 = temp_a3 + 8;"]
    k = 0
    for i, (w0, w1) in enumerate(cmds):
        base = "temp_a3" if i == 0 else "temp_a3_2"
        for off, v in ((0, w0), (4, w1)):
            lines.append(rng.choice(["    *((s32 *) (((char *) %s) + %s)) = %s;", "    *((s32 *) (((char *) %s) + %s)) = %s;", "    *((s32 **) (((char *) %s) + %s)) = %s;"]) % (base, hexo(rng, off), v.replace("gTex", "arg4")))
        if rng.random() < .4:
            lines.append(rng.choice(["    temp_t0 = arg1 & 0xFFF; temp_a3 = temp_a3_2 + 8;", "    arg4 = temp_t0 + 1;", "    temp_t0 = arg1 + 1;"]))
    lines.append(rng.choice(["    *arg0 = temp_a3 + 8;", "    *arg0 = temp_a3 + 8;", "    *arg0 = temp_a3_2 + 0x10;", ""]))
    if rng.random() < .1:
        lines.insert(3, "    if (arg1) {")
    decl = "    void *temp_a3;\n    void *temp_a3_2;\n    s32 temp_t0;\n"
    param = rng.choice(["void **arg0", "void **arg0", "Gfx **arg0", "s32 **arg0", "void *arg0"])
    return f"void draw({param}, s32 arg1, s32 arg4) {{\n{decl}\n" + "\n".join(lines) + "\n}\n"


SEEDS = {}


def seeds():
    if not SEEDS:
        from modgen.common import test_constants
        for mod in ("gbi_macro_commands", "gbi_macro_param_cursor"):
            SEEDS.update({mod + "." + k: v for k, v in test_constants(mod).items() if k != "HOST" and "{" in v})
    return SEEDS


EDITS = [("0xE7000000", "0xFA000000"), ("= 0;", "= gTex;"), ("sCursor = temp_a1;", "sCursor = temp_a1 + 8;"), ("g3(0x60, temp_a1, temp_a2);", "g3(0x60, temp_a1);"),
         ("    g3(0x60, temp_a1, temp_a2);\n", "    g3(0x60, temp_a1, temp_a2);\n    g3(1, temp_a3);\n"), ("temp_v1 + 0x10;", "temp_v1 + 8;"), ("} else {", "} else if (h) {"),
         ("*arg0 = temp_a3 + 8;", "*arg0 = temp_a3 + 0x10;"), ("temp_t0 | 0xF4000000", "0xE40A0140"), ("arg4 & 0xFFF", "0"), ("0xE1000000", "0xB4000000"), ("0xF1000000", "0xB3000000"),
         ("var_a2 = sCursor;", "var_a2 = sCursor;\n        w = 1;"), ("0x04000200", "w"), ("(s32 *) (((char *) temp_a3) + 4)", "(s32 **) (((char *) temp_a3) + 4)"),
         ("+ 0xC)) =", "+ 0xC)) = 1 +"), ("    sCursor = var_a2 + 0x18;\n", ""), ("*var_a2 =", "*var_a2 = 0 |")]


def seeded(rng, key=None):
    from modgen.common import mutate
    pool = seeds()
    k = key or (rng.choice(sorted(pool)) if rng.random() < .6 else rng.choice(["gbi_macro_commands.DIRECT", "gbi_macro_commands.RECTANGLE"]))
    return mutate(rng, pool[k], EDITS, rounds=(0, 0, 1, 1, 2, 3)), k


def seed_args(rng):
    src, k = seeded(rng)
    names = {"DRAFT": "f", "RECTANGLE": "r", "DIRECT": "d", "SOURCE": "draw"}
    name = names.get(k.split(".")[1], "f")
    return [src, name if rng.random() < .97 else "f", rng.choice(["", "", "int x;"])]


def seed_cursor(rng):
    src, k = seeded(rng)
    names = {"DRAFT": "f", "RECTANGLE": "r", "DIRECT": "d", "SOURCE": "draw"}
    return [src, names.get(k.split(".")[1], "f"), "sCursor"]


def param_args(rng):
    if rng.random() < .5:
        return seed_args(rng)
    if rng.random() < .55:
        return [param_source(rng), "draw", rng.choice(["", "", "typedef struct { s32 w0; } Gfx;"])]
    src, name, cur, kind = draft(rng)
    return [src, name, ""]


def reads_args(rng):
    if rng.random() < .6:
        return seed_cursor(rng) + [rng.choice(["void", "s32", "u8"])]
    src, name, cur, kind = draft(rng)
    return [src, name if rng.random() < .97 else "zz", cur if rng.random() < .96 else "other", rng.choice(["void", "void", "s32", "u8"])]


def trim_args(rng):
    if rng.random() < .6:
        return seed_cursor(rng)
    src, name, cur, kind = draft(rng)
    return [src, name, cur if rng.random() < .96 else "other"]


def reused_args(rng):
    if rng.random() < .6:
        return seed_args(rng)[:2]
    src, name, cur, kind = draft(rng)
    return [src.replace("if (w > 0)", "w = w + 1;\n    arg = w"), name]


def head_args(rng):
    return trim_args(rng)


def wrap_records(fn):
    def run(source, name, cursor):
        from decomprepair.integer_repair_support import view
        part = view(source, name)
        return fn(source, name, cursor, _records(part.clean[:part.opening])) if part else source
    return run


def wrap_arm(source, name, cursor):
    from decomprepair.integer_repair_support import view
    part = view(source, name)
    return g._arm_stores(source, name, _records(part.clean[:part.opening])) if part else source


def number_args(rng):
    e = rng.choice(["0xE7000000", "(0xFF)", "((int) 0x10)", "12u", "0x10UL", "foo", "(s32) (4)", "0010", "00", "0", "-1", "(u32) 0xFFFFFFFFFF", "0x12 + 1", ""])
    return [rng.choice(["", " ", "("]) + e + rng.choice(["", " ", ")"]) if rng.random() < .3 else e]


FUNCTIONS = {
    "gbi_macro_commands.variants": source_args,
    "gbi_macro_commands._variants": source_args,
    "gbi_macro_commands._parameter_cursor": param_args,
    "gbi_macro_commands._explicit_reads": reads_args,
    "gbi_macro_commands._trim_arguments": trim_args,
    "gbi_macro_commands._split_reused": reused_args,
    "gbi_macro_commands._distribute": trim_args,
    "gbi_macro_commands._arm_stores": trim_args,
    "gbi_macro_commands._number": number_args,
    "gbi_macro_commands._strip": number_args,
}
WRAPPERS = {
    "gbi_macro_commands._distribute": wrap_records(g._distribute),
    "gbi_macro_commands._arm_stores": lambda source, name, cursor: wrap_arm(source, name, cursor),
    "gbi_macro_commands._parameter_cursor": g._parameter_cursor,
}
