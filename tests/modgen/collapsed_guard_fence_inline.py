"""Generators for collapsed_guard_fence_inline: the colour-update shape (identical-arm guard, one-shot do/while(0) fence, store-adjacent
local) with each ingredient present or perturbed at random."""
import random

ST = "*((u8 *) (((char *) (*((void **) (((char *) arg0) + 0x20)))) + 0x%x))"


def source(rng):
    fence = rng.random() < .8
    inner = "".join(f"      {ST % o} = 0x40;\n" for o in (0x64, 0x65))
    first = ("    do\n    {\n" + inner + "    }\n    while (0);\n") if fence else inner
    if fence and rng.random() < .15:
        first = first.replace("while (0)", rng.choice(["while (1)", "while (n)"]))
    cond = rng.choice(["flag", "flag", "a == b", "f(x)", "x = 1"])
    a = "      t = rnd();\n      r = t / 3;\n"
    b = a if rng.random() < .85 else a.replace("rnd", "rng")
    share = rng.random() < .75
    last = f"{ST % 0x65} = (u8) H;" + (" var_v0 = G;" if share else "") + "\n"
    if not share:
        last += "      var_v0 = G;\n"
    var = rng.choice(["var_v0", "var_v0", "v"])
    store = f"      {ST % 0x66} = {var};\n"
    src = f"""extern u8 G;
extern u8 H;
u32 rnd(void);
void {rng.choice(['colour', 'colour', 'colour', 'other'])}(void *arg0)
{{
  s32 t;
  s32 r;
  u8 flag;
  u8 var_v0;
  u8 v;
  u32 mode;
  mode = *((u32 *) (((char *) arg0) + 0x58));
  if (mode & 1)
  {{
{first}    {ST % 0x66} = 0x40;
    return;
  }}
  if (mode & 2)
  {{
    var_v0 = 8;
    {store.strip()}
  }}
  else
  {{
    if ({cond})
    {{
{a}    }}
    else
    {{
{b}    }}
    if (t == (r * 3))
    {{
      {ST % 0x64} = (u8) H;
      {last}{store}    }}
  }}
}}
"""
    if rng.random() < .05:
        src = src.replace("{", "{\n#if A", 1)
    return src


def variants(rng):
    args = [source(rng), rng.choice(["colour"] * 12 + ["zz"])]
    if rng.random() < .3:
        args.append(rng.choice(["typedef unsigned char u8;\n", "#define X 1\n", ""]))
    return args


FUNCTIONS = {"collapsed_guard_fence_inline.variants": variants}
