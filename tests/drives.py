# /// script
# requires-python = ">=3.10"
# dependencies = ["comtypes"]
# ///
"""Runs the whole app on a hidden desktop and lets Windows use an account of the
test server as a drive with a letter of its own. Needs WinFsp.

    uv run tests/servers.py uv run tests/drives.py <exe with debug assertions> <scripts folder of the skill>
"""
import ctypes, ctypes.wintypes as w, filecmp, json, os, pathlib, shutil, string, subprocess, sys, tempfile, threading, time

sys.path.insert(0, sys.argv[2])
from hidden import CLOSE, Desktop, wait

exe = pathlib.Path(sys.argv[1]).resolve()
there = pathlib.Path(os.environ["TEST_FOLDER"]) / "nextcloud/files"
data = pathlib.Path(tempfile.mkdtemp(prefix="ltf-drives-"))
used = ctypes.windll.kernel32.GetLogicalDrives()
letter, other = [name + ":" for name in reversed(string.ascii_uppercase) if not used & 1 << ord(name) - 65][:2]
drive, inside = pathlib.Path(letter + "\\"), pathlib.Path(other + "\\")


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
(data / "settings.json").write_text(json.dumps({"check_updates": False, "drives": [{"account": "nc", "letter": letter}, {"account": "nc", "path": "Work/Inside", "letter": other}]}))
(there / "Work/Inside/Deep").mkdir(parents=True)
(there / "Work/Inside/in.txt").write_text("inside")
(there / "Work/Inside/Deep/deep.txt").write_text("deep")
(there / "already here.txt").write_text("from the cloud")
source = pathlib.Path(__file__).resolve().parent.parent / "src"
waiting = lambda: list((data / "Drives/nc").glob("*.json"))


def same(one, two):
    found = filecmp.dircmp(one, two)
    names = found.left_only + found.right_only + found.funny_files
    exact = filecmp.cmpfiles(one, two, found.common_files, shallow=False)
    return not names and not exact[1] + exact[2] and all(same(one / name, two / name) for name in found.common_dirs)


def shown_to_explorer(pid):
    """Whether the app tells Explorer about a file, as raw data; app.py takes it apart."""
    kernel = ctypes.WinDLL("kernel32")
    kernel.OpenFileMappingW.restype = kernel.MapViewOfFile.restype = ctypes.c_void_p
    kernel.OpenFileMappingW.argtypes = [w.DWORD, w.BOOL, w.LPCWSTR]
    kernel.MapViewOfFile.argtypes = [ctypes.c_void_p, w.DWORD, w.DWORD, w.DWORD, ctypes.c_size_t]
    kernel.UnmapViewOfFile.argtypes = kernel.CloseHandle.argtypes = [ctypes.c_void_p]

    def shared(name, size):
        section = kernel.OpenFileMappingW(4, False, name)
        view = section and kernel.MapViewOfFile(section, 4, 0, 0, 0)
        data = ctypes.string_at(view, size) if view else b""
        if view:
            kernel.UnmapViewOfFile(view)
        if section:
            kernel.CloseHandle(section)
        return data
    name = f"Local\\LTF Folder Sync badges 1 test {pid}"
    head = shared(name, 8)
    return shared(f"{name} {int.from_bytes(head, 'little')}", 4096) if head else b""


def run(*command):
    return subprocess.run(command, capture_output=True, text=True, creationflags=0x08000000)


def explorer(of):
    """What Explorer shows: how full it is and the file system."""
    script = f"$i = (New-Object -ComObject Shell.Application).NameSpace(17).Items() | ? Path -eq '{of}\\'; $i.Name, $i.ExtendedProperty('System.PercentFull'), $i.ExtendedProperty('System.Volume.FileSystem') -join '|'"
    return run("powershell", "-NoProfile", "-Command", script).stdout.strip()


with Desktop(data, LTF_HIDDEN_TEST="1", LTF_START_PAGE="drives", LTF_BADGES="1") as desktop:
    import comtypes.client
    comtypes.client.GetModule("UIAutomationCore.dll")
    from comtypes.gen import UIAutomationClient as uia
    client = comtypes.client.CreateObject(uia.CUIAutomation, interface=uia.IUIAutomation)

    def find(name, kind=None):
        found = client.CreatePropertyCondition(uia.UIA_NamePropertyId, name)
        if kind:
            found = client.CreateAndCondition(found, client.CreatePropertyCondition(uia.UIA_ControlTypePropertyId, kind))
        return client.ElementFromHandle(desktop.window()).FindFirst(uia.TreeScope_Descendants, found)

    def press(name):
        button = wait(f"found {name}", lambda: find(name, uia.UIA_ButtonControlTypeId))
        button.GetCurrentPattern(uia.UIA_InvokePatternId).QueryInterface(uia.IUIAutomationInvokePattern).Invoke()

    desktop.place(1500, 1000)
    desktop.run(exe)
    background = wait("background", desktop.background)
    wait("the drive appears", drive.exists, 30)
    size = shutil.disk_usage(drive)
    wait(f"its size is the one of the account {size}", lambda: abs(size.total - 10**10) < 5000 and abs(size.free - 9 * 10**9) < 5000)
    wait("what is in the account is on the drive", lambda: (drive / "already here.txt").read_text() == "from the cloud")
    shown = explorer(letter)
    wait(f"Explorer has its bar and no other line: {shown}", lambda: shown == f"Nextcloud ({letter})|10|NTFS")
    wait("a folder is a drive", lambda: sorted(os.listdir(inside)) == ["Deep", "in.txt"], 20)
    shown = explorer(other)
    wait(f"it has the name of the folder: {shown}", lambda: shown == f"Inside ({other})|10|NTFS")
    (inside / "from here.txt").write_text("here")
    wait("a file arrives in the folder", lambda: (there / "Work/Inside/from here.txt").exists() and (there / "Work/Inside/from here.txt").read_text() == "here")
    window = wait("window", desktop.window, 20)
    item = wait("found Drives", lambda: find("Drives", uia.UIA_ListItemControlTypeId))
    item.GetCurrentPattern(uia.UIA_SelectionItemPatternId).QueryInterface(uia.IUIAutomationSelectionItemPattern).Select()
    press(f"Edit {other}")
    field = wait("found the folder", lambda: find("Folder", uia.UIA_EditControlTypeId))
    field.GetCurrentPattern(uia.UIA_ValuePatternId).QueryInterface(uia.IUIAutomationValuePattern).SetValue("\\Work\\Inside\\Deep")
    time.sleep(0.5)
    press("Save")
    wait("another folder takes its place at once", lambda: inside.exists() and os.listdir(inside) == ["deep.txt"], 15)
    toggle = lambda: find(f"{other} on").GetCurrentPattern(uia.UIA_TogglePatternId).QueryInterface(uia.IUIAutomationTogglePattern).Toggle()
    toggle()
    wait("switched off, it is gone", lambda: not inside.exists() and drive.exists())
    toggle()
    wait("switched on, it is back", lambda: inside.exists() and os.listdir(inside) == ["deep.txt"], 15)
    told = lambda: f"{letter.lower()}/badge.bin".encode() in shown_to_explorer(desktop.pid(background))
    (drive / "Badge.bin").write_bytes(bytes(20_000_000))
    wait("Explorer is told what is being uploaded", told, 5)
    wait("and when it is done", lambda: not told() and (there / "Badge.bin").exists() and (there / "Badge.bin").stat().st_size == 20_000_000, 20)
    (drive / "Badge.bin").unlink()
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

def after_a_restart():
    (there.parent.parent / "full").touch()
    with Desktop(data, LTF_HIDDEN_TEST="1") as desktop:
        desktop.run(exe)
        background = wait("started again", desktop.background)
        wait("the last file is there", lambda: (there / "late.txt").exists() and (there / "late.txt").read_text() == "late", 40)
        wait("nothing waits any more", lambda: not waiting())
        wait("a full account has no room", lambda: shutil.disk_usage(drive).free == 4096, 90)
        shown = explorer(letter)
        wait(f"and a full bar: {shown}", lambda: shown == f"Nextcloud ({letter})|99|NTFS")
        pid = desktop.pid(background)
        # Without a chance to clean up.
        Desktop.kill(pid)
        wait("a crash takes the drive away as well", lambda: not drive.exists(), 20)


# UI Automation ties this thread to its desktop, so the next one needs another.
thread = threading.Thread(target=after_a_restart)
thread.start()
thread.join()

print("log:", (data / "app.log").read_text().strip())
if (data / "crash.log").exists():
    print((data / "crash.log").read_text())
    wait.failed = True
shutil.rmtree(data, ignore_errors=True)
print("FAILED" if wait.failed else "ALL GOOD")
sys.exit(wait.failed)