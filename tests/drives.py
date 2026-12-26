"""Runs the whole app on a hidden desktop and lets Windows use an account of the
test server as a drive with a letter of its own. Needs WinFsp.

    uv run tests/servers.py python tests/drives.py <exe with debug assertions> <scripts folder of the skill>
"""
import ctypes, ctypes.wintypes as w, filecmp, json, os, pathlib, shutil, string, subprocess, sys, tempfile, time

sys.path.insert(0, sys.argv[2])
from hidden import CLOSE, Desktop, wait

exe = pathlib.Path(sys.argv[1]).resolve()
there = pathlib.Path(os.environ["TEST_FOLDER"]) / "nextcloud/files"
data = pathlib.Path(tempfile.mkdtemp(prefix="ltf-drives-"))
used = ctypes.windll.kernel32.GetLogicalDrives()
letter = next(name for name in reversed(string.ascii_uppercase) if not used & 1 << ord(name) - 65) + ":"
drive = pathlib.Path(letter + "\\")


class Blob(ctypes.Structure):
    _fields_ = [("size", w.DWORD), ("data", ctypes.c_void_p)]


def protect(text):
    raw = text.encode()
    kept = ctypes.create_string_buffer(raw, len(raw))
    source, target = Blob(len(raw), ctypes.addressof(kept)), Blob()
    assert ctypes.windll.crypt32.CryptProtectData(ctypes.byref(source), None, None, None, None, 1, ctypes.byref(target))
    return ctypes.string_at(target.data, target.size)


account = {"id": "nc", "kind": "Nextcloud", "server": os.environ["TEST_NEXTCLOUD"], "user": "me@example.com"}
(data / "accounts.dat").write_bytes(protect(json.dumps([{"account": account, "secret": "app-secret", "path_name": "user"}])))
(data / "settings.json").write_text(json.dumps({"check_updates": False, "drives": [{"account": "nc", "letter": letter}]}))
(there / "already here.txt").write_text("from the cloud")
source = pathlib.Path(__file__).resolve().parent.parent / "src"
waiting = lambda: list((data / "Drives/nc").glob("*.json"))


def same(one, two):
    found = filecmp.dircmp(one, two)
    names = found.left_only + found.right_only + found.funny_files
    exact = filecmp.cmpfiles(one, two, found.common_files, shallow=False)
    return not names and not exact[1] + exact[2] and all(same(one / name, two / name) for name in found.common_dirs)


def run(*command):
    return subprocess.run(command, capture_output=True, text=True, creationflags=0x08000000)


with Desktop(data, LTF_HIDDEN_TEST="1") as desktop:
    desktop.place(1500, 1000)
    desktop.run(exe)
    background = wait("background", desktop.background)
    wait("the drive appears", drive.exists, 30)
    size = shutil.disk_usage(drive)
    wait(f"its size is the one of the account {size}", lambda: abs(size.total - 10**10) < 5000 and abs(size.free - 9 * 10**9) < 5000)
    wait("what is in the account is on the drive", lambda: (drive / "already here.txt").read_text() == "from the cloud")
    (drive / "New.txt").write_text("one")
    wait("a new file arrives", lambda: (there / "New.txt").exists() and (there / "New.txt").read_text() == "one")
    with open(drive / "New.txt", "a") as file:
        file.write(" two")
    wait("a change arrives", lambda: (there / "New.txt").read_text() == "one two")
    (drive / "New.txt").rename(drive / "Renamed.txt")
    wait("a new name arrives", lambda: (there / "Renamed.txt").exists() and not (there / "New.txt").exists())
    (drive / "Renamed.txt").unlink()
    wait("a deletion arrives", lambda: not (there / "Renamed.txt").exists())
    copied = run("robocopy", source, drive / "src", "/E", "/R:0")
    wait(f"robocopy copies a whole folder ({copied.returncode})", lambda: copied.returncode == 1)
    if copied.returncode != 1:
        print(copied.stdout[-1500:])
    wait("it is the same on the drive", lambda: same(source, drive / "src"))
    wait("it is uploaded", lambda: not waiting(), 120)
    wait("it is the same in the account", lambda: same(source, there / "src"))
    again = run("robocopy", source, drive / "src", "/E", "/R:0", "/FFT")
    wait(f"nothing is left to copy ({again.returncode})", lambda: again.returncode == 0)
    run("cmd", "/c", "rd", "/s", "/q", str(drive / "src"))
    wait("a folder with everything in it is deleted", lambda: not (drive / "src").exists() and not (there / "src").exists())
    pid = desktop.pid(background)
    (drive / "late.txt").write_text("late")
    desktop.post(background, CLOSE)
    wait("ended", lambda: not Desktop.alive(pid), 20)
    wait("the drive is gone", lambda: not drive.exists())
    wait("the last file waits or has arrived", lambda: len(waiting()) == 1 or (there / "late.txt").exists())

with Desktop(data, LTF_HIDDEN_TEST="1") as desktop:
    desktop.run(exe)
    background = wait("started again", desktop.background)
    wait("the last file is there", lambda: (there / "late.txt").exists() and (there / "late.txt").read_text() == "late", 40)
    wait("nothing waits any more", lambda: not waiting())
    pid = desktop.pid(background)
    # Without a chance to clean up.
    Desktop.kill(pid)
    wait("a crash takes the drive away as well", lambda: not drive.exists(), 20)

print("log:", (data / "app.log").read_text().strip())
if (data / "crash.log").exists():
    print((data / "crash.log").read_text())
    wait.failed = True
shutil.rmtree(data, ignore_errors=True)
print("FAILED" if wait.failed else "ALL GOOD")
sys.exit(wait.failed)