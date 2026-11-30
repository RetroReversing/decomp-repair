"""Generators for target_memory_repairs (five functions): the module test's sources for each rewrite, mutated (qualifiers, widths,
arms, offsets, macros) with symbol/callee/offset sets that sometimes match and sometimes do not."""
from decomprepair import target_memory_repairs as mem

from . import common

POST = 'extern volatile u8 flag; void f(void) { flag += 1; use(); }'
POST_EDITS = [("volatile ", ""), ("u8", "u32"), ("flag +=", "if (q) flag +="), ("flag += 1;", "flag += 1U;"), ("flag += 1;", "flag += 0x1;"), ("flag += 1;", "flag += 2;"),
              ("extern volatile u8", "extern u8 volatile"), ("extern volatile u8", "extern volatile unsigned char"), ("use();", "use(); flag += 1;"), ("void f", "int flag2; void f"),
              ("use();", "{ int flag; flag += 1; }"), ("{ flag", "{ lbl: flag"), ("flag += 1;", "x = 1; flag += 1;"), ("f(void)", "g(void)")]
POST_HEADERS = ["", "", "", "#define flag other", "#define flagx other", "extern volatile u8 flag2;"]
BRANCH = 'void f(int q) { int i,off; i=0; off=i*12; if (q) { use(*(&left+off)); } else { use(*(&right+off)); } }'
BRANCH_EDITS = [("if (q)", "++i; if (q)"), ("if (q)", "bind(&i); if (q)"), ("if (q)", "if (change(q))"), ("i*12", "i*0x10"), ("i*12", "i+12"), ("int i,off;", "unsigned i,off;"),
                ("int i,off;", "int i; short off;"), ("else {", "else if (z) {"), ("use(*(&right+off))", "use2(*(&right+off))"), ("use(*(&right+off))", "use(*(&left+off))"),
                ("use(*(&right+off));", "use(*(&right+off)); extra();"), ("off=i*12;", "off=i*12; off++;"), ("if (q) {", "if (z) { if (q) {"), ("&left", "left"),
                ("use(*(&left+off))", "use(off, off)"), ("i=0;", "i=0; lbl:"), ("(&right+off)", "(&right + off)"), ("int q", "int q, volatile int off")]
BRANCH_HEADERS = ["", "", "", "#define change(q) (++i)", "#define off 4", "volatile int i;", "#define right other"]
DEC = 'extern s16 x, next; void f(void) { int i = x; do { --i; } while(i>0); i = next - 1; use(i); }'
DEC_EDITS = [("s16 x, next", "u32 x, next"), ("s16 x, next", "int x, next"), ("next - 1;", "next - 1U;"), ("i = next - 1;", "q ? touch() : i = next - 1;"), ("int i = x;", "s32 i = x;"),
             ("int i = x;", "unsigned i = x;"), ("--i;", "i -= 1;"), ("--i;", "i--;"), ("--i;", "use();"), ("use(i);", "use(&i);"), ("s16 x, next", "s16 x; extern u32 next"),
             ("extern s16", "extern volatile s16"), ("s16 x, next", "s16 next, x"), ("s16 x, next", "s32 next; extern s16 next"), ("do {", "volatile int next; do {"),
             ("i = next - 1;", "i = next-1;"), ("i = next - 1;", "i = next - 2;"), ("extern s16", "extern signed int")]
DEC_HEADERS = ["", "", "", "#define i 5", "#define x 5", "extern volatile s16 next;"]
FLT = 'void f(struct S *s) { float t = 1.5f; call(); s->a = t; s->b = t; }'
FLT_EDITS = [("float t", "double t"), ("float t", "int t"), ("1.5f", "1.5e3"), ("1.5f", ".5F"), ("1.5f", "-2."), ("1.5f", "1"), ("call();", "other();"), ("call();", ""), ("s->b = t;", "s->b = t; use(t);"),
             ("s->b = t;", "s->b = 0;"), ("s->a = t; ", "s->a = t; x = 1; "), ("{ float", "{ goto l; float"), ("call();", "call(); l:"), ("s->a = t;", "s->a = &t;"), ("f32 t", "f32 t"),
             ("float t = 1.5f;", "if (q) float t = 1.5f;"), ("float t", "f64 t"), ("void f(", "void g("), ("float t = 1.5f;", "float t = 1.5f, u = 2.0f;")]
FLT_HEADERS = ["", "", "", "#define t 3", "#define q t", "#define t\n"]
TIMER = ('#define FIELD(p, T, off) (*(T *)((p) + (off)))\nvoid f(char *p,u32 step) { s32 t; t=FIELD(p,s32,0x14); if(t>0) { t=(u32)t-step; FIELD(p,s32,0x14)=t; if(t<=0) call(); } }')
MEMBER = ('typedef struct { s32 timer; u32 other; } Rec;\nvoid f(Rec *r, u32 step) { s32 t; t=r->timer; if(t>0) { t-=step; r->timer=t; if(t<=0) call(); } }')
TIMER_EDITS = [("0x14", "0x18"), ("u32 step", "int step"), ("(*(T *)((p) + (off)))", "lookup(p, off)"), ("t>0", "t>=0"), ("t>0", "t!=0"), ("t<=0", "t==0"), ("t<=0", "t<0"), ("s32 t;", "volatile s32 t;"),
               ("(u32)t-step", "t-step"), ("(u32)t-step", "(unsigned int)t-step"), ("u32 step", "unsigned step"), ("u32 step", "s32 step"), ("-step", "-4"), ("-step", "-(step)"), ("s32,0x14", "u32,0x14"),
               ("s32 t;", "u32 t;"), ("call();", "t = 0; call();"), ("call();", "call(t);"), ("t=FIELD", "t = FIELD"), ("{ s32 t;", "{ s32 t; s32 u;"), ("FIELD(p,s32,0x14)=t;", "FIELD(p,s32,0x1c)=t;"),
               ("t=r->timer", "t=r->other"), ("s32 timer;", "u32 timer;"), ("Rec *r", "Rec *r, Rec *q"), ("t-=step", "t=t-step"), ("t-=step", "t=(u32)t-step"), ("r->timer=t", "r->other=t"),
               ("typedef struct", "typedef struct Q { s32 timer; } Q; typedef struct"), ("} Rec;", "} Rec; extern Rec *r;"), ("u32 other;", "u32 other; s32 timer2;"), ("t>0", "t>0 && x")]
TIMER_HEADERS = ["", "", "", "#define step 4", "#define t 1"]


def _args(rng, base, edits, headers, universe, hit):
    src = common.mutate(rng, base, edits, rounds=(0, 0, 1, 1, 2))
    if rng.random() < .02:
        src = src.replace("}", "", 1)
    pool = list(universe)
    chosen = set(rng.sample(pool, rng.randint(0, len(pool))))
    if rng.random() < .8:
        chosen.add(hit)
    return [src, "f" if rng.random() < .97 else "g", rng.choice(headers), chosen]


def volatile_postfix(rng): return _args(rng, POST, POST_EDITS, POST_HEADERS, ["flag", "flag2", "other"], "flag")
def branch_offset(rng): return _args(rng, BRANCH, BRANCH_EDITS, BRANCH_HEADERS, ["left", "right", "other"], "right")
def split_decrement(rng): return _args(rng, DEC, DEC_EDITS, DEC_HEADERS, ["next", "x", "other"], "next")
def post_call_float_literal(rng): return _args(rng, FLT, FLT_EDITS, FLT_HEADERS, ["call", "other", "use"], "call")


def direct_timer(rng):
    base = TIMER if rng.random() < .5 else MEMBER
    a = _args(rng, base, TIMER_EDITS, TIMER_HEADERS, [0x14, 0x18, 0x1c, 0], 0x14)
    return a


FUNCTIONS = {f"target_memory_repairs.{f.__name__}": f for f in (volatile_postfix, branch_offset, split_decrement, post_call_float_literal, direct_timer)}
WRAPPERS = {f"target_memory_repairs.{f}": (lambda s, n, h, x, f=f: getattr(mem, f)(s, n, h, x))
            for f in ("volatile_postfix", "branch_offset", "split_decrement", "post_call_float_literal", "direct_timer")}
