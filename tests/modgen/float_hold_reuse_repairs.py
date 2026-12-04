"""Generators for float_hold_reuse_repairs (tests/module_diff.py): the pan/volume stage of tests/test_float_hold_reuse_repairs.py, mutated."""
from . import common

SOURCE = common.test_constants("float_hold_reuse_repairs")["SOURCE"]

EDITS = [(" f32 p,q,r,t,v; u32 i;", " f32 p,q,r,t; u32 i;"), (" f32 p,q,r,t,v; u32 i;", " f32 p,q,r,t,v,s; u32 i;"), (" f32 p,q,r,t,v; u32 i;", " float p,q,r,t,v; u32 i;"), (" f32 p,q,r,t,v; u32 i;", " f32 p,q,r,t,v=0.0f; u32 i;"),
         (" f32 p,q,r,t,v; u32 i;", " f32 p; f32 q; f32 r,t; f32 v; u32 i;"), ("0.5f", "0.5"), ("0.25f", "0.25"), ("23195.76f", "23195.76"), ("32767.0f", "32767"), ("(1.0f-p)*A[i]+p*B[i]", "(1.0f-p)*A[i]+p*B[i]+foo(p)"),
         ("(1.0f-p)*T[i]+p*T[i+1]", "(1.0f-p)*T[i]-p*T[i+1]"), ("(1.0f-p)*T[i]+p*T[i+1]", "(T[i]+T[i+1])"), ("(1.0f-p)*T[i]+p*T[i+1]", "(1.0f-p)"), ("v=q*t;", "v=q*t;\n g(v);"), ("v=q*t;", "v=q*t+v;"),
         ("v=q*t;\n *c", "v=q*t;\n i=0; *c"), ("*c=(s32)(v*23195.76f);", "*c=(s32)(v*23195.76f); *c=(s32)v;"), ("*c=(s32)(v*23195.76f);", "*c=(s32)(v+v);"), ("if(y==0x800000)", "while(y==0x800000)"), ("if(y==0x800000)", "if(y==0x800000 && x)"),
         ("v=r*-23195.76f;", "v=-r*23195.76f;"), ("v=r*-23195.76f;", "v=r*23195.76f;"), ("*b=(s32)v;\n }", "*b=(s32)v; r=0.0f;\n }"), ("else {", "else if (z) {"), ("else {", "else\n {"), (" i=y>>22; p=", " p="), ("r=q*((1.0f-p)*T[i]+p*T[i+1]);", "r=q*(1.0f-p)*T[i]+p*T[i+1];"),
         ("r=q*((1.0f-p)*T[i]+p*T[i+1]);", "r=q*((1.0f-p)*T[i]+p*T[i+1])*2.0f;"), ("p=(f32)(x&0xffff)*0.5f;\n", "p=(f32)(x&0xffff)*0.5f;\n p=p*(p+1.0f);\n"), (" i=z>>22;\n", " i=z>>22;\n goto L;\n L:\n"), (" i=x>>16;\n", " i=x>>16;\n #if 1\n"),
         (" *d=(s32)(((1.0f-p)*A[i]+p*B[i])*23195.76f);", " *d=(s32)(((1.0f-p)*A[i]+p*B[i])*23195.76f);\n return;"), (" *d=", " if (w) *d="), ("void f(", "static void f("), ("t=(1.0f-p)*T[i]+p*T[i+1];", "t=(1.0f-p)*T[i]+p*T[i+1]; q=t;"),
         ("q=(1.0f-p)*A[i]+p*B[i];", "q=(1.0f-p)*A[i]+p*B[i]; /* hold */"), ("q=(1.0f-p)*A[i]+p*B[i];", "q = (1.0f - p) * A[i] + p * B[i];"), (" *a=(s32)(r*((1.0f-p)*T[i]+p*T[i+1])*32767.0f);", " *a=(s32)(r*((1.0f-p)*T[i]+p*T[i+1])*32767.0f) + 1;"),
         ("{ *a=", "{\n *a="), ("*b=(s32)v;\n }", "*b=(s32)v;\n } /* end */")]


def args(rng):
    src = common.mutate(rng, SOURCE, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    return [src, rng.choice(["f"] * 15 + ["g"])]


FUNCTIONS = {"float_hold_reuse_repairs.variants": args}
