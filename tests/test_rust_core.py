"""Tests for the in-process Rust core bridge (`_rust_core.py`)."""
from __future__ import annotations

import os
import subprocess
import sys
from pathlib import Path

import pytest

from decomprepair import _rust_core, registry

ROOT = Path(__file__).resolve().parent.parent


def test_raw_utf8_wire_roundtrip() -> None:
    """Strings with tabs, newlines, backslashes, brackets, commas, and Unicode round-trip cleanly."""
    samples = [
        "",
        "int x = 0;",
        "a\tb\nc\rd\\e",
        "f(a, b[0], {1=2})",
        "/* café 日本語 — test */",
    ]
    for sample in samples:
        encoded = _rust_core._enc(sample)
        assert encoded.startswith("u:")
        assert _rust_core._dec(encoded) == sample


def test_is_current_detects_stale_source(tmp_path: Path) -> None:
    """Editing a Python module invalidates its Rust stamp so `_rust_core` falls back to Python."""
    pkg = tmp_path / "pkg"
    bin_dir = pkg / "bin"
    bin_dir.mkdir(parents=True)
    mod = pkg / "sample_mod.py"
    mod.write_text("def variants(source): return []\n", encoding="utf-8")

    import hashlib

    digest = hashlib.sha256(mod.read_bytes()).hexdigest()
    (bin_dir / "rust-modules.txt").write_text(f"sample_mod {digest}\n", encoding="ascii")

    _rust_core._manifest.cache_clear()
    assert _rust_core.is_current("sample_mod", package=pkg) is True
    assert _rust_core.is_current("unknown_mod", package=pkg) is False

    # Edit the .py file without updating rust-modules.txt
    mod.write_text("def variants(source): return ['edited']\n", encoding="utf-8")
    assert _rust_core.is_current("sample_mod", package=pkg) is False
    _rust_core._manifest.cache_clear()


@pytest.mark.skipif(not _rust_core.available(), reason="Rust core cdylib not built")
def test_rust_core_matches_python_on_registry_run() -> None:
    """`registry.run` produces identical variants with Rust core ON vs `DECOMP_RUST_CORE=0`."""
    source = "int f(unsigned short *p) {\n    return *(unsigned char *)p;\n}\n"
    rust_out = registry.run("cast_reads_narrow", source=source, name="f", header="")

    env = dict(os.environ, DECOMP_RUST_CORE="0", PYTHONPATH=str(ROOT / "src"))
    proc = subprocess.run(
        [
            sys.executable,
            "-c",
            (
                "import json; from decomprepair import registry; "
                f"print(json.dumps(registry.run('cast_reads_narrow', source={source!r}, name='f', header='')))"
            ),
        ],
        env=env,
        capture_output=True,
        text=True,
        check=True,
    )
    import json

    py_out = [tuple(x) if isinstance(x, list) else x for x in json.loads(proc.stdout)]
    rust_norm = [tuple(x) if isinstance(x, list) else x for x in rust_out]
    assert rust_norm == py_out


@pytest.mark.skipif(not _rust_core.available(), reason="Rust core cdylib not built")
def test_scan_call_roundtrip() -> None:
    """`scan_call` dispatches `_scan` kernels through the in-process Rust cdylib."""
    assert _rust_core.scan_call("close", "f(a, (b))", 1, "(", ")") == 9
    assert _rust_core.scan_call("unwrap_parens", "((x + 1))") == "x + 1"
    assert _rust_core.scan_call("top_level_equal", "a == b + 1") == 2
