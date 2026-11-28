"""Generators for volatile_member_pin (tests/module_diff.py)."""
NAME = "func_80001234"
FIELDS = ["s32 a;", "u16 b;", "u8 c;", "f32 d;", "s32 *e;", "u8 f[4];", "volatile s32 g;", "u32 h;", "s16 i;", "s32 j[2];",
          "unsigned int k;", "char l;", "double m;", "struct Foo n;", "u8 p;", "s32 q;"]
OFFS = {}


def layout():
    return None


def variants(rng):
    fields = rng.sample(FIELDS, rng.randint(4, 8))
    if rng.random() < .03:
        fields.append("u8 z[010];")
    if rng.random() < .1:
        fields.append(rng.choice(fields))
    members = []
    for f in fields:
        n = f.rstrip(";").split()[-1].split("[")[0].strip("*")
        members.append(n)
    pre = "typedef struct Rec {\n    " + "\n    ".join(fields) + "\n} Rec;\n"
    if rng.random() < .1:
        pre += "typedef struct { s32 x; } Other;\n"
    var = rng.choice(["rec", "cam", "p"])
    decl = "    Rec *%s = arg0;" % var
    stmts = []
    for _ in range(rng.randint(2, 7)):
        m = rng.choice(members)
        kind = rng.random()
        if kind < .35:
            stmts.append("    %s->%s = %s;" % (var, m, rng.choice(["1", "-1", "0", "foo"])))
        elif kind < .65:
            stmts.append("    x = %s->%s;" % (var, m))
        elif kind < .75:
            stmts.append("    %s->%s += 2;" % (var, m))
        elif kind < .85:
            off = rng.choice([0, 4, 6, 8, 12, 0x10, 0x14, 0x18, 0x20, 0x68, 8, 4])
            h = rng.choice(["0x%X" % off, str(off), "010"] if rng.random() < .03 else ["0x%X" % off, str(off)])
            stmts.append("    *(s32 *)((u8 *)%s + %s) = -1;" % (var, h))
        elif kind < .9:
            stmts.append("    foo(%s->%s);" % (var, m))
        elif kind < .94:
            stmts.append("    %s->%s = %s->%s + 1;" % (var, m, var, rng.choice(members)))
        elif kind < .97:
            stmts.append("    if (x) { y = 1; }")
        else:
            stmts.append("    %s" % rng.choice(["x = 1;", "return;", "}", "{"]))
    body = decl + "\n" + "\n".join(stmts)
    pp = "#define Q 1\n" if rng.random() < .05 else ""
    src = pre + "void %s(Rec *arg0) {\n%s\n%s}\n" % (NAME, pp + body, "")
    return [src, NAME if rng.random() < .95 else "nothere"]


FUNCTIONS = {"volatile_member_pin.variants": variants}
