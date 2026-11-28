"""Generators for record_member_plain (tests/module_diff.py): one-member record typedefs and `((Rec *) p)->value` sites."""

KINDS = ["f32", "int", "s16", "unsigned char", "u8 *", "void *", "struct", "typedef", "char  *", "u32"]


def args(rng):
    recs = []
    for i in range(rng.choice([1, 1, 2, 3])):
        pad = rng.choice(["", "", "unsigned char pad[44]; ", "u8 pad[0x10]; ", "char x[8]; ", "unsigned char pad[08]; " if rng.random() < .05 else "s8 p[4]; "])
        kind = rng.choice(KINDS[:6] * 3 + KINDS)
        member = rng.choice(["value", "value", "v", "member"])
        name = rng.choice(["Rec2C", "Rec3C", "RecA", "R"]) + (str(i) if rng.random() < .5 else "")
        recs.append((name, member, rng.choice([f"typedef struct {{ {pad}{kind} {member}; }} {name};", f"typedef struct Tag {{ {pad}{kind} {member}; }} {name};",
                                               f"typedef struct{{{pad}{kind} {member};}}{name};"])))
    if rng.random() < .15:
        recs.append(recs[0])
    stmts = []
    for _ in range(rng.randint(1, 6)):
        name, member, _ = rng.choice(recs)
        base = rng.choice(["a", "b", "(p + 4)", "(a)", "a->next", "x", "(char *) a", "*pp"])
        sp = rng.choice(["", " "])
        ref = f"((({name} *){sp}{base}))->{member}" if rng.random() < .1 else f"(({name} *){sp}{base})->{member}"
        if rng.random() < .05:
            ref = f"(({name} *) {base}) -> {member}x"
        stmt = rng.choice([f"D_1 = {ref};", f"{ref} = 0;", f"g({ref} + 1);", f"{ref} += 2;", f"if ({ref} == 3) {{ h(); }}", f"{ref} == 4;"])
        stmts.append("  " + stmt)
    pre = "\n".join(r[2] for r in recs)
    if rng.random() < .1:
        pre = "// comment\n" + pre
    macro = "#define M 1\n" if rng.random() < .05 else ""
    after = rng.choice([""] * 4 + ["typedef struct { int value; } Late;\n"])
    src = f"{pre}\n{after}{macro}void f(void *a, void *b)\n{{\n" + "\n".join(stmts) + "\n}\n"
    return [src, rng.choice(["f"] * 15 + ["g"])]


FUNCTIONS = {"record_member_plain.variants": args}
