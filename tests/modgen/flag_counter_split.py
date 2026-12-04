"""Generators for flag_counter_split (tests/module_diff.py): a guard flag reused as a walk's counter, sibling walks."""


def walk(rng, counter, ptr, addr, tri, flag=None, step=None, brace="\n"):
    step = step or rng.choice([f"{counter} += 1;", f"++{counter};", f"{counter}++;", f"{counter} = {counter} + 1;"])
    test = rng.choice([f"({counter} & 0xFFFF) < n", f"{counter} < n"])
    return (f"{ptr} = {addr};{brace}do{brace}{{\n          hit = test({tri}, {ptr}, {counter} & 0xFFFF);\n          {tri} += 3;\n          {step}\n        }}{brace}while ({test});")


def args(rng):
    flag_walk = walk(rng, "flag", "p", rng.choice(["&point", "& point", "&point[1]", "&other"]), "tri",
                     step=rng.choice([None, None, "flag += 1;"]), brace=rng.choice(["\n", " "]))
    cond = rng.choice(["flag < n", "flag < n", "flag<n", "flag < lim"])
    zero = rng.choice(["flag = 0;", "flag = 0;", "flag = 1;", ""])
    sib_counter = rng.choice(["count", "count", "idx"])
    sib_ptr = rng.choice(["p2", "p"])
    sib_addr = rng.choice(["&point", "&point", "&other", "&point[1]"])
    sib = walk(rng, sib_counter, sib_ptr, sib_addr, "tri8", step=rng.choice([None, None, f"{sib_counter} += 2;"]))
    sib_zero = rng.choice([f"{sib_counter} = 0;", f"{sib_counter} = 0;", ""])
    third = ""
    if rng.random() < .4:
        third = f"        p3 = {rng.choice(['&point', '&other'])};\n        do {{\n          hit = test(tri8, p3, 0);\n          tri8 += 1;\n          other_count++;\n        }} while (other_count < 4);\n"
    after = rng.choice(["", "", "    use(flag);\n", "    flag = 5;\n    use(flag);\n"])
    pieces = f"""s32 sweep(Obj *o, u16 *tri, u8 *tri8, s32 n)
{{
  u32 flag;
  u16 count;
  {rng.choice(["u16 idx;", "s32 idx;", "float idx;"])}
  u16 other_count;
  s32 hit;
  f32 *p;
  f32 *p2;
  f32 *p3;
  f32 point[3];

  other_count = 0;
  do
  {{
    flag = o->flags & 4;
    if ({cond})
    {{
      {zero}
      {flag_walk}
    }}
    {sib_zero}
    if (count < n)
    {{
      {sib}
{third}    }}
{after}    o = o->next;
  }}
  while (o != NULL);
  return hit;
}}
"""
    if rng.random() < .05:
        pieces = pieces.replace("hit;\n}", "hit; asm(\"nop\");\n}")
    if rng.random() < .05:
        pieces = pieces.replace("  do\n  {\n    flag", "  do\n  {\n#define X\n    flag")
    return [pieces, rng.choice(["sweep"] * 25 + ["nope"])]


FUNCTIONS = {"flag_counter_split.variants": args}
