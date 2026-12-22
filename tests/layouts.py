"""Switches between the layouts of the Folders page while it is open, on a hidden
desktop, and uses the switches and buttons in each.

    uv run --with comtypes --with pillow tests/layouts.py <debug exe> <skill scripts> <demo data>
"""
import ctypes, ctypes.wintypes, json, pathlib, shutil, sys, tempfile, time

from PIL import Image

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

    # Sizes are not enough: a border too faint to see makes the bar look lower.
    def drawn(image, name, inside):
        """First and last row that stand out from the page, left of the content."""
        area, origin = find(name).CurrentBoundingRectangle, ctypes.wintypes.RECT()
        ctypes.windll.user32.GetWindowRect(ctypes.c_void_p(window), ctypes.byref(origin))
        x, top, bottom = area.left - origin.left + inside, area.top - origin.top - 20, area.bottom - origin.top + 20
        column = [image.getpixel((x, y)) for y in range(top, bottom)]
        rows = [top + y for y, color in enumerate(column) if max(abs(a - b) for a, b in zip(color, column[0])) > 5]
        return rows[0], rows[-1]

    wait("found Show as table", lambda: find("Show as table") or find("Show as table, selected"))
    time.sleep(2)
    shot = data / "page.png"
    desktop.shot(window, shot)
    with Image.open(shot) as file:
        image = file.convert("RGB")
    bar, button = drawn(image, "Show as table", 8), drawn(image, "Sync all", 14)
    wait(f"the layout bar {bar} is drawn as high as the buttons {button}", lambda: bar == button, 1)

    def selected_tab():
        """Width and height of the tab filled with the accent color."""
        time.sleep(0.5)
        desktop.shot(window, shot)
        with Image.open(shot) as file:
            image = file.convert("RGB")
        left, right = (find(name).CurrentBoundingRectangle for name in ("Add sync", "Sync all"))
        points = [
            (x, y)
            for x in range(left.right + 20, right.left)
            for y in range(right.top, right.bottom)
            if (color := image.getpixel((x, y)))[2] - color[0] > 60
        ]
        return tuple(max(p[i] for p in points) - min(p[i] for p in points) + 1 for i in (0, 1))

    first = settings()["jobs"][0]
    for layout in ("Table", "Tiles", "Rows", "Tiles", "Table", "Rows"):
        if not find(f"Show as {layout.lower()}, selected"):
            use(f"Show as {layout.lower()}")
        wait(f"{layout} saved", lambda: settings().get("folders_layout") == layout.lower())
        size = selected_tab()
        wait(f"{layout}: the selected tab is square {size}", lambda: size[0] == size[1], 1)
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