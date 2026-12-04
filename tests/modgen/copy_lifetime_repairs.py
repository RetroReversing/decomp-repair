"""Generators for copy_lifetime_repairs: the sources of the module's own tests (dead copy source, divisor flag/value/normalization,
regional load reuse, directives, shadows, escapes) with random mutations so both fired and declined cases occur."""
from modgen.common import mutate

SEEDS = [
    "int f(int input){int a,b; a=input; {int saved=a; if(saved<0)saved+=127; saved>>=7; b=saved;} a=2; return b+a;}",
    "int f(){int a,b; a=1; b=a; return b;}",
    "int f(){int a,b; a=1; b=a; if(b)use(a); return b;}",
    "int f(){int a,b; a=1; while(a){b=a; use(b);} return 0;}",
    "int f(){int a,b; a=1; use(&a); b=a; return b;}",
    "int f(){int a,b; a=1; if(a)b=a; return b;}",
    "int f(){\n#define slots record.items\n int a,b; a=1; b=a; return b;}",
    "int f(){int divisor; divisor=read(); divisor += (divisor == 0); return 50/divisor;}",
    "int f(int i){int scratch; int values[4]; scratch=values[i]; if(values[i]<3)return scratch; return 0;}",
    "int f(int n,int q){int d;d=n/128;d+=(d==0);q/=d;return q;}",
    "int f(int n){int d,origin;origin=n;d=origin;if(d<0)d+=127;d>>=7;d+=(d==0);{int saved=d;d=n<8;return saved+d;}}",
    "int f(){int d,origin;origin=read();d=origin;if(d<0)d+=127;d>>=7;d+=(d==0);{int saved=d;d=d+2;return saved+d;}}",
    "int f(int input){int a; int b; a = input; b = a; a = 3; return a + b;}",
    "int f(){int x,a; a=1; { int *a; x=a; return x;}}",
    "int f(){int x; unsigned int y; x=1; y=x; x=2; return y+x;}",
    "int f(int n){int a,b,c; a=n; b=a; c=b; a=4; b=5; return a+b+c;}",
]
EDITS = [("int a,b;", "volatile int a,b;"), ("a=1;", "a=1; goto top; top:"), ("b=a;", "if(n) b=a;"), ("return", "use(a); return"),
         ("d/=", "d%="), ("+=127", "+=126"), ("128", "100"), ("d+=(d==0);", "d+=d==0;"), ("int f", "static int f"),
         ("int a,b;", "int a=0,b;"), ("int d", "unsigned d"), ("a=2;", "a=a+2;"), ("{", "{ int a2;", ), ("values[i]", "values[i+1]"),
         ("scratch=values[i];", "scratch=values[i]; i++;"), ("saved", "tmp"), ("int a,b;", "int b; int a;"), ("1", "0x1")]
HEADERS = ["", "", "", "typedef int s32;\n", "#define use_a a\n", "int g;\n"]


def args(rng):
    src = mutate(rng, rng.choice(SEEDS), EDITS, rounds=(0, 0, 1, 1, 2, 3))
    if rng.random() < .1:
        src = rng.choice(["#define slots a\\\n", "#define again goto top\n", "#define k record.items\n", "#define slots(x) do{x;}while(0)\n"]) + src
    if rng.random() < .03:
        src = src.replace("}", "", 1)
    return [src, "f" if rng.random() < .97 else "g", rng.choice(HEADERS)]


def hint_args(rng):
    return args(rng)[:2]


FUNCTIONS = {"copy_lifetime_repairs.variants": args, "copy_lifetime_repairs.hint": hint_args}
