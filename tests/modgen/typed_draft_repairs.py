"""Generators for typed_draft_repairs: raw field macros over a typed record header, mostly resolvable to `p->member`."""
SCAL = ["u8", "s16", "u16", "u32", "f32", "u32", "int", "s8", "s32"]


def args(rng):
    name = rng.choice(["func_80001000", "f"])
    members = []
    for k in range(rng.randint(1, 5)):
        members.append((rng.choice(SCAL + ["u32 *"] * (rng.random() < .1) + ["Weird"] * (rng.random() < .05)), f"m{k}"))
    rec = "Rec"
    h = f"typedef struct {rec} {{\n" + "".join(f"    {t} {n};\n" for t, n in members) + f"}} {rec};\n"
    offs = []
    off = 0
    for t, n in members:
        size = 4 if t.endswith("*") else {"u8": 1, "s8": 1, "s16": 2, "u16": 2, "unsigned short": 2}.get(t, 4)
        off = (off + size - 1) // size * size
        offs.append((t, n, off))
        off += size
    macros = []
    for mn, ty in [("W", "u32"), ("H", "u16"), ("B", "u8"), ("F", "f32"), ("S", "s16"), ("I", "int")]:
        if rng.random() < .9:
            ty2 = ty if rng.random() < .97 else rng.choice(SCAL + ["Weird"])
            macros.append(f"#define {mn}(p, o) (*({ty2} *)((u8 *)p + o))\n")
    if rng.random() < .1:
        macros.append("#define X(p,q) q\n")
    if rng.random() < .05:
        h = "#pragma pack(1)\n" + h
    if rng.random() < .05:
        h += "volatile u8 v;\n"
    h += "".join(macros)
    uses = []
    for _ in range(rng.randint(1, 5)):
        t, n, o = rng.choice(offs)
        mac = {"u32": "W", "u16": "H", "u8": "B", "f32": "F", "s16": "S", "int": "I"}.get(t, "W") if rng.random() < .8 else rng.choice(["W", "H", "B", "F", "S", "I", "Q"])
        lit = rng.choice([hex(o), str(o), hex(o), hex(o), str(o), "0" + str(o) if o and rng.random() < .05 else str(o), hex(o + 1) if rng.random() < .2 else hex(o)])
        p = rng.choice(["a", "a", "a", "b", "c"])
        uses.append(rng.choice([f"    x = {mac}({p}, {lit});", f"    {mac}({p},{lit}) = 1;", f"    g({mac}( {p} , {lit} ));"]))
    params = rng.choice(["Rec *a, Rec *b", "Rec *a, u8 *b", "Rec *a", "Rec * a, int c", "Rec *a, Rec *b, s32 c"])
    decl = rng.choice(["", "", "", "    Rec *a;\n", "    int c;\n"])
    src = f"void {name}({params}) {{\n{decl}" + "\n".join(uses) + "\n}\n"
    return [src, name if rng.random() < .95 else "g", h]


FUNCTIONS = {"typed_draft_repairs.variants": args}
