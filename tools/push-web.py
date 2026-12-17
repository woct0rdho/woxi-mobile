#!/usr/bin/env python3
"""Push web assets into a running automation build and reload the page.

CSS/JS/HTML edits under app/src/main/assets/www can be tested without rebuilding the APK
or restarting the app: the automation build's WebView serves files from the app's
files/hot/www directory in place of the APK assets when they exist. Kotlin/engine changes
still need a normal rebuild/install.

Usage (from the repo, with the automation debug build installed and running):
    python tools/push-web.py                          # push all assets and reload
    python tools/push-web.py app/src/main/assets/www/js/assist-bar.js
    python tools/push-web.py --no-reload css/app.css  # path relative to www/ is accepted
    python tools/push-web.py --clear --no-reload      # drop hot overrides, use APK assets
"""

import base64
import io
import os
import shutil
import subprocess
import sys
import tarfile

PKG = "com.woctordho.woximobile"
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
WWW = os.path.join(ROOT, "app", "src", "main", "assets", "www")


def find_adb():
    explicit = os.environ.get("WOXI_ADB")
    if explicit and os.path.isfile(explicit):
        return explicit
    on_path = shutil.which("adb")
    if on_path:
        return on_path
    roots = [
        os.environ.get("ANDROID_HOME"),
        os.environ.get("ANDROID_SDK_ROOT"),
        os.path.join(os.environ.get("LOCALAPPDATA", ""), "Android", "Sdk"),
    ]
    for root in roots:
        if root and os.path.isfile(os.path.join(root, "platform-tools", "adb.exe")):
            return os.path.join(root, "platform-tools", "adb.exe")
    raise SystemExit("adb not found: set WOXI_ADB or ANDROID_HOME")


ADB = find_adb()
SERIAL = os.environ.get("WOXI_ADB_SERIAL")


def adb(*args, data=None):
    cmd = [ADB]
    if SERIAL:
        cmd += ["-s", SERIAL]
    cmd += list(args)
    return subprocess.run(cmd, check=False, input=data, capture_output=True)


def quote(path):
    return "'" + path.replace("'", "'\"'\"'") + "'"


def remote_script(script):
    return quote(script)


def encode_base64_lines(data):
    encoded = base64.b64encode(data).decode("ascii")
    return "\n".join(encoded[i : i + 76] for i in range(0, len(encoded), 76))


def push_file(rel, data):
    rel_remote = "files/hot/www/" + rel.replace("\\", "/")
    directory = os.path.dirname(rel_remote)
    script = f"mkdir -p {quote(directory)} && base64 -d > {quote(rel_remote)}"
    payload = (encode_base64_lines(data) + "\n").encode("ascii") if data else b""
    result = adb("shell", f"run-as {PKG} sh -c {remote_script(script)}", data=payload)
    if result.returncode != 0 or result.stderr.strip():
        raise SystemExit(f"push failed for {rel}: {result.stderr.decode('utf-8', 'replace').strip()}")


def push_files(entries):
    if len(entries) == 1:
        push_file(*entries[0])
        return
    # Stream a base64-encoded tar archive in one shell call (avoids mksh heredoc temp files
    # in /data/local, which fail under run-as, and keeps binary assets intact on Windows).
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode="w") as archive:
        for rel, data in entries:
            info = tarfile.TarInfo(name=rel.replace("\\", "/"))
            info.size = len(data)
            info.mode = 0o644
            archive.addfile(info, io.BytesIO(data))
    payload = (encode_base64_lines(buf.getvalue()) + "\n").encode("ascii")
    script = "mkdir -p files/hot/www && base64 -d | tar -xf - -C files/hot/www"
    result = adb("shell", f"run-as {PKG} sh -c {remote_script(script)}", data=payload)
    if result.returncode != 0 or result.stderr.strip():
        err = result.stderr.decode("utf-8", "replace").strip()
        out = result.stdout.decode("utf-8", "replace").strip()
        raise SystemExit(f"batch push failed: {err or out}")


def resolve_argument(arg):
    candidates = [arg, os.path.join(ROOT, arg), os.path.join(WWW, arg)]
    for candidate in candidates:
        path = os.path.abspath(candidate)
        if os.path.isfile(path):
            return path
    raise SystemExit(f"no such asset: {arg}")


def main(argv):
    args = list(argv[1:])
    reload = True
    clear = False
    if "--no-reload" in args:
        args.remove("--no-reload")
        reload = False
    if "--clear" in args:
        args.remove("--clear")
        clear = True
    if clear:
        result = adb("shell", f"run-as {PKG} rm -rf files/hot")
        if result.returncode != 0:
            raise SystemExit(result.stderr.decode("utf-8", "replace"))
        print("cleared files/hot")
        if not args:
            if reload:
                request_reload()
            print("0 file(s) pushed to files/hot/www")
            return 0
    if args:
        files = [resolve_argument(arg) for arg in args]
    else:
        files = []
        for directory, _, names in os.walk(WWW):
            for name in sorted(names):
                files.append(os.path.join(directory, name))
    entries = []
    for path in files:
        rel = os.path.relpath(path, WWW)
        if rel.startswith(".."):
            raise SystemExit(f"asset is outside {WWW}: {path}")
        with open(path, "rb") as handle:
            entries.append((rel, handle.read()))
    if entries:
        push_files([(rel.replace(os.sep, "/"), data) for rel, data in entries])
        for rel, _ in entries:
            print(f"pushed {rel}")
    pushed = len(entries)
    if reload:
        request_reload()
    print(f"{pushed} file(s) pushed to files/hot/www")


def request_reload():
    result = adb(
        "shell",
        "am start -n " + PKG + "/.MainActivity --es woxi_action " + quote("reload"),
    )
    if result.returncode != 0:
        print(result.stderr.decode("utf-8", "replace"))
        return 1
    print("reload requested")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
