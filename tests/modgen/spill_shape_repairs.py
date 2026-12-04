"""Generators for spill_shape_repairs (tests/module_diff.py): one function carrying some of the shapes each builder rewrites."""


def pieces(rng):
    decls, body = [], []
    if rng.random() < .5:
        t = rng.choice(["s32", "u8", "s16", "f32", "int", "unsigned char", "double"])
        body.append(rng.choice(["x = *(volatile %s *) &arg0;", "y = *( volatile %s * ) & arg1 + 1;", "x = *(volatile %s *)&q;"]) % t)
    if rng.random() < .5:
        q = rng.choice(["volatile ", ""])
        decls.append("    %sstruct { %s%s a; s32 b; u8 *c; %s%s d%s; } st;" % (q, rng.choice(["volatile ", ""]), rng.choice(["s32", "u8"]), rng.choice(["volatile ", ""]),
                                                                              rng.choice(["s16", "s32 *"]), rng.choice(["", "[4]"])))
        for _ in range(rng.randint(1, 5)):
            body.append(rng.choice(["st.a = arg0;", "st.b = arg1;", "st.b = 5;", "st.a = arg0;", "y = st.a + st.b;", "g(st.c);", "st . d = st.a;", "x = st.b;",
                                    "g(&st);", "st.a = x;", "st.a = arg0;", "y = st.d;"]))
    if rng.random() < .4:
        decls.append("    s32 t;")
        body += ["t = arg0;" if rng.random() < .85 else "t = arg2;", rng.choice(["h(1);", "x = 2;"]),
                 rng.choice(["x = (s8) t;", "(u16) t;", "y = ( short )t;", "x = (s8) t + t;", "x = t;"])]
        if rng.random() < .2:
            body.append("t = 5;")
    if rng.random() < .4:
        body += ["if (a) {", "    x = 1;", "}", "else", "if (b)", rng.choice(["{\n        x = 1;\n    }", "{ x = 1; }"]), "else", rng.choice(["{\n        x = 1;\n    }", "{ x =  1;}", "{\n        x = 2;\n    }"])]
    if rng.random() < .4:
        decls.append("    u8 flag;")
        body += ["flag = 0;", rng.choice(["flag = 1;", "flag = 2;", "flag = x;"]), rng.choice(["while (!flag);", "while (flag == 0);", "while ( ! flag ) ;", "while (flag);"])]
        if rng.random() < .15:
            body.append("p = &flag;")
    if rng.random() < .6:
        decls.append("    f32 z;")
        k = rng.choice(["1.5f", "2.5f", "0.0f", "1.5f"])
        run = [rng.choice(["x = a;", "y = b;", "w = 3;", "z = 1;", "x = f(a);", "y = x;"]) for _ in range(rng.randint(0, 3))]
        body += run + ["do", "{"] + [rng.choice([f"z = z * {k} + 2.5f;", f"w = w * {k};", f"y = {k} + 3.5f;", "x += 1;", "z = 0.0f * z;"]) for _ in range(rng.randint(1, 4))] + ["} while (z < 3);"]
    body.insert(rng.randint(0, len(body)), "")
    return decls, body


def args(rng):
    decls, body = pieces(rng)
    sig = rng.choice(["s32 arg0, s32 arg1, s32 arg2", "s32 arg0, s32 arg1, s32 arg2", "void", "s32 arg0"])
    head = ["void f(%s)" % sig, "{"] + decls
    src = "\n".join(head + ["    " + b if b else "" for b in body] + ["}"]) + "\n"
    if rng.random() < .1:
        src = src.replace("\n    ", "\n  ")
    return [src, rng.choice(["f"] * 25 + ["nope"])]


FUNCTIONS = {f"spill_shape_repairs.{n}": args for n in
             ("variants", "volatile_read_variants", "state_unwrap_variants", "narrow_copy_variants", "arm_collapse_variants",
              "flag_test_variants", "preloop_swap_variants", "constant_stage_variants")}
