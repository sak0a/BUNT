"""Names that a package of BUNT has or had from before, and those in the package of Jaxe that ours is made from.

Nothing else in tools/ knows them. launcher/src-tauri/src/updates/former.rs has the whole story.
"""

import hashlib

# Updates from a BUNT that had the Classic launcher need these in the ZIP. BUNT.exe takes them away again and Setup leaves them out. The
# launcher compares them byte for byte.
STAND_INS = {"jaxe.ps1": "release/former/launcher.ps1", "jaxe Launcher.cmd": "release/former/launcher.cmd",
             "bin/jaxe.exe": "release/former/engine.txt"}
# The engine of a BUNT until then.
ENGINE = "bin/jaxe.exe"
# Those updaters take the folder of the only one.
SCRIPT = "jaxe.ps1"
# What they look for in it, to know a launcher that says when its window is up.
ANSWERS = b"JAXE_LAUNCHER_READY"

# Starters of the PowerShell launcher, which BUNT had beside BUNT.exe until v2027.01.02.2, and older ones.
GONE = {"bunt classic.cmd", "jaxe-irradiance-limit.cmd", "jaxe-classic-launcher.cmd"}
RETIRED = {"jaxe launcher.exe": "jaxe Launcher.exe", "jaxe-launcher.exe": "jaxe-launcher.exe"}

# What came with the older engine for RX 6000 cards, until January 2027. A runtime can still have it.
OLDER_ENGINE = ("bin/jaxe-rx6000.exe", "bin/jaxe-rx6000.ver", "bin/BUNT-RX6000.zip")

# Of the package of Jaxe: what we have a file of our own for, and what gets another name.
BASE_GONE = {ENGINE, "jaxe.ico", "licenses/FasterMP/fastermp-jaxe-source.patch"}
BASE_NAMES = {"saves/jaxe-saves.zip": "saves/bunt-saves.zip"}


def wide(text):
    return text.encode("utf-16le")


# Two mods in it are built for Jaxe and go by its name: Kerosene looks at the name of the program it runs in, and takes F12
# for its menu, and Quicksave waits for a switch. Their patches in this checkout have our name in both places, which is as
# long. So a build from them differs from the files of that package in these words alone. What they are before and after is
# pinned, and anything else stops the build.
MODS = {
    "kerosene-patched/Kerosene.asi": (
        "a24e44c8204e9233e2acc8162ef668b85384d3eb2e7f187f8a3f833a027d841c",
        {wide("\0jaxe\0"): wide("\0bunt\0"), wide("Kerosene for Jaxe (F12)"): wide("Kerosene for BUNT (F12)")},
        "cafe463e001ddb1ec60f6ede639c6c286f72748d33125eafd5dd1ea8860334bc"),
    "mods/quicksave.dll": (
        "c6c5ef2b7b8ccf1d1a943325f98ea2f0ccbd1573fb5fdf2c763beb9270817117",
        {wide("\0JAXE_QUICKSAVE\0"): wide("\0BUNT_QUICKSAVE\0"), b"0.2.2-jaxe-story": b"0.2.2-bunt-story"},
        "bebd0e9e7af765c8f1569b86e5fcc2b6b24de517405f1f192c768c5f58b3deb3"),
}
# The whole source of one of them, for whoever wants to build it.
SOURCE = "licenses/quicksave/source/"


def from_base(name, data):
    """A file of Jaxe's package as ours has it: its name and its bytes. None when it is left out."""
    if name in BASE_GONE:
        return None
    if name in MODS:
        before, words, after = MODS[name]
        if hashlib.sha256(data).hexdigest() != before:
            raise ValueError(f"{name} is not the build of Jaxe's that tools/former_names.py knows")
        for old, new in words.items():
            if data.count(old) != 1 or len(old) != len(new):
                raise ValueError(f"{name} does not have {old!r} once")
            data = data.replace(old, new)
        if hashlib.sha256(data).hexdigest() != after:
            raise ValueError(f"{name} came out another one than it should")
    elif name.startswith(SOURCE) and not name.endswith("/LICENSE"):
        for old, new in {b"JAXE": b"BUNT", b"Jaxe": b"BUNT", b"jaxe": b"bunt"}.items():
            data = data.replace(old, new)
    return BASE_NAMES.get(name, name), data
