"""Generators for scan_loop_while (tests/module_diff.py): m2c's rotated two-test scan loop over a table."""
TEMPLATE = '''
{ext}void find_range(u32 address, s32 *out)
{
  s32 {flag};
  u32 {i};
  void *{p};
  {i} = 0;
  if ((address < ((u32) (*((u32 *) (((char *) (&{base})) + {o1}))))) || (({entry}{cond2})))
  {
    do
    {
      for (;;)
      {
        {i} += 1;
{steps}
        if (address <= (((u32) (*((u32 *) (((char *) {p}) + {o1})))) - 1))
        {
          continue;
        }
        break;
      }
    }
    while (((u32) (*((u32 *) (((char *) {p}) + {o2})))) < address);
{after}  }
  *out = {flag};
}
'''
STEPS = ["        {p} = (void *) ({i} * {S});\n        {p} = (void *) (((char *) {p}) + ((s32) (&{base})));",
         "        {p} = &{base} + {i} * {S};"]


def variants(rng):
    n = {"flag": "found", "i": "i", "p": "entry", "base": "gRanges"}
    if rng.random() < .15:
        n["i"] = rng.choice(["k", "idx"])
    if rng.random() < .1:
        n["p"] = rng.choice(["ptr", "cur"])
    n["S"] = rng.choice(["0x10"] * 20 + ["16", "12", "8", "24", "0x10U", "010"])
    n["o1"] = rng.choice(["0"] * 5 + ["4", "0x0", "2"])
    n["o2"] = rng.choice(["8"] * 5 + ["0xC", "4", "16", "6"])
    bound = rng.choice(["0x20U"] * 15 + ["32U", "0U", "0x20", "010U"])
    withflag = rng.random() < .85
    n["entry"] = f"{n['flag']} = 0U < {bound}, " if withflag else ""
    n["cond2"] = f"(((u32) (*((u32 *) (((char *) (&{n['base']})) + {n['o2']})))) < address) != 0" if withflag else f"((u32) (*((u32 *) (((char *) (&{n['base']})) + {n['o2']})))) < address"
    if withflag:
        n["cond2"] = "(" + n["cond2"] + ")"
        n["cond2"] = n["cond2"]
    n["after"] = f"    {n['flag']} = {n['i']} < {bound};\n" if (withflag and rng.random() < .93) else ""
    n["ext"] = rng.choice(["extern s32 gRanges;\n"] * 4 + ["", "struct ScanEntry { int a; };\n"])
    n["steps"] = rng.choice(STEPS)
    if rng.random() < .1:
        n["steps"] = n["steps"].replace("{i} * {S}", "{S} * {i}")
    src = TEMPLATE
    for k in ("steps", "entry", "cond2", "after", "ext"):
        src = src.replace("{" + k + "}", n[k])
    for k, v in n.items():
        src = src.replace("{" + k + "}", v)
    if rng.random() < .08:
        src = src.replace("address <= (", "address < (", 1)
    if rng.random() < .06:
        src = src.replace("    do\n", "    if (1)\n", 1)
    if rng.random() < .06:
        src = src.replace("  *out", "  entry = 0;\n  *out", 1)
    if rng.random() < .05:
        src = src.replace("||", "&&", 1)
    return [src, "find_range" if rng.random() < .96 else "nothere"]


FUNCTIONS = {"scan_loop_while.variants": variants}
