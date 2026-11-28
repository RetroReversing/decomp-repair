"""Generators for wrap_reread_member (tests/module_diff.py): `L += K; if (L > C) { L -= C2; }` on struct members."""


def variants(rng):
    ty = rng.choice(["f32", "f32", "s16", "u8", "double", "s32", "void *", "volatile f32"])
    member = rng.choice(["angle", "pos", "t"])
    lv = rng.choice([f"objs[i].{member}", f"o->{member}", f"a.b.{member}", f"objs[i + 1].{member}", f"{member}", f"p -> {member}", f"o. {member}"])
    other = rng.choice([lv, lv, lv, lv.replace(member, "zz")])
    cmp_ = rng.choice(["<", ">", "<=", ">=", "=="])
    step, back = rng.choice(["+", "-"]), rng.choice(["+", "-"])
    k, c, c2 = rng.choice(["1.0f", "x", "0x10", "-1"]), rng.choice(["360.0f", "-5", "lim"]), rng.choice(["360.0f", "lim", "2"])
    brace = rng.random() < .8
    wrap = f"if ({lv} {cmp_} {c}) " + ("{\n        " if brace else "\n        ") + f"{other} {back}= {c2};" + ("\n    }" if brace else "")
    stmts = [f"    {lv} {step}= {k};", "    " + wrap]
    if rng.random() < .2:
        stmts = stmts + stmts
    decl = rng.choice([f"typedef struct {{ {ty} {member}; char pad[0x20]; }} Obj;", f"typedef struct {{ {ty} {member}; }} A;\ntypedef struct {{ {ty} {member}; }} B;",
                       f"typedef struct {{ volatile {ty} {member}; }} A;", f"struct S {{ {ty} {member}; }};", "typedef struct { int q; } Obj;"])
    src = decl + "\nextern Obj objs[];\n\nvoid spin(unsigned short i)\n{\n" + "\n".join(stmts) + "\n}\n"
    if rng.random() < .1:
        src = src.replace("    ", "    stepped = 1;\n    ", 1)
    return [src, "spin" if rng.random() < .95 else "nope"]


FUNCTIONS = {"wrap_reread_member.variants": variants}
