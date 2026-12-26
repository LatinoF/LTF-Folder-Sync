"""Chooses drives on the Accounts page, in a preview without a background process.

    uv run --with comtypes tests/accounts.py <debug exe> <skill scripts> <demo data>
"""
import json, pathlib, shutil, sys, tempfile, time

sys.path.insert(0, sys.argv[2])
from hidden import Desktop, wait

data = pathlib.Path(tempfile.mkdtemp(prefix="ltf-accounts-"))
for file in pathlib.Path(sys.argv[3]).glob("*.json"):
    shutil.copy(file, data)
settings = json.loads((data / "settings.json").read_text(encoding="utf-8"))
(data / "settings.json").write_text(json.dumps(settings | {"jobs": []}), encoding="utf-8")
drives = lambda: {drive["account"]: drive["letter"] for drive in json.loads((data / "settings.json").read_text(encoding="utf-8"))["drives"]}
before = drives()

with Desktop(data, LTF_START_PAGE="accounts") as desktop:
    import comtypes.client
    comtypes.client.GetModule("UIAutomationCore.dll")
    from comtypes.gen import UIAutomationClient as uia
    client = comtypes.client.CreateObject(uia.CUIAutomation, interface=uia.IUIAutomation)
    desktop.place(2100, 1200)
    desktop.run(pathlib.Path(sys.argv[1]).resolve())
    window = wait("window", desktop.window, 20)

    def find(name, inside=None):
        root = inside or client.ElementFromHandle(window)
        return root.FindFirst(uia.TreeScope_Descendants, client.CreatePropertyCondition(uia.UIA_NamePropertyId, name))

    def choose(account, option):
        box = wait(f"found the drive of {account}", lambda: find(f"Drive for {account}"))
        box.GetCurrentPattern(uia.UIA_ExpandCollapsePatternId).QueryInterface(uia.IUIAutomationExpandCollapsePattern).Expand()
        item = wait(f"found {option}", lambda: find(option, box) or find(option))
        item.GetCurrentPattern(uia.UIA_SelectionItemPatternId).QueryInterface(uia.IUIAutomationSelectionItemPattern).Select()
        box.GetCurrentPattern(uia.UIA_ExpandCollapsePatternId).QueryInterface(uia.IUIAutomationExpandCollapsePattern).Collapse()

    time.sleep(3)
    wait("showing the page changes nothing", lambda: drives() == before, 1)
    letter = next(name for name in reversed("DEFGHIJKLMNOPQRSTUVWXYZ") if not pathlib.Path(name + ":\\").exists() and name + ":" not in before.values())
    choose("WebDAV (alex)", f"Drive {letter}:")
    wait("a drive is saved", lambda: drives() == before | {"dav": letter + ":"})
    choose("MEGA (alex@example.com)", "No drive")
    wait("a drive is taken away", lambda: drives() == {"od": before["od"], "dav": letter + ":"})
    time.sleep(1)
    wait("and it stays like that", lambda: drives() == {"od": before["od"], "dav": letter + ":"}, 1)
    find("Remove, OneDrive (alex@example.com)").GetCurrentPattern(uia.UIA_InvokePatternId).QueryInterface(uia.IUIAutomationInvokePattern).Invoke()
    wait("an account with a drive is not removed", lambda: find(f"It is still drive {before['od']}: choose No drive first"))
    wait("still open", desktop.window)
shutil.rmtree(data, ignore_errors=True)
print("FAILED" if wait.failed else "ALL GOOD")
sys.exit(wait.failed)