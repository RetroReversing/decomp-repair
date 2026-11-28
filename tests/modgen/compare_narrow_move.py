"""Generators for compare_narrow_move (tests/module_diff.py): a narrow-returning callee compared with word locals."""


def source(rng):
    ret = rng.choice(["s16", "u8", "short", "unsigned char", "signed  short", "volatile s8", "int", "s16"])
    ext = rng.choice(["", "extern "])
    callee = rng.choice(["getVal", "getVal", "other"])
    ltype = rng.choice(["s32", "int", "u32", "unsigned int", "long", "s16"])
    names = rng.choice(["a", "a, b", "b, a", "a,b,c"])
    op = rng.choice(["<", ">", "<=", ">=", "==", "!=", "<<", ">>"])
    stmts = []
    for _ in range(rng.randint(1, 3)):
        left = rng.choice(["a", "b", "z"])
        call = f"{callee}({rng.choice(['', 'x', 'g(1), 2'])})"
        shape = rng.choice([f"if ({left} {op} {call}) {{ x = 1; }}", f"if ({call} {op} {left}) {{ x = 1; }}", f"y = {left} {op} {call};",
                            f"return {call} {op} {left};", f"if (({left} {op} {call}) && c) x = 2;", f"x = {call} {op} {left} ? 1 : 2;",
                            f"if ({left} {op} {call} + 1) x = 3;", f"if (v.{left} {op} {call}) x = 4;"])
        stmts.append("    " + shape)
    return f"{ext}{ret} {callee}({rng.choice(['int', 'void'])});\nvoid f(int x) {{\n    {ltype} {names};\n" + "\n".join(stmts) + "\n}\n"


def args(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"compare_narrow_move.variants": args}
