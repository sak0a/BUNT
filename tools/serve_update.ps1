# Only for people who develop BUNT. BUNT never needs this to install or to update, and nobody from BUNT will ask you to run
# it. If somebody does, do not.
#
# Lets a released launcher update itself to a package on this machine, as it would to the next release on GitHub. For a
# test of an update before the version is out, on a throwaway machine with made-up saves: a runner or a virtual machine.
# Nothing is published, and no other launcher sees it.
#
#   powershell -ExecutionPolicy Bypass -File serve_update.ps1 -Package D:\test\BUNT-v2026.12.31.99.zip -Launcher D:\test\old\BUNT.exe
#
# The launcher takes updates only from github.com over HTTPS. So this answers in its place: BUNT.exe is started with
# HTTPS_PROXY, which it goes by, and gets a certificate that Windows trusts for as long as this runs. Windows asks before
# it is added and when it is taken out. Say yes both times. It is only for github.com and ends after a day. Everything
# else BUNT.exe asks for counts as offline.
#
# At a proper end the certificate and its key are gone: after -Minutes, with -StopFile or with Ctrl+C. What could not be
# taken out is named. If this is killed or its window is closed, Windows goes on trusting the certificate until it ends,
# and the key stays in the key store of this user. So run it again with -CleanUp then, which takes out both.
#
# The BUNT Classic of earlier versions goes by the proxy of Windows. Start this with -Port 8899 and without
# -Launcher, set 127.0.0.1:8899 as the proxy in Windows' settings, start "BUNT Classic.cmd", and take the proxy out again
# afterwards.
param([string]$Package, [string]$Launcher, [int]$Port = 0,
    [ValidateRange(1, 1440)][int]$Minutes = 60,
    # This ends as soon as the file is there.
    [string]$StopFile,
    # Only takes out the certificates that an earlier run left.
    [switch]$CleanUp,
    # For all users of the machine, which an administrator can do without a question. Only on a runner of GitHub itself,
    # which is thrown away afterwards. .github/workflows/update-trial.yml uses it.
    [switch]$Machine,
    # For tests of this script: writes the certificate there and trusts nothing.
    [string]$CertificateFile)
$ErrorActionPreference = 'Stop'
# A runner of one's own has the first variable too, and is no throwaway machine.
if ($Machine -and ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted')) { throw '-Machine is only for a runner of GitHub itself.' }
$subject = 'CN=BUNT update test'
$place = if ($Machine) { 'LocalMachine' } else { 'CurrentUser' }
function Open-Trusted {
    $store = New-Object Security.Cryptography.X509Certificates.X509Store 'Root', $place
    $store.Open('ReadWrite')
    $store
}
function Find-Trusted {
    $store = Open-Trusted
    try { $store.Certificates | Where-Object Subject -EQ $subject } finally { $store.Close() }
}
# Windows keeps the key of a certificate that serves as a file. Its name is written down, for when this is killed.
$note = Join-Path ([IO.Path]::GetTempPath()) 'bunt-update-test-key.txt'
function Get-KeyName($certificate) {
    $private = [Security.Cryptography.X509Certificates.RSACertificateExtensions]::GetRSAPrivateKey($certificate)
    try {
        if ($private.PSObject.Properties['CspKeyContainerInfo']) { $private.CspKeyContainerInfo.UniqueKeyContainerName }
        elseif ($private.PSObject.Properties['Key']) { $private.Key.UniqueName }
    } finally { $private.Dispose() }
}
function Find-Key {
    if (![IO.File]::Exists($note)) { return }
    $name = [IO.File]::ReadAllText($note).Trim()
    # Only a name as Windows gives them, and only in its own folders.
    if ($name -notmatch '^[0-9a-zA-Z_{}-]+$') { return }
    foreach ($folder in "$env:APPDATA\Microsoft\Crypto\Keys", "$env:APPDATA\Microsoft\Crypto\RSA") {
        if (Test-Path -LiteralPath $folder) { Get-ChildItem -LiteralPath $folder -Recurse -File -Force | Where-Object Name -EQ $name }
    }
}
# Takes out what is there, looks again and gives back what is left.
function Remove-Leftover {
    foreach ($certificate in @(Find-Trusted)) {
        $store = Open-Trusted
        try { $store.Remove($certificate); Write-Host "Took out the certificate $($certificate.Thumbprint)." } catch { Write-Host "$_" } finally { $store.Close() }
    }
    foreach ($certificate in @(Find-Trusted)) { "the certificate $($certificate.Thumbprint), which Windows still trusts" }
    foreach ($file in @(Find-Key)) {
        try { Remove-Item -LiteralPath $file.FullName -Force; Write-Host 'Took out its key.' } catch { "the key $($file.FullName)" }
    }
    if (!@(Find-Key).Count) { [IO.File]::Delete($note) }
}
if ($CleanUp) {
    $left = @(Remove-Leftover)
    if ($left.Count) { throw "Could not take out $($left -join ' and ')." }
    Write-Host 'No certificate of this test and no key is left.'
    return
}
if (!$Package) { throw 'Name the -Package.' }
$zip = Get-Item -LiteralPath $Package
if ($zip.Name -cnotmatch '^BUNT-v([0-9]+(?:\.[0-9]+){1,3})\.zip$') { throw 'The package has to be called BUNT-v<version>.zip, as in a release.' }
$number = $Matches[1]
if ($Launcher -and !(Test-Path -LiteralPath $Launcher -PathType Leaf)) { throw "There is no $Launcher" }
$hash = (Get-FileHash -LiteralPath $zip.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
$folder = "https://github.com/sak0a/BUNT/releases/download/v$number"
$asset = { param($name, $size, $sum) [ordered]@{ name = $name; size = $size; digest = "sha256:$sum"; browser_download_url = "$folder/$name" } }
$sums = [Text.Encoding]::ASCII.GetBytes("$hash  $($zip.Name)`n")
$sha = [Security.Cryptography.SHA256]::Create()
$sumsHash = -join ($sha.ComputeHash($sums) | ForEach-Object { $_.ToString('x2') })
$release = [ordered]@{
    tag_name = "v$number"; name = "BUNT $number (test on this PC)"; body = 'A test on this PC.'; draft = $false; prerelease = $false
    published_at = [DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ssZ')
    assets = @((& $asset $zip.Name $zip.Length $hash), (& $asset 'SHA256SUMS.txt' $sums.Length $sumsHash))
}
$one = [Text.Encoding]::UTF8.GetBytes((ConvertTo-Json -InputObject $release -Depth 5))
$list = [Text.Encoding]::UTF8.GetBytes((ConvertTo-Json -InputObject @($release) -Depth 6))

# A certificate for the two names, made here.
$key = [Security.Cryptography.RSA]::Create(2048)
$request = New-Object Security.Cryptography.X509Certificates.CertificateRequest $subject, $key, ([Security.Cryptography.HashAlgorithmName]::SHA256), ([Security.Cryptography.RSASignaturePadding]::Pkcs1)
$names = New-Object Security.Cryptography.X509Certificates.SubjectAlternativeNameBuilder
foreach ($name in 'github.com', 'api.github.com') { $names.AddDnsName($name) }
$request.CertificateExtensions.Add($names.Build())
$request.CertificateExtensions.Add((New-Object Security.Cryptography.X509Certificates.X509BasicConstraintsExtension $false, $false, 0, $true))
$use = New-Object Security.Cryptography.OidCollection
[void]$use.Add((New-Object Security.Cryptography.Oid '1.3.6.1.5.5.7.3.1'))
$request.CertificateExtensions.Add((New-Object Security.Cryptography.X509Certificates.X509EnhancedKeyUsageExtension $use, $true))
$made = $request.CreateSelfSigned([DateTimeOffset]::Now.AddMinutes(-5), [DateTimeOffset]::Now.AddDays(1))
# Windows serves only with a key that went through its own store.
$certificate = New-Object Security.Cryptography.X509Certificates.X509Certificate2 -ArgumentList @($made.Export('Pfx', 'x'), 'x')
$public = New-Object Security.Cryptography.X509Certificates.X509Certificate2 -ArgumentList @(, $made.Export('Cert'))
if ($CertificateFile) {
    [IO.File]::WriteAllText($CertificateFile, "-----BEGIN CERTIFICATE-----`n$([Convert]::ToBase64String($made.Export('Cert'), 'InsertLineBreaks'))`n-----END CERTIFICATE-----`n")
}

function Read-Head($stream) {
    $bytes = New-Object Collections.Generic.List[byte]
    while ($bytes.Count -lt 16384) {
        $next = $stream.ReadByte()
        if ($next -lt 0) { break }
        $bytes.Add($next)
        $n = $bytes.Count
        if ($n -ge 4 -and $bytes[$n - 1] -eq 10 -and $bytes[$n - 2] -eq 13 -and $bytes[$n - 3] -eq 10) { break }
    }
    [Text.Encoding]::ASCII.GetString($bytes.ToArray())
}
function Write-Answer($stream, [string]$status, [string]$type, [byte[]]$body, [string]$file) {
    $length = if ($file) { (Get-Item -LiteralPath $file).Length } else { $body.Length }
    $head = [Text.Encoding]::ASCII.GetBytes("HTTP/1.1 $status`r`nContent-Type: $type`r`nContent-Length: $length`r`nConnection: close`r`n`r`n")
    $stream.Write($head, 0, $head.Length)
    if ($file) {
        $from = [IO.File]::OpenRead($file)
        try { $from.CopyTo($stream) } finally { $from.Dispose() }
    } elseif ($body.Length) { $stream.Write($body, 0, $body.Length) }
    $stream.Flush()
}
function Send-Release($client) {
    $client.ReceiveTimeout = $client.SendTimeout = 60000
    $stream = $client.GetStream()
    $first = (Read-Head $stream) -split "`r`n" | Select-Object -First 1
    if ($first -notmatch '^CONNECT (github\.com|api\.github\.com):443 ') {
        Write-Host "not here: $first"
        return Write-Answer $stream '403 Forbidden' 'text/plain' @()
    }
    $server = $Matches[1]
    $yes = [Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 Connection established`r`n`r`n")
    $stream.Write($yes, 0, $yes.Length)
    $secure = New-Object Net.Security.SslStream $stream, $false
    try {
        $secure.AuthenticateAsServer($certificate, $false, [Security.Authentication.SslProtocols]::Tls12, $false)
        $first = (Read-Head $secure) -split "`r`n" | Select-Object -First 1
        Write-Host "${server}: $first"
        $path = ($first -split ' ')[1]
        switch -Regex -CaseSensitive ("$server$path") {
            '^api\.github\.com/repos/sak0a/BUNT/releases/latest$' { return Write-Answer $secure '200 OK' 'application/json' $one }
            '^api\.github\.com/repos/sak0a/BUNT/releases\?.*page=1$' { return Write-Answer $secure '200 OK' 'application/json' $list }
            "^$([regex]::Escape("$($folder.Substring(8))/$($zip.Name)"))$" { return Write-Answer $secure '200 OK' 'application/zip' @() $zip.FullName }
            "^$([regex]::Escape("$($folder.Substring(8))/SHA256SUMS.txt"))$" { return Write-Answer $secure '200 OK' 'text/plain' $sums }
        }
        Write-Answer $secure '404 Not Found' 'text/plain' @()
    } finally { $secure.Dispose() }
}

$listener = New-Object Net.Sockets.TcpListener ([Net.IPAddress]::Loopback), $Port
$isTrusted = $isKeySeen = $false
$left = @()
try {
    if (!$CertificateFile) {
        $before = @(Remove-Leftover)
        if ($before.Count) { throw "An earlier run left $($before -join ' and '). Take that out first, with -CleanUp." }
        $keyName = Get-KeyName $certificate
        if ($keyName) { [IO.File]::WriteAllText($note, $keyName) }
        $isKeySeen = [bool]@(Find-Key).Count
        $isTrusted = $true
        $store = Open-Trusted
        try { $store.Add($public) } finally { $store.Close() }
        Write-Host "Windows trusts the certificate $($public.Thumbprint) now. If this does not end properly, take it out with -CleanUp$(if ($Machine) { ' -Machine' }), or with"
        Write-Host "  certutil $(if (!$Machine) { '-user ' })-delstore Root $($public.Thumbprint)"
    }
    $listener.Start()
    $address = "http://127.0.0.1:$($listener.LocalEndpoint.Port)"
    Write-Host "BUNT $number is offered at $address for $Minutes minutes. Ctrl+C ends it."
    if ($Launcher) {
        $info = New-Object Diagnostics.ProcessStartInfo (Get-Item -LiteralPath $Launcher).FullName
        $info.UseShellExecute = $false
        $info.WorkingDirectory = Split-Path (Get-Item -LiteralPath $Launcher).FullName
        $info.EnvironmentVariables['HTTPS_PROXY'] = $address
        [void][Diagnostics.Process]::Start($info)
    }
    $clock = [Diagnostics.Stopwatch]::StartNew()
    :serve while ($true) {
        # Not AcceptTcpClient, which would hold up Ctrl+C.
        while (!$listener.Pending()) {
            if ($clock.Elapsed.TotalMinutes -ge $Minutes -or ($StopFile -and [IO.File]::Exists($StopFile))) { break serve }
            Start-Sleep -Milliseconds 50
        }
        $client = $listener.AcceptTcpClient()
        try { Send-Release $client } catch { Write-Host "ended early: $($_.Exception.GetBaseException().Message)" } finally { $client.Dispose() }
    }
} finally {
    $listener.Stop()
    # Windows deletes the key with the first one.
    foreach ($part in $certificate, $public, $made, $key) { $part.Dispose() }
    if ($isTrusted) {
        $left = @(Remove-Leftover)
        if ($left.Count) { Write-Host "Ended, but not cleaned up. Still there: $($left -join ' and '). Run this again with -CleanUp$(if ($Machine) { ' -Machine' })." }
        elseif ($isKeySeen) { Write-Host 'Ended. The certificate and its key are gone.' }
        else { Write-Host "Ended. The certificate is gone. Its key was never seen where Windows keeps keys, $env:APPDATA\Microsoft\Crypto, so nobody looked whether it is gone." }
    } else { Write-Host 'Ended. Windows trusted nothing.' }
}
if ($left.Count) { exit 1 }
