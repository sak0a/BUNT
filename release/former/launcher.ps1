# Updates from a version of BUNT that had the Classic launcher need this file, and look for JAXE_LAUNCHER_READY in it.
# BUNT.exe is the launcher. It deletes this file once the update is done.
$given = @($args | Where-Object { $_ -ne "-Classic" })
& "$PSScriptRoot\BUNT.exe" @given
