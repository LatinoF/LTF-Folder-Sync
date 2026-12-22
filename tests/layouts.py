"""Switches between the layouts of the Folders page while it is open, on a hidden
desktop, and uses the switches and buttons in each.

    uv run --with comtypes tests/layouts.py <debug exe> <skill scripts> <demo data>
"""
import ctypes, json, pathlib, shutil, sys, tempfile

sys.path.insert(0, sys.argv[2])
from hidden import Desktop, wait

data = pathlib.Path(tempfile.mkdtemp(prefix="ltf-layouts-"))
for file in pathlib.Path(sys.argv[3]).glob("*.json"):
    shutil.copy(file, data)
settings = lambda: json.loads((data / "settings.json").read_text(encoding="utf-8"))

with Desktop(data, LTF_START_PAGE="folders") as desktop:
    # After the thread moved to the hidden desktop.
    import comtypes.client
    comtypes.client.GetModule("UIAutomationCore.dll")
    from comtypes.gen import UIAutomationClient as uia
    client = comtypes.client.CreateObject(uia.CUIAutomation, interface=uia.IUIAutomation)
    desktop.place(2100, 1200)
    desktop.run(pathlib.Path(sys.argv[1]).resolve())
    window = wait("window", desktop.window, 20)

    def find(name):
        try:
            root = client.ElementFromHandle(window)
            return root.FindFirst(uia.TreeScope_Descendants, client.CreatePropertyCondition(uia.UIA_NamePropertyId, name))
        except comtypes.COMError:
            return None

    def use(name, pattern=uia.UIA_InvokePatternId, kind=uia.IUIAutomationInvokePattern):
        element = wait(f"found {name}", lambda: find(name))
        if element:
            control = element.GetCurrentPattern(pattern).QueryInterface(kind)
            control.Invoke() if pattern == uia.UIA_InvokePatternId else control.Toggle()

    def middle_and_height(name):
        area = find(name).CurrentBoundingRectangle
        return (area.top + area.bottom) / 2, area.bottom - area.top

    # The frame of the bar is 4 units on each side of its tabs.
    frame = 8 * ctypes.windll.user32.GetDpiForWindow(window) / 96
    wait("found Show as table", lambda: find("Show as table") or find("Show as table, selected"))
    (bar, tabs), (line, button) = middle_and_height("Show as tiles"), middle_and_height("Sync all")
    wait("the layout bar is as high as the buttons", lambda: abs(tabs + frame - button) <= 1 and abs(bar - line) <= 1, 1)

    first = settings()["jobs"][0]
    for layout in ("Table", "Tiles", "Rows", "Tiles", "Table", "Rows"):
        if not find(f"Show as {layout.lower()}, selected"):
            use(f"Show as {layout.lower()}")
        wait(f"{layout} saved", lambda: settings().get("folders_layout") == layout.lower())
        for on in (False, True):
            use(f"{first['name']} on", uia.UIA_TogglePatternId, uia.IUIAutomationTogglePattern)
            wait(f"{layout}: switch {'on' if on else 'off'}", lambda: settings()["jobs"][0]["enabled"] == on)
        wait(f"{layout}: sync button", lambda: find(f"Sync {first['name']}"))
    use(f"Edit {first['name']}")
    wait("the editor opens", lambda: find("Save"))
    wait("still open", desktop.window)
shutil.rmtree(data, ignore_errors=True)
print("FAILED" if wait.failed else "ALL GOOD")
raise SystemExit(wait.failed)