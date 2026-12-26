"""Runs the whole app on a hidden desktop and lets it sync real folders.

    python tests/app.py <exe with debug assertions> <scripts folder of the skill>
"""
import ctypes, json, pathlib, shutil, sys, tempfile, time

sys.path.insert(0, sys.argv[2])
from hidden import CLOSE, Desktop, memory, wait

root = pathlib.Path(tempfile.mkdtemp(prefix="ltf-e2e-"))
data, a, b, c, d = (root / name for name in ("data", "a", "b", "c", "d"))
for folder in (data, a / "sub", c, d):
    folder.mkdir(parents=True)
(a / "sub/one.txt").write_text("one")
(c / "new.txt").write_text("new")
(d / "old.txt").write_text("old")
place = lambda path: {"account": "", "path": str(path)}
(data / "settings.json").write_text(json.dumps({"check_updates": False, "jobs": [
    {"id": "live", "name": "Live", "mode": "two_way", "left": place(a), "right": place(b), "when": "change"},
    {"id": "mirror", "name": "Mirror", "mode": "mirror", "left": place(c), "right": place(d), "when": "60"},
    {"id": "hand", "name": "Hand", "mode": "backup", "left": place(a), "right": place(root / "e"), "when": "manual"},
    {"id": "off", "name": "Off", "mode": "backup", "left": place(a), "right": place(root / "g"), "when": "change", "enabled": False},
    {"id": "gone", "name": "Gone", "mode": "backup", "left": place(root / "none"), "right": place(root / "f"), "when": "5"},
]}))


def status(job):
    try:
        return json.loads((data / "status.json").read_text())["statuses"].get(job, {}).get("phase")
    except (OSError, ValueError):
        return None


def badges():
    """What the app leaves for Explorer: the badge of each folder, by its name."""
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.OpenFileMappingW.restype = kernel.MapViewOfFile.restype = ctypes.c_void_p
    kernel.OpenFileMappingW.argtypes = [ctypes.c_uint32, ctypes.c_int, ctypes.c_wchar_p]
    kernel.MapViewOfFile.argtypes = [ctypes.c_void_p, ctypes.c_uint32, ctypes.c_uint32, ctypes.c_uint32, ctypes.c_size_t]

    def shared(name, size):
        section = kernel.OpenFileMappingW(4, 0, name)
        view = section and kernel.MapViewOfFile(section, 4, 0, 0, 0)
        data = ctypes.string_at(view, size) if view else None
        if view:
            kernel.UnmapViewOfFile(ctypes.c_void_p(view))
        if section:
            kernel.CloseHandle(ctypes.c_void_p(section))
        return data

    name = f"Local\\LTF Folder Sync badges 1 test {pid}"
    head = shared(name, 8)
    data = head and shared(f"{name} {int.from_bytes(head, 'little')}", 4096)
    if not data:
        return {}
    at = 0

    def number():
        nonlocal at
        at += 8
        return int.from_bytes(data[at - 8:at], "little")

    def texts():
        nonlocal at
        found = []
        for _ in range(number()):
            length = number()
            found.append(data[at:at + length].decode())
            at += length
        return found

    number()
    found = {}
    for _ in range(number()):
        paths, badge = texts(), number()
        number(), number(), texts()
        for size in (24, 8, 8):
            count = number()
            at += count * size
        found.setdefault(paths[0].rpartition("/")[2], set()).add(["", "off", "in sync", "syncing", "problem"][badge])
    return found


with Desktop(data, LTF_HIDDEN_TEST="1", LTF_BADGES="1") as desktop:
    desktop.place(1500, 1000)
    desktop.run(pathlib.Path(sys.argv[1]).resolve())
    background = wait("background", desktop.background)
    window = wait("window", desktop.window)
    pid = desktop.pid(background)
    wait("the first sync creates and fills the folder", lambda: (b / "sub/one.txt").exists())
    wait("done", lambda: status("live") == "Done")
    wait("a mirror asks before it deletes", lambda: status("mirror") == "Asking")
    wait("a missing source is a failure", lambda: status("gone") == "Failed" and not (root / "f").exists())
    wait("Explorer is told how they are", lambda: badges() == {"a": {"in sync", "syncing", "off"}, "b": {"in sync"}, "c": {"problem"}, "d": {"problem"}, "e": {"syncing"}, "g": {"off"}, "none": {"problem"}, "f": {"problem"}})
    time.sleep(3)
    (b / "sub/two.txt").write_text("two")
    wait("a change on the right arrives on the left", lambda: (a / "sub/two.txt").exists(), 20)
    (a / "sub/one.txt").unlink()
    wait("a deletion arrives on the right", lambda: not (b / "sub/one.txt").exists(), 20)
    wait("one by hand did not run", lambda: status("hand") is None and not (root / "e").exists())
    wait("one that is off did not run", lambda: status("off") is None and not (root / "g").exists())
    wait("nothing was deleted without asking", lambda: (d / "old.txt").exists())
    desktop.post(window, CLOSE)
    wait("window closed", lambda: not desktop.window())
    (a / "three.txt").write_text("three")
    wait("it goes on without the window", lambda: (b / "three.txt").exists(), 20)
    time.sleep(25)
    print("      in the tray:", memory(pid))
    desktop.post(background, CLOSE)
    wait("ended", lambda: not Desktop.alive(pid))
    wait("nothing is left for Explorer", lambda: not badges())
print("log:", (data / "app.log").read_text().strip())
crash = data / "crash.log"
if crash.exists():
    print(crash.read_text())
    wait.failed = True
print("activity:", [(line["job"], line["what"], line["path"]) for line in json.loads((data / "activity.json").read_text())])
shutil.rmtree(root, ignore_errors=True)
print("FAILED" if wait.failed else "ALL GOOD")
sys.exit(wait.failed)