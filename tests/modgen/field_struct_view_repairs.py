"""Generators for field_struct_view_repairs (tests/module_diff.py): drafts with the M2C_FIELD macro and sources with printed or compact field accesses."""

POINTER_FORM = '#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))'
POINTER_SITE = '#define M2C_FIELD_PTR(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))'
MEMBER_FORM = ('#define M2C_FIELD(expr, type_ptr, offset) '
               '(((struct { __typeof__(*(type_ptr)0) v; } *)((s8 *)(expr) + (offset)))->v)')
KINDS = ["s32", "u8", "s16", "f32", "void *", "u32 *", "Foo", "Foo *", "void*", "unsigned char"]
BASES = ["D_80001000", "p", "gState", "base"]
OFFS = ["0x10", "12", "off", "0x74C"]


def access(rng):
    kind = rng.choice(KINDS)
    base = rng.choice(BASES)
    off = rng.choice(OFFS)
    r = rng.random()
    if r < .25:
        return f"M2C_FIELD({base}, {kind} *, {off})"
    if r < .5:
        return f"*(({kind} *) ((({rng.choice(['char', 'u8', 's8'])} *) {rng.choice([base, '(' + base + ')', '&' + base])}) + {off}))"
    if r < .6:
        return f"*(({kind} *) (((&{base}) + {off})))"
    if r < .8:
        return f"*({kind} *)(({rng.choice(['char', 'u8'])} *)({base}) + {off})"
    return f"*({kind} *)((char*){base} + {off})"


def body(rng):
    lines = []
    for k in range(rng.randint(1, 5)):
        a = access(rng)
        form = rng.random()
        if form < .35:
            lines.append(f"    {a} = {k};")
        elif form < .5:
            lines.append(f"    {a} {rng.choice(['+=', '|=', '<<=', '=='])} 2;")
        else:
            lines.append(f"    x{k} = {a} + 1;")
    return "\n".join(lines)


def args(rng):
    macro = rng.choice([POINTER_FORM, POINTER_FORM, MEMBER_FORM, "", POINTER_FORM + "\n" + POINTER_SITE, MEMBER_FORM + "\n" + POINTER_SITE])
    inner = "#define Q 1\n" if rng.random() < .05 else ""
    src = f"{macro}\n\nvoid f(s32 a) {{\n{inner}{body(rng)}\n}}\n"
    return [src, rng.choice(["f"] * 14 + ["zz"])]


def site_args(rng):
    s = args(rng)
    if rng.random() < .3:
        s.append(rng.choice([1, 2, 3, 0, 24]))
    return s


FUNCTIONS = {
    "field_struct_view_repairs.variants": args,
    "field_struct_view_repairs.printed_variants": args,
    "field_struct_view_repairs.site_variants": site_args,
}
