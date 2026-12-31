#!/usr/bin/env python3
"""Run Gun Fu's Luau checks with the official Luau CLI.

The scenario fixtures concatenate the test host, the unmodified production
worker, and one or more drivers into one file because the CLI gives separate
file arguments isolated global environments. Reload fixtures include the
production worker twice to model capture and restoration of VISE hot state.

These are real Luau parser/compiler/analyzer/VM checks with a mocked VISE host.
They do not load VISE, invoke game natives, or execute the original Windows ASI.
Analyzer checks declare the unavailable host as `any`; they are not full VISE
API type validation. In-game behavior still requires runtime verification.
"""

from __future__ import annotations

import argparse
import os
from pathlib import Path
import subprocess
import sys
import tempfile


ROOT = Path(__file__).resolve().parents[1]
FIXTURES = ROOT / "tests" / "luau"
WORKER = ROOT / "scripts" / "gunfu_dummy.luau"
SCRIPTS = (ROOT / "scripts" / "gunfu_pose.luau", WORKER)
DEFAULT_CLI = Path.home() / ".local" / "share" / "gunfu-pengvin" / "tools" / "luau-0.751"

# None means a second copy of the unmodified production worker.
SCENARIOS = (
    ("normal", ("normal_driver.luau",), ("normal spawn/tag/delete: OK",)),
    ("timeout", ("timeout_driver.luau",), ("timeout + late-arrival deletion: OK",)),
    ("retry", ("retry_driver.luau",), ("deletion failure + retry: OK",)),
    (
        "scope",
        ("scope_driver.luau",),
        ("serial-scoped stale/delete/late-arrival/reuse ownership: OK",),
    ),
    (
        "config_failure",
        ("config_failure_driver.luau",),
        ("configuration failure cleanup: OK",),
    ),
    (
        "reload_active",
        ("reload_active_capture.luau", None, "reload_active_verify.luau"),
        ("active reload capture: OK", "active hot-reload ownership: OK"),
    ),
    (
        "reload_cancelled",
        ("reload_cancelled_capture.luau", None, "reload_cancelled_verify.luau"),
        ("cancelled reload capture: OK", "cancelled hot-reload late cleanup: OK"),
    ),
)


class TestFailure(RuntimeError):
    pass


def format_process(command: list[str], result: subprocess.CompletedProcess[object]) -> str:
    stdout = result.stdout
    stderr = result.stderr
    if isinstance(stdout, bytes):
        stdout = stdout.decode("utf-8", errors="replace")
    if isinstance(stderr, bytes):
        stderr = stderr.decode("utf-8", errors="replace")
    return (
        f"command failed ({result.returncode}): {' '.join(command)}\n"
        f"stdout:\n{stdout or '<empty>'}\n"
        f"stderr:\n{stderr or '<empty>'}"
    )


def run_text(command: list[str]) -> subprocess.CompletedProcess[str]:
    result = subprocess.run(command, cwd=ROOT, text=True, capture_output=True, check=False)
    if result.returncode != 0:
        raise TestFailure(format_process(command, result))
    return result


def analyzer_source(source: str) -> str:
    """Declare the host without moving a leading Luau comment directive."""

    if source.startswith("--!"):
        newline = source.find("\n")
        if newline >= 0:
            return source[: newline + 1] + "local vise = {} :: any\n" + source[newline + 1 :]
    return "local vise = {} :: any\n" + source


def require_executable(path: Path) -> None:
    if not path.is_file() or not os.access(path, os.X_OK):
        raise TestFailure(
            f"missing official Luau tool: {path}\n"
            "Install Luau 0.751 or pass --cli-dir / set GUNFU_LUAU_CLI."
        )


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--cli-dir",
        type=Path,
        default=Path(os.environ.get("GUNFU_LUAU_CLI", DEFAULT_CLI)),
        help="directory containing luau, luau-compile, and luau-analyze",
    )
    args = parser.parse_args()
    cli = args.cli_dir.expanduser().resolve()
    tools = {name: cli / name for name in ("luau", "luau-compile", "luau-analyze")}
    for tool in tools.values():
        require_executable(tool)

    prelude = (FIXTURES / "prelude.luau").read_text(encoding="utf-8")
    worker = WORKER.read_text(encoding="utf-8")

    with tempfile.TemporaryDirectory(prefix="gunfu-luau-tests-") as temporary:
        temp = Path(temporary)
        for script in SCRIPTS:
            source = script.read_text(encoding="utf-8")
            compiled = subprocess.run(
                [str(tools["luau-compile"]), "--binary", str(script)],
                cwd=ROOT,
                capture_output=True,
                check=False,
            )
            if compiled.returncode != 0 or not compiled.stdout:
                raise TestFailure(format_process([str(tools["luau-compile"]), "--binary", str(script)], compiled))
            (temp / f"{script.stem}.lbc").write_bytes(compiled.stdout)

            analyzed = temp / script.name
            analyzed.write_text(analyzer_source(source), encoding="utf-8")
            result = run_text([str(tools["luau-analyze"]), str(analyzed)])
            if result.stdout or result.stderr:
                raise TestFailure(
                    f"analyzer emitted diagnostics for {script.name}:\n"
                    f"{result.stdout}{result.stderr}"
                )
        print("official Luau compile + analyzer: OK (2 scripts; VISE host typed as any)")

        for name, parts, expected in SCENARIOS:
            chunks = [prelude, worker]
            for part in parts:
                chunks.append(worker if part is None else (FIXTURES / part).read_text(encoding="utf-8"))
            fixture = temp / f"{name}_combined.luau"
            fixture.write_text("\n\n".join(chunks), encoding="utf-8")
            result = run_text([str(tools["luau"]), str(fixture)])
            for marker in expected:
                if marker not in result.stdout.splitlines():
                    raise TestFailure(
                        f"scenario {name} did not print {marker!r}\n"
                        f"stdout:\n{result.stdout}\nstderr:\n{result.stderr}"
                    )
            print(result.stdout, end="")

    print("all official-Luau VM scenario tests passed")
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except TestFailure as error:
        print(error, file=sys.stderr)
        raise SystemExit(1)
