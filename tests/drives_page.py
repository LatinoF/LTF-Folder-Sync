"""Adds, changes, and removes drives in a preview without a background process.

    uv run --with comtypes tests/drives_page.py <debug exe> <skill scripts> <demo data>
"""
import json, pathlib, shutil, sys, tempfile, time

sys.path.insert(0, sys.argv[2])
from hidden import Desktop, wait

data = pathlib.Path(tempfile.mkdtemp(prefix="ltf-accounts-"))
for file in pathlib.Path(sys.argv[3]).glob("*.json"):
    shutil.copy(file, data)
settings = json.loads((data / "settings.json").read_text(encoding="utf-8"))
(data / "settings.json").write_text(json.dumps(settings | {"jobs": []}), encoding="utf-8")
drives = lambda: {drive["letter"]: (drive["account"], drive["path"]) for drive in json.loads((data / "settings.json").read_text(encoding="utf-8"))["drives"]}
before = drives()

with Desktop(data, LTF_START_PAGE="drives") as desktop:
    import comtypes.client
    comtypes.client.GetModule("UIAutomationCore.dll")
    from comtypes.gen import UIAutomationClient as uia
    client = comtypes.client.CreateObject(uia.CUIAutomation, interface=uia.IUIAutomation)
    desktop.place(2100, 1200)
    desktop.run(pathlib.Path(sys.argv[1]).resolve())
    window = wait("window", desktop.window, 20)

    def find(name, inside=None, kind=None):
        root = inside or client.ElementFromHandle(window)
        found = client.CreatePropertyCondition(uia.UIA_NamePropertyId, name)
        if kind:
            found = client.CreateAndCondition(found, client.CreatePropertyCondition(uia.UIA_ControlTypePropertyId, kind))
        return root.FindFirst(uia.TreeScope_Descendants, found)

    def press(name):
        button = wait(f"found {name}", lambda: find(name, kind=uia.UIA_ButtonControlTypeId))
        button.GetCurrentPattern(uia.UIA_InvokePatternId).QueryInterface(uia.IUIAutomationInvokePattern).Invoke()

    def choose(name, option):
        box = wait(f"found {name}", lambda: find(name, kind=uia.UIA_ComboBoxControlTypeId))
        box.GetCurrentPattern(uia.UIA_ExpandCollapsePatternId).QueryInterface(uia.IUIAutomationExpandCollapsePattern).Expand()
        item = wait(f"found {option}", lambda: find(option, box) or find(option))
        item.GetCurrentPattern(uia.UIA_SelectionItemPatternId).QueryInterface(uia.IUIAutomationSelectionItemPattern).Select()
        box.GetCurrentPattern(uia.UIA_ExpandCollapsePatternId).QueryInterface(uia.IUIAutomationExpandCollapsePattern).Collapse()

    def write(name, text):
        find(name, kind=uia.UIA_EditControlTypeId).GetCurrentPattern(uia.UIA_ValuePatternId).QueryInterface(uia.IUIAutomationValuePattern).SetValue(text)
        time.sleep(0.3)

    time.sleep(3)
    wait("showing the page changes nothing", lambda: drives() == before, 1)
    letter = next(name for name in reversed("DEFGHIJKLMNOPQRSTUVWXYZ") if not pathlib.Path(name + ":\\").exists() and name + ":" not in before) + ":"
    press("Add drive")
    choose("Account", "WebDAV (alex)")
    choose("Drive letter", letter)
    write("Folder", "/Site/New/")
    press("Save")
    wait("a drive for a folder is saved", lambda: drives() == before | {letter: ("dav", "Site/New")})
    press(f"Edit {letter}")
    write("Folder", "")
    press("Save")
    wait("it is the whole account now", lambda: drives() == before | {letter: ("dav", "")})
    enabled = lambda: {drive["letter"]: drive["enabled"] for drive in json.loads((data / "settings.json").read_text(encoding="utf-8"))["drives"]}
    for on in (False, True):
        find(f"{letter} on").GetCurrentPattern(uia.UIA_TogglePatternId).QueryInterface(uia.IUIAutomationTogglePattern).Toggle()
        wait(f"the switch is saved as {on}", lambda: enabled()[letter] == on)
    press("Add drive")
    choose("Account", "WebDAV (alex)")
    press("Save")
    wait("the same is not a drive twice", lambda: find(f"This folder is already drive {letter}"))
    write("Folder", "../up")
    press("Save")
    wait("a wrong folder is refused", lambda: find("This is not a folder"))
    press("Cancel")
    press("Edit M:")
    write("Folder", "Else")
    press("Save")
    wait("the folder stays while files are uploaded", lambda: find("Wait until 3 files are uploaded, then change the folder"))
    press("Cancel")
    wait("nothing else changed", lambda: drives() == before | {letter: ("dav", "")}, 1)
    wait("still open", desktop.window)
shutil.rmtree(data, ignore_errors=True)
print("FAILED" if wait.failed else "ALL GOOD")
sys.exit(wait.failed)