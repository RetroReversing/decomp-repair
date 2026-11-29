"""PEP 517 build backend wrapping `uv_build` to compile and bundle `libdecomprepair_core`."""
from __future__ import annotations

import os
import shutil
import subprocess
import sys
from pathlib import Path

from uv_build import (  # noqa: F401
    build_sdist,
    get_requires_for_build_editable,
    get_requires_for_build_sdist,
    get_requires_for_build_wheel,
    prepare_metadata_for_build_editable,
    prepare_metadata_for_build_wheel,
)
from uv_build import build_editable as _uv_build_editable
from uv_build import build_wheel as _uv_build_wheel

ROOT = Path(__file__).resolve().parent


def _rust_lib_name() -> str:
    if sys.platform == "darwin":
        return "libdecomprepair_core.dylib"
    if sys.platform == "win32":
        return "decomprepair_core.dll"
    return "libdecomprepair_core.so"


def _build_rust_core() -> bool:
    if os.environ.get("DECOMP_BUILD_RUST", "1").lower() in ("0", "false", "no", "off"):
        return False
    manifest = ROOT / "rust" / "Cargo.toml"
    if not manifest.is_file():
        return False
    cargo = shutil.which("cargo")
    if not cargo:
        return False
    try:
        subprocess.run(
            [cargo, "build", "--offline", "--release", "--lib", "--manifest-path", str(manifest)],
            check=True,
        )
    except (OSError, subprocess.CalledProcessError):
        return False
    lib_name = _rust_lib_name()
    built = manifest.parent / "target" / "release" / lib_name
    if not built.is_file():
        return False
    dest_dir = ROOT / "src" / "decomprepair" / "bin"
    dest_dir.mkdir(parents=True, exist_ok=True)
    dest = dest_dir / lib_name
    tmp = dest_dir / f"{lib_name}.{os.getpid()}.tmp"
    try:
        shutil.copyfile(built, tmp)
        os.replace(tmp, dest)
    finally:
        tmp.unlink(missing_ok=True)
    return True


def build_wheel(wheel_directory: str, config_settings=None, metadata_directory=None) -> str:
    _build_rust_core()
    return _uv_build_wheel(wheel_directory, config_settings=config_settings, metadata_directory=metadata_directory)


def build_editable(wheel_directory: str, config_settings=None, metadata_directory=None) -> str:
    _build_rust_core()
    return _uv_build_editable(wheel_directory, config_settings=config_settings, metadata_directory=metadata_directory)
