#!/usr/bin/env python3
"""Check that tracked Python files' git modes agree with their shebangs.

Ruff's EXE001 and EXE002 rules do not run on Windows or WSL: ruff reads the filesystem's
permission bits, which those systems do not store, and never consults git. The git index
is what Linux CI checks out, so a file staged from Windows with a shebang and mode 100644
only fails after pushing. This checks the index directly and, with `--fix`, updates the
index bit with `git update-index --chmod=...`, which works on Windows too.
`.githooks/pre-commit` runs it without `--fix`.
"""

import subprocess
import sys

CHMOD = {"EXE001": "+x", "EXE002": "-x"}


def git(*args: str) -> bytes:
    return subprocess.run(["git", *args], check=True, capture_output=True).stdout


def main() -> int:
    args = sys.argv[1:]
    if args not in ([], ["--fix"]):
        print(f"usage: {sys.argv[0]} [--fix]", file=sys.stderr)
        return 2
    fix = args == ["--fix"]

    problems = []
    for entry in git("ls-files", "--stage", "-z", "--full-name", "--", "*.py").split(b"\0"):
        if not entry:
            continue
        meta, _, raw_path = entry.partition(b"\t")
        fields = meta.split()
        if len(fields) != 3 or fields[2] != b"0":
            continue  # unmerged entry
        mode = fields[0].decode()
        if mode not in ("100644", "100755"):
            continue  # symlink or submodule
        path = raw_path.decode()
        shebang = git("cat-file", "blob", f":{path}").startswith(b"#!")
        if shebang and mode != "100755":
            problems.append(("EXE001", path, mode))
        elif not shebang and mode == "100755":
            problems.append(("EXE002", path, mode))

    if not problems:
        return 0
    if fix:
        for rule, path, _ in problems:
            git("update-index", f"--chmod={CHMOD[rule]}", "--", path)
            print(f"{path}: {rule} fixed ({CHMOD[rule]})")
        return 0
    for rule, path, mode in problems:
        message = (
            "shebang is present but the file is not executable"
            if rule == "EXE001"
            else "file is executable but has no shebang"
        )
        print(f"{path}: {rule} ({mode}): {message}")
        print(f"  fix: git update-index --chmod={CHMOD[rule]} -- {path}")
    print("or fix them all with `python tools/check-executable.py --fix`")
    return 1


if __name__ == "__main__":
    raise SystemExit(main())
