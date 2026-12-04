"""Generators for fence_unwrap_slide (tests/module_diff.py): straight-line runs with one-statement `do { } while (0)` fences."""
SIMPLE = ["x = 1;", "y = x + 2;", "total = 0;", "z += 3;", "flags |= 0x80;", "p->count = 4;", "buf[2] = x;", "w.f = 1;", "a = b == 2;", "x = f(y);",
          "{ x = 1; }", "x = 1; y = 2;"]
PLAIN = ["x = 1;", "y = x + 2;", "z = 3;", "M2C_FIELD(p, u8 *, 4) = 1;", "q = z;", "f(x);", "g();", "phase = 1.5f;", "w = a * 2;", "D_8007FC64 = 1;"]


def source(rng, name):
    stmts = []
    for _ in range(rng.randint(3, 9)):
        if rng.random() < .3:
            body = rng.choice(SIMPLE)
            sp = rng.choice([" ", "", "  "])
            fence = f"do{sp}{{{sp}{body}{sp}}}{sp}while{sp}({sp}0{sp}){sp};"
            if rng.random() < .1:
                fence = "/* m */ " + fence
            stmts.append(fence)
        else:
            stmts.append(rng.choice(PLAIN))
    ind = rng.choice(["    ", "\t", "  "])
    decls = "    s32 x;\n    s32 y;\n    s32 z;\n    s32 total;\n    s32 w;\n    f32 phase;\n"
    return f"void {name}(u8 *p, s32 a, s32 b) {{\n{decls}" + "\n".join(ind + s for s in stmts) + "\n}\n"


def args(rng):
    return [source(rng, "f"), rng.choice(["f"] * 19 + ["g"]), rng.choice(["", "", "typedef struct S { int a; } S;\n"])]


FUNCTIONS = {"fence_unwrap_slide.variants": args}
