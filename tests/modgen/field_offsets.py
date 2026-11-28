"""Generators for field_offsets (tests/module_diff.py): struct definitions (tagged, typedef'd, nested, in the header or the source) and
functions reading `p->f`, `p->pos.x`, `a[i].f`, `p->next->hp`; MIPS load/store words for `pairs`; asm text for `variants`."""
import random as _random

from . import common

SIZES = {"s32": 4, "u32": 4, "f32": 4, "s16": 2, "u16": 2, "u8": 1, "s8": 1, "u64": 8, "f64": 8, "int": 4, "short": 2, "char": 1}
FIELD_TYPES = ["s32", "f32", "s16", "u8", "u32", "s32", "f32", "u16", "u64", "int"]


def layout(fields):
    """[(type, name, size, align, offset, count)] with plain scalars only (nested ones are skipped by name)."""
    out, at = [], 0
    for ty, name, count in fields:
        size = SIZES.get(ty, 4)
        at = (at + size - 1) // size * size
        out.append((ty, name, size, at, count))
        at += size * count
    return out


def struct_text(rng, tag, fields, style):
    lines = []
    for ty, name, count in fields:
        dims = f"[{count}]" if count > 1 else ""
        lines.append(f"    {ty} {name}{dims};")
    body = "\n".join(lines)
    if style == 0:
        return f"typedef struct {tag} {{\n{body}\n}} {tag}_t;\n"
    if style == 1:
        return f"struct {tag} {{\n{body}\n}};\n"
    if style == 2:
        return f"typedef struct {{\n{body}\n}} {tag};\n"
    return f"typedef struct {tag} {{\n{body}\n}} {tag};\n"


def make(rng):
    nf = rng.randint(2, 6)
    names = rng.sample(["a", "b", "hp", "x", "y", "flags", "id", "speed", "next", "vec"], nf)
    fields = [(rng.choice(FIELD_TYPES), n, 1 if rng.random() < .85 else rng.choice([2, 4])) for n in names]
    return fields


def case(rng):
    fields = make(rng)
    # a nested value struct and a pointer to the struct itself
    extra = []
    if rng.random() < .35:
        extra.append(("struct Vec", "pos", 1))
    if rng.random() < .3:
        extra.append(("struct Node *", "next", 1))
    if rng.random() < .05:
        extra.append((rng.choice(["union U", "s32 :", "void (*cb)(void)"]), "bad", 1))
    tag = rng.choice(["Node", "Actor", "Foo"])
    style = rng.randint(0, 3)
    all_fields = fields[:]
    for e in extra:
        all_fields.insert(rng.randint(0, len(all_fields)), e)
    vec = "struct Vec { s32 x; s32 y; };\n" if any(e[0] == "struct Vec" for e in extra) else ""
    if not vec and rng.random() < .3:
        vec = "typedef struct Vec { f32 x; f32 y; } Vec;\n"
    nodes = ""
    text_fields = []
    for ty, name, count in all_fields:
        if ty == "struct Node *":
            ty = f"struct {tag} *" if style in (0, 1, 3) else "struct Node *"
        text_fields.append((ty, name, count))
    if style == 1 or style == 3 or style == 0:
        pass
    sdef = vec + struct_text(rng, tag, text_fields, style)
    tname = {0: f"{tag}_t", 1: f"struct {tag}", 2: tag, 3: tag}[style]
    return fields, all_fields, sdef, tname, tag, style


def uses(rng, all_fields, tname, tag, style):
    ptr = rng.choice(["p", "q"])
    var = rng.choice(["a", "arr"])
    decl = [f"    {tname} *{ptr};"]
    if rng.random() < .4:
        decl.append(f"    {tname} {var}[4];")
    if rng.random() < .15:
        decl.append(f"    {tname} v;")
    lines = []
    for _ in range(rng.randint(1, 6)):
        ty, name, count = rng.choice(all_fields)
        target = rng.random()
        if ty == "struct Vec":
            expr = f"{ptr}->{name}.{rng.choice(['x', 'y', 'z'])}"
        elif count > 1:
            expr = f"{ptr}->{name}[{rng.randint(0, 3)}]"
        elif ty.endswith("*") and rng.random() < .6:
            expr = f"{ptr}->{name}->{rng.choice([f[1] for f in all_fields])}"
        elif target < .2 and len(decl) > 1 and decl[1].strip().endswith("[4];"):
            expr = f"{var}[i].{name}"
        elif target < .27:
            expr = f"{var if len(decl) > 1 else ptr}[i].{name}" if rng.random() < .5 else f"v.{name}"
        else:
            expr = f"{ptr}->{name}"
        lines.append("    " + rng.choice([f"{expr} = 1;", f"x = {expr};", f"{expr} += 2;", f"foo({expr});", f"{{ {expr}++; }}"]))
    if rng.random() < .1:
        lines.append("    // " + f"{ptr}->hp = 1;")
    return decl, lines


def source_case(rng):
    fields, all_fields, sdef, tname, tag, style = case(rng)
    decl, lines = uses(rng, all_fields, tname, tag, style)
    func = f"void func_80001234({tname} *arg0) {{\n" + "\n".join(decl + lines) + "\n}\n"
    in_header = rng.random() < .3
    header = sdef if in_header else ""
    source = (("" if in_header else sdef) + "\n" + func) if rng.random() < .97 else func
    return source, header, all_fields


def offsets_of(all_fields):
    lay = layout([(t, n, c) for t, n, c in all_fields if t in SIZES or t.endswith("*")])
    return [(n, at) for _, n, _, at, _ in lay]


def guess_offsets(rng, all_fields, source):
    """{old: new}: the layout offsets of the scalar fields that the source mentions, some shifted."""
    offs = sorted({at for n, at in offsets_of(all_fields) if n in source})
    if not offs or rng.random() < .1:
        offs = [rng.choice([0, 4, 8, 12, 16, 20, 24])]
    shift = rng.choice([4, 4, 8, 2, -4])
    picked = [o for o in offs if rng.random() < .8] or offs[:1]
    return {o: o + shift for o in picked}


def from_pairs_args(rng):
    source, header, all_fields = source_case(rng)
    return [source, header, guess_offsets(rng, all_fields, source)]


def asm_for(rng, all_fields, source):
    offs = sorted({at for n, at in offsets_of(all_fields) if n in source})
    shift = rng.choice([4, 4, 8])
    use = [o + shift for o in offs] if rng.random() < .75 else [o + rng.choice([0, 4, 8]) for o in offs]
    if rng.random() < .25 and use:
        use.append(rng.choice([0, 4, 0x10]))
    lines = []
    for o in use:
        text = hex(o) if rng.random() < .5 else str(o)
        reg = rng.choice(["a0", "a1", "v0", "s0", "sp", "gp", "fp", "29", "t0"])
        op = rng.choice(["lw", "sw", "lh", "lbu", "lwc1", "swc1", "sb", "ldc1", "addiu", "lw", "sw"])
        pre = rng.choice(["", "", "/* 123 80001000 8C820000 */ ", "/* x */\t"])
        lines.append(f"{pre}{op} $t1, {text}(${reg})")
    if rng.random() < .05:
        lines.append(rng.choice(["lw $t1, 010($a0)", "lw $t1, -0x4($a0)", "lw $t1, 0x4($a0) extra"]))
    return "\n".join(lines)


def variants_args(rng):
    source, header, all_fields = source_case(rng)
    return [source, "func_80001234", header, asm_for(rng, all_fields, source)]


def pairs_args(rng):
    n = rng.randint(0, 8)
    big = rng.random() < .6
    order = "big" if big else "little"
    comp, targ = bytearray(), bytearray()
    relocated = set()
    for i in range(n):
        op = rng.choice([35, 43, 32, 33, 36, 40, 41, 49, 57, 8, 15, 35, 43])
        rs = rng.choice([4, 5, 29, 28, 30, 16])
        rt = rng.randint(0, 31)
        old = rng.choice([0, 4, 8, 0x10, -4, 0x7ffc, 0x14])
        new = old + rng.choice([4, 4, 0, 8, -4]) if rng.random() < .85 else rng.choice([0x8000, 0x10, 0x20])
        word = lambda o: (op << 26) | (rs << 21) | (rt << 16) | (o & 0xffff)
        a, b = word(old), word(new)
        if rng.random() < .1:
            b = (b & 0xffff) | (rng.randint(0, 0x3ff) << 16) | (op << 26)
        comp += a.to_bytes(4, order)
        targ += b.to_bytes(4, order)
        if rng.random() < .1:
            relocated.add(i * 4)
    if rng.random() < .05:
        targ = targ[:-4]
    if rng.random() < .03:
        comp += b"\x00"
        targ += b"\x00"
    return [bytes(comp), bytes(targ), relocated, big]


FUNCTIONS = {"field_offsets.from_pairs": from_pairs_args, "field_offsets.variants": variants_args, "field_offsets.pairs": pairs_args}
