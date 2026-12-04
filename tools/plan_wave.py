"""Plan the next porting wave: which Python modules have every dependency ported (or deliberately left in Python),
split into balanced batches under rust/batches/. usage: python tools/plan_wave.py WAVE [agents] [max-lines] [hub,hub,...]"""
import ast
import glob
import os
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
os.chdir(ROOT / "src" / "decomprepair")
wave = sys.argv[1]
agents = int(sys.argv[2]) if len(sys.argv) > 2 else 12
max_lines = int(sys.argv[3]) if len(sys.argv) > 3 else 200
hubs = sys.argv[4].split(",") if len(sys.argv) > 4 and sys.argv[4] else []
mods = {os.path.basename(f)[:-3] for f in glob.glob("*.py")}
deps, size = {}, {}
for m in mods:
    src = open(m + ".py").read()
    size[m] = src.count("\n")
    d = set()
    for n in ast.walk(ast.parse(src)):
        if isinstance(n, ast.ImportFrom) and n.level == 1:
            if n.module:
                d.add(n.module.split(".")[0])
            else:
                d |= {a.name for a in n.names}
        elif isinstance(n, ast.Import):
            for a in n.names:
                if a.name.startswith("decomprepair."):
                    d.add(a.name.split(".")[1])
    deps[m] = {x for x in d if x in mods and x != m}
done = {os.path.basename(f)[:-3] for f in glob.glob("../../rust/src/modules/*.rs")} & mods
stay = {"permuter_clone", "propose", "repair_tokens", "__main__", "__init__", "native_build", "_native_guard", "permuter", "permuter_gen",
        "permuter_capture", "permuter_dependencies", "permuter_formatting", "permuter_initialization", "permuter_local", "_rust_core"}
assigned = set()  # modules already in a batch file: an agent has them
for f in (ROOT / "rust" / "batches").glob("*.txt"):
    if not f.name.startswith(wave + "-"):
        assigned |= set(f.read_text().split())
avail = done | stay
ready = sorted((m for m in mods if m not in avail and m not in assigned and deps[m] <= avail), key=lambda m: size[m])
pool = [m for m in ready if m not in hubs and size[m] <= max_lines]
big = [m for m in ready if size[m] > max_lines and m not in hubs]
out = ROOT / "rust" / "batches"
out.mkdir(exist_ok=True)
names = [chr(ord("A") + i) for i in range(26)]
if hubs:
    (out / f"{wave}-hub.txt").write_text("\n".join(hubs) + "\n")
take = pool[: agents * 9]
for k in range(agents):
    (out / f"{wave}-{names[k]}.txt").write_text("\n".join(take[k::agents]) + "\n")
print(f"{len(done)} done, {len(ready)} ready ({len(pool)} <= {max_lines} lines, {len(big)} bigger); this wave takes {len(take)} in {agents} batches")
print("bigger ready modules:", [(m, size[m]) for m in big][:20])
