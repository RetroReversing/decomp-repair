"""Generators for signed_shift_operand: `OPERAND >> K` over unsigned locals, calls, casts and members, with and without target assembly."""


def args(rng):
    ty = rng.choice(["u32", "unsigned", "unsigned int", "unsigned long", "register u32", "s32", "int"])
    decl = rng.choice([f"{ty} a;", f"{ty} a, b;", f"{ty} a = 1;", f"{ty} *p;"])
    sh = lambda: rng.choice(["3", "8", "0x10", "16", "2u"])
    forms = ["x = (a - b + 8) >> {s};", "x = a >> {s};", "x = (s32) a >> {s};", "x = foo(a) >> {s};", "x = (int)(a + 1) >> {s};", "x = s->a >> {s};",
             "x = b >> {s};", "if ((a + b) >> {s}) {{ y = 1; }}", "return (a & 0xFF) >> {s};", "x = (a) >> {s};", "x = (a + b) >> {s} | (a + b) >> 2;",
             "x = ((a) >> {s}) + (b >> {s});", "x = (long) a >> {s};", "x = a   >>   {s};", "x = (a >> 2) >> {s};"]
    stmts = [rng.choice(forms).format(s=sh()) for _ in range(rng.randint(1, 5))]
    src = "void f(u32 arg, int b) {\n    " + decl + "\n    " + "\n    ".join(stmts) + "\n}\n"
    asm = rng.choice(["", "", "sra $v0, $v1, 3", "srl $v0, $v1, 3", "usra"])
    return [src, rng.choice(["f"] * 12 + ["g"]), rng.choice(["", "u32 h;"]), asm]


FUNCTIONS = {"signed_shift_operand.variants": args}
