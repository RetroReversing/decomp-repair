"""Generators for zero_argument_repairs: `void helper(int); int sample(int x){int y; y=x; helper(y); return y+1;}` with the selected
callee `void helper(void){}`, parameter copies (`aliases`), and the module's decoys (effectful arguments, shadows, conditionals, macros,
extra definitions, escapes); `variants` and `aliases` take mutated sources, headers and callee texts."""
from modgen.common import mutate

SOURCE = 'void helper(int); int sample(int x){int y; y=x; helper(y); return y+1;}'
SELECTED = 'void helper(void){}'
MUT = [("helper(y)", "helper(x++)"), ("helper(y)", "helper(effect())"), ("helper(y)", "helper(x+1)"), ("helper(y)", "helper(&x)"), ("helper(y)", "helper(3)"),
       ("helper(y)", "helper(x)"), ("helper(y)", "helper(y,y)"), ("helper(y)", "helper()"), ("helper(y)", "escape(helper);helper(y)"), ("int x)", "int x, int (*helper)(int))"),
       ("int y;", "volatile int y;"), ("int y;", "short y;"), ("int y;", "unsigned int y;"), ("int y;", "s32 y;"), ("int y;", "int y, z;"), ("y=x;", "y=x; x++;"),
       ("y=x;", "y=x; (x)=2;"), ("y=x;", "y=x; x<<=1;"), ("y=x;", "y=x; escape(&x);"), ("y=x;", "y=x; y+=2;"), ("y=x;", "if(x) y=x;"), ("y=x;", "y=x; {int x=8; helper(y);}"),
       ("y=x;", "y=x; {struct Other {int v;} x; helper(y);}"), ("helper(y);", "for(;y<3;y++) helper(y);"), ("return y+1;", "return y;"), ("int sample(int x)", "int sample(int x, int w)"),
       ("void helper(int);", "void helper(int); void helper(int);"), ("void helper(int);", "void helper(int){}"), ("void helper(int);", "extern void helper(int);"),
       ("int y; y=x;", "int y; int z; y=x; z=y;"), ("helper(y);", "helper(y); helper(y);"), ("helper(y);", "helper(y); other(y);"), ("helper(y)", "{ helper(y); }"),
       ("void helper(int);", "int helper(int);"), ("void helper(int);", "#if FEATURE\nvoid helper(int);\n#endif")]
SEL_MUT = [("void helper(void){}", "void helper(){}"), ("void helper(void){}", "int helper(void){return 0;}"), ("void helper(void){}", "void helper(void){work();}"),
           ("void helper(void){}", "void helper(void){}void helper(void){}"), ("void helper(void){}", "void helper(int x){}"), ("void helper(void){}", "static void helper(void){return;}"),
           ("void helper(void){}", "#ifndef G\n#define G\ntypedef int Other;\n#endif\nvoid helper(void){}"), ("void helper(void){}", "#if FEATURE\nvoid helper(void){}\n#endif"),
           ("void helper(void){}", "static inline void helper(void) { }")]
HEADERS = ["", "", "", "", "typedef short s32;", "void helper(int);", "#define helper other", "#define y other", "#define void int", "extern int secret;", "typedef volatile int vint;",
           "#define S x"]
ALIAS_SRC = ["int sample(int x){int y; y=x; return y+1;}", "int sample(int x, int w){int y; int z; y=x; z=w; return y+z;}", "int sample(int x){int y; y=x; helper(y); return y;}",
             SOURCE]


def args(rng):
    src = mutate(rng, SOURCE, MUT, rounds=(0, 0, 1, 1, 2))
    sel = mutate(rng, SELECTED, SEL_MUT, rounds=(0, 0, 0, 1))
    if rng.random() < .1:
        sel = ""
    if rng.random() < .03:
        src = src.replace("}", "", 1)
    return [src, "sample" if rng.random() < .97 else "other", rng.choice(HEADERS), sel]


def alias_args(rng):
    a = args(rng)
    if rng.random() < .3:
        a[0] = mutate(rng, rng.choice(ALIAS_SRC), MUT, rounds=(0, 1, 1, 2))
    return a[:3]


FUNCTIONS = {"zero_argument_repairs.variants": args, "zero_argument_repairs.aliases": alias_args}
