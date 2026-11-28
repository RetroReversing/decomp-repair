"""Generators for call_arg_postinc_statement.variants: call statements with a `v++`/`v--` in an argument."""


def stmt(rng):
    v = rng.choice(["n", "i", "k", "p", "q"])
    step = rng.choice(["++", "++", "--"])
    arg = rng.choice([f"0xA9 + {v}{step}", f"ids[{v}{step}]", f"{v}{step}", f"{v} {step}", f"x, {v}{step}", f"a + {v}{step}, b",
                      f"{v}{step}, {v}", f"{v}{step}, i + base1, e->kind", f"rec->tab[{v}{step}]", f"(*q){step}"])
    callee = rng.choice(["func", "handler", "e->fn", "(*fp)", "(*(void (**)(u16)) (rec + 0x54))", "if", "sizeof", "obj.cb"])
    dest = rng.choice(["", "", "", f"{v} = ", "r = "])
    indent = rng.choice(["    ", "    ", "\t", "        ", ""])
    end = rng.choice([";", ";", " ;", "", ")"])
    return f"{indent}{dest}{callee}({arg}){end}"


def source(rng):
    decls = rng.sample(["s32 n;", "u8 i;", "int k;", "u32 p;", "char *q;", "unsigned short q2;", "volatile int w;", "register int r;", "s32 n2, m;"], rng.randint(2, 5))
    body = []
    for _ in range(rng.randint(1, 5)):
        body.append(stmt(rng))
        if rng.random() < .15:
            body.append(rng.choice(["    foo(&n);", "    if (a) {", "    }", "    n = 0;", "    x = n++;"]))
    params = rng.choice(["s32 a, s32 b", "int n, int i", "void", "u8 k, char *q"])
    src = f"void f({params}) {{\n    " + "\n    ".join(decls) + "\n" + "\n".join(body) + "\n}\n"
    return src


def args(rng):
    return [source(rng), rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"call_arg_postinc_statement.variants": args}
