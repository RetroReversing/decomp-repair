"""Generators for tested_pointer_argument (tests/module_diff.py): `if (*E == ..)` tests followed by calls to prototyped callees."""

VALUES = ["names.p[i]", "p", "s->name", "buf", "q->a.b", "arr[i]"]
PROTOS = ["void stub(int a);", "extern void stub(char *path);", "void stub(void);", "void stub();", "void stub(f32 x);", "int stub(int a, ...);",
          "extern int stub (int a) ;", "static void stub(s32 a);"]


def args(rng):
    value = rng.choice(VALUES)
    decls = "".join(p + "\n" for p in rng.sample(PROTOS, rng.randint(1, 2)))
    test = rng.choice([f"if (*{value} == ' ')", f"if ({value}[0] != 0)", f"if (*{value} != 3)", f"if ( * {value}  == 1 )", f"if ({value}[1] == 1)"])
    call = rng.choice([f"stub(path);", f"stub({value});", "stub(path, 2);", "stub();", "other(path);", "stub (a + 1);", "x = stub(path) + stub(p);"])
    src = decls + "void f(char *path) {\n    " + test + " {\n        " + call + "\n    }\n    " + rng.choice(["stub(path);", "", "stub(1);"]) + "\n}\n"
    if rng.random() < .1:
        src = src.replace("void stub", "void  /* c */ stub", 1)
    return [src, rng.choice(["f"] * 9 + ["g"]), rng.choice(["mips", "mips", "", "arm", "mipsel", "x86"])] + ([rng.choice([1, 2, 12])] if rng.random() < .15 else [])


FUNCTIONS = {"tested_pointer_argument.variants": args}
