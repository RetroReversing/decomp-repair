"""Generators for stored_field_readback_index (tests/module_diff.py): a store of a number or local into a field, then
statements reading a table at that number, with harmless or harmful statements between."""


def args(rng):
    arrow = rng.random() < .6
    num = rng.choice(["1", "1", "2", "0x10", "70000", "3u"])
    use_local = rng.random() < .25
    val = "t" if use_local else num
    fld = rng.choice(["x70", "x70", "x74"])

    def lval(f, off):
        return f"D_800B3960->{f}" if arrow else f"M2C_FIELD(arg0, {rng.choice(['s32', 's32', 's16', 'f32'])} *, 0x{off:x})"
    kind_off = {"x70": 0x70, "x74": 0x74, "xB0": 0xB0, "xAC": 0xAC}
    # one spelling of the stored field, kept for the read-backs
    first = lval(fld, kind_off[fld])
    lines = [f"    {first} = {val};"] if True else []
    if use_local:
        lines.insert(0, f"    t = {num};")
    idx = {"1": "1", "2": "2", "0x10": "0x10", "70000": "70000", "3u": "3u"}[num]
    for _ in range(rng.randint(1, 5)):
        pick = rng.random()
        o = rng.choice(["xB0", "xAC", "x74", "x70"])
        if pick < .45:
            ix = val if use_local else (idx if arrow or rng.random() < .5 else f"(({idx} * 4) + &D_8014A928)")
            if use_local or arrow or "&" not in str(ix):
                rhs = f"D_8014A928[{ix}] / 2"
            else:
                rhs = f"(s32) *{ix} / 2"
            lines.append(f"    {lval(o, kind_off[o])} = {rhs};")
        elif pick < .6:
            lines.append(f"    {lval(o, kind_off[o])} = {rng.choice(['0', '5', 'u'])};")
        elif pick < .7:
            lines.append("    u = u + 1;")
        elif pick < .78:
            lines.append("    foo(1);")
        elif pick < .85:
            lines.append(f"    t = {rng.choice(['3', 'u'])};")
        elif pick < .9:
            lines.append("    arg0 = other;")
        elif pick < .95:
            lines.append(f"    i++;")
        else:
            lines.append("    while (u) {\n        q = D_8014A928[1];\n    }")
    src = ("typedef struct Obj { s32 x70; s32 x74; f32 xB0; f32 xAC; } Obj;\nextern Obj *D_800B3960;\nextern s32 D_8014A928[];\n"
           "void func_80082D00(Obj *arg0) {\n    s32 t;\n    s32 u;\n    f32 g;\n\n" + "\n".join(lines) + "\n}\n")
    return [src, rng.choice(["func_80082D00"] * 19 + ["nope"])]


FUNCTIONS = {"stored_field_readback_index.variants": args}
