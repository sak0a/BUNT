"""Names that a package of BUNT has or had from before, and those in the package of Jaxe that ours is made from.

Nothing else in tools/ knows them. launcher/src-tauri/src/updates/former.rs has the whole story.
"""

# Updates from a BUNT before v2027.01.03 need these in the ZIP. BUNT.exe takes them away again and Setup leaves them out. The
# launcher compares them byte for byte.
STAND_INS = {"jaxe.ps1": "release/former/launcher.ps1", "jaxe Launcher.cmd": "release/former/launcher.cmd"}
# Those updaters take the folder of the only one.
SCRIPT = "jaxe.ps1"
# What they look for in it, to know a launcher that says when its window is up.
ANSWERS = b"JAXE_LAUNCHER_READY"

# Starters of the PowerShell launcher, which BUNT had beside BUNT.exe until v2027.01.02.2, and older ones.
GONE = {"bunt classic.cmd", "jaxe-irradiance-limit.cmd", "jaxe-classic-launcher.cmd"}
RETIRED = {"jaxe launcher.exe": "jaxe Launcher.exe", "jaxe-launcher.exe": "jaxe-launcher.exe"}

# What came with the older engine for RX 6000 cards, until January 2027. A runtime can still have it.
OLDER_ENGINE = ("bin/jaxe-rx6000.exe", "bin/jaxe-rx6000.ver", "bin/BUNT-RX6000.zip")
