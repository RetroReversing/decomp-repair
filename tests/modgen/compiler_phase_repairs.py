"""Generators for compiler_phase_repairs: the module's homemade sources (a latch with dead scratch locals, a multiply/add and an explicit
word conversion OR, an address snapshot over a byte table, a byte pointer plus an index, a loop reading a table/const double) with random
mutations (volatile, address-of, sizeof, short types, macros, other architectures) so every family fires and declines."""
from modgen.common import mutate

LOOP = 'void f(void) { unsigned int i; unsigned int x; unsigned int y; i=0; do { x=i+3; y=i+4; use(x,y); i=i+1; } while(i<3); }'
STAGE = 'void f(void){unsigned int a;unsigned int b;unsigned int x;a=3;b=4;x=(a*8)+b;use(x);}'
CONV = 'void f(double v){int x;x=((unsigned int)((int)v))|0x80000000U;use(x);}'
ADDRESS = 'extern unsigned char table[]; void f(void) { unsigned int a; int b; word *p; a=2; b=3; p = (word *) ((table + 8) + ((a + b) * 2)); use(p); }'
POINTER = 'void f(void){unsigned char *table;void *p;unsigned int i;i=2;p=(void *)(table+i);use(p);}'
CONST = 'extern unsigned char table[];extern const double limit;void f(void){unsigned int i;i=0;do{use(table+i,table+i+1,limit,limit);i=i+1;}while(i<3);}'
GOTO = 'extern unsigned char table[];void f(void){unsigned int i;i=0;top: use(table+i,table+i+1);i=i+1;if(i<3) goto top;}'
SEEDS = [LOOP, STAGE, CONV, ADDRESS, POINTER, CONST, GOTO, LOOP + STAGE.replace("void f", "void g"), ADDRESS.replace("void f", "void f2") + POINTER]
MUT = [("unsigned int x;", "volatile unsigned int x;"), ("use(x,y);", "use(&x,&y);"), ("i<3", "sizeof(x)<3"), ("i<3", "i++<3"), ("i<3", "i<3 && use(x,y)"),
       ("} while(i<3);", "} while(i<3); use(x,y);"), ("do { x=", "do { use(x,y); x="), ("unsigned int x;", "unsigned short x;"), ("unsigned int y;", "unsigned short y;"),
       ("x=(a*8)+b", "x=(a*8)+x"), ("unsigned int x", "unsigned short x"), ("a*8", "a*8LL"), ("a*8", "a*8u"), ("(a*8)+b", "(a*8)|b"), ("((int)v)", "((int)read())"),
       ("unsigned char table", "int table"), ("int b;", "short b;"), ("use(p)", "use(&p)"), ("unsigned char *table", "int *table"), ("const double", "double"),
       ("const double", "const volatile double"), ("table+i", "other+i"), ("extern const double", "extern const float"), ("(a + b) * 2", "(a + b) * 4"), ("* 2)", "* 3)"),
       ("i=0;", "i=0; i=i;"), ("use(x", "{ int q; } use(x"), ("x=i+3;", "x=i+3; x=x;"), ("i=i+1;", "i=i+1; i--;"), ("do {", "do { i = i;"), ("word", "int"),
       ("unsigned int i", "int i"), ("0x80000000U", "0x80000000"), ("|0x8", "|y8")]
HEADERS = [""] * 14 + [ "#define use(a,b) 0\n", "#define table other\n", "#define i shared\n", "typedef unsigned short word;\n", "#define int long\n", "typedef unsigned int u32;\n",
           "extern int g;\n", "volatile int vv;\n", "#define M(x) (x+1)\n", "#define K (a)\n"]
ARCHES = ["mips"] * 24 + ["ppc", "x86", "arm", "thumb", "z80", None]


def make(seeds):
    def args(rng):
        src = mutate(rng, rng.choice(seeds), MUT, rounds=(0, 0, 0, 1, 1, 2))
        if rng.random() < .05:
            src = src.replace("}", "", 1)
        return [src, "f" if rng.random() < .96 else "g", rng.choice(HEADERS), rng.choice(ARCHES)]
    return args


FUNCTIONS = {"compiler_phase_repairs.variants": make(SEEDS),
             "compiler_phase_repairs.loop_snapshots": make([LOOP, LOOP, LOOP + STAGE.replace("void f", "void g")]),
             "compiler_phase_repairs.scalar_stages": make([STAGE, CONV, STAGE.replace("(a*8)+b", "(a*4)|b")]),
             "compiler_phase_repairs.address_snapshots": make([ADDRESS]),
             "compiler_phase_repairs.pointer_operands": make([POINTER]),
             "compiler_phase_repairs.constant_snapshots": make([CONST, GOTO])}
