# Engine features that wait for a matched Windows A/B: what the game's process gets by default, and what turns each on.
param([string]$Launcher = "$PSScriptRoot\..\release\jaxe.ps1")
$ErrorActionPreference = 'Stop'
$errors = $null
$ast = [Management.Automation.Language.Parser]::ParseFile((Resolve-Path $Launcher).Path, [ref]$null, [ref]$errors)
if ($errors) { throw $errors[0] }

# Get-Launch with everything it calls and reads. Never run the launcher itself.
$functions = @{}
foreach ($node in $ast.FindAll({ param($n) $n -is [Management.Automation.Language.FunctionDefinitionAst] }, $true)) { $functions[$node.Name] = $node }
$wanted = [Collections.Generic.Queue[string]]::new([string[]]@('Get-LevelPick','Test-OwnRow','Get-LevelText','Get-Launch', 'Initialize-ProfileHardware', 'Update-ProfileAdapter'))
$loaded = @{}
while ($wanted.Count) {
    $name = $wanted.Dequeue()
    if ($loaded[$name] -or !$functions[$name]) { continue }
    $loaded[$name] = $true
    . ([scriptblock]::Create($functions[$name].Extent.Text.Replace('[System.Windows.Forms.Screen]::PrimaryScreen.Bounds', '$script:screen')))
    foreach ($call in $functions[$name].FindAll({ param($n) $n -is [Management.Automation.Language.CommandAst] }, $true)) {
        if ($call.GetCommandName()) { $wanted.Enqueue($call.GetCommandName()) }
    }
}
foreach ($node in $ast.FindAll({ param($n) $n -is [Management.Automation.Language.AssignmentStatementAst] }, $true)) {
    if ($node.Left.Extent.Text -match '^\$(Defaults|Linked\w+|GameKeys|HighGame|LowGame|Quality\w+|SeriesProfiles)$') {
        . ([scriptblock]::Create($node.Extent.Text))
    }
}
# What the launcher keeps of its own environment when it opens, before and after it hands over to BUNT.exe.
$opening = $ast.EndBlock.Statements | Where-Object { $_ -is [Management.Automation.Language.IfStatementAst] -and $_.Extent.Text -match 'Open-NextLauncher' }
$keep = @($ast.EndBlock.Statements | Where-Object {
    $_ -isnot [Management.Automation.Language.FunctionDefinitionAst] -and $_.Extent.Text -match '\$HeldSwitches\b|\$OwnSwitches\[' })
$before = [scriptblock]::Create(@($keep | Where-Object { $_.Extent.EndOffset -le $opening.Extent.StartOffset } | ForEach-Object { $_.Extent.Text }) -join "`n")
$keep = [scriptblock]::Create(@($keep | ForEach-Object { $_.Extent.Text }) -join "`n")
$OwnSwitches = @{}
function Set-OwnEnvironment($pairs, $from) {
    $script:startupEvent = $env:JAXE_LAUNCHER_READY = $from
    foreach ($k in $pairs.Keys) { [Environment]::SetEnvironmentVariable($k, $pairs[$k]) }
    $script:OwnSwitches = @{}
    . $keep
    Clear-Switches  # as Play does
}
$screen = @{ Width = 2560; Height = 1440 }
function Test-WindowsHdr { $false }
function T($key) { $key }
function TL($key, $text) { $text }
function Test-Rx6000Package($hw, $s) { $s.Engine -eq 'RX 6000 build' }
function Test-OldEngine($hw, $s) { $s.Engine -eq 'RX 6000 build' }
function Test-FlareEngine { $true }

# The statement of Start-Game that hands the launch to the child process, and a child that says what it got.
$apply = $functions['Start-Game'].Find({ param($n)
    $n -is [Management.Automation.Language.ForEachStatementAst] -and $n.Body.Extent.Text -match 'Set-Item "env:\$k"' }, $true)
if (!$apply) { throw 'Start-Game no longer passes the launch by environment variables' }
$apply = [scriptblock]::Create($apply.Extent.Text)
$shell = (Get-Process -Id $PID).Path
function Get-ChildSwitches($l) {
    & $apply
    $switches = @{}
    $say = 'foreach ($i in Get-ChildItem Env:JAXE_*) { $i.Name + [char]61 + $i.Value }'
    foreach ($line in & $shell -NoProfile -Command $say) { $k, $v = $line -split '=', 2; $switches[$k] = $v }
    Clear-Switches
    $switches
}
function Clear-Switches { Get-ChildItem Env:JAXE_* | ForEach-Object { Remove-Item "Env:$($_.Name)" } }

# The names the engine knows. It reads an empty list as all of them and an unknown name as none.
$parser = [IO.File]::ReadAllText((Resolve-Path "$PSScriptRoot\..\crates\jaxe-shader\src\emit\rdna4.rs").Path)
$trials = @([regex]::Matches($parser, '(?m)^\s+"([a-z]+)" => [A-Z]+,') | ForEach-Object { $_.Groups[1].Value })
if ($trials.Count -ne 9) { throw "Expected nine RDNA 4 trials, found $($trials -join ',')" }
$list = 'tiles,probe,limit,mips,prebuild'
# Off on every card.
$off = 'JAXE_NATIVE_RENDER','JAXE_MIP_TILES','JAXE_VRR_HZ','JAXE_DYNAMIC_ASYNC','JAXE_BC7_DISK',
    'JAXE_PREPARE_AHEAD','JAXE_TRANSLATE_DEMAND','JAXE_TRANSFER_LANES','JAXE_COPY_SHARED_BUDGET','JAXE_MIP_SAMPLE_SHADER','JAXE_SPARSE_UNMAP_BATCH',
    'JAXE_RELAY_COPY_QUEUE','JAXE_WORLD_LIGHTING','JAXE_UPSCALER_BIAS',
    'JAXE_BATCH_SIGNALS','JAXE_FED_HEAP_HIGH','JAXE_GROUP_BARRIER_LISTS','JAXE_RECENT_PIPELINES','JAXE_SMEM_VEC','JAXE_RETAIN_GEOMETRY'

$script:checks = 0
function Assert-Switch($what, $got, $key, $want) {
    $script:checks++
    if ($got.Contains($key) -ne ($null -ne $want) -or ($null -ne $want -and [string]$got[$key] -cne $want)) {
        throw "${what}: $key is '$($got[$key])', expected '$want'"
    }
}
$cards = @(
    @{ Gpu='AMD Radeon RX 9070 XT'; Gen='RDNA4'; IsAMD=$true; VramGB=16 }
    # What Windows can call an RX 9070 XT: nothing at all, its fallback driver, and a name without the model.
    @{ Gpu=''; Gen='Other'; IsAMD=$false; VramGB=0 }
    @{ Gpu='Microsoft Basic Display Adapter'; Gen='Other'; IsAMD=$false; VramGB=0 }
    @{ Gpu='AMD Radeon Graphics'; Gen='Other'; IsAMD=$true; VramGB=16 }
    @{ Gpu='AMD Radeon RX 9060 XT'; Gen='RDNA4'; IsAMD=$true; VramGB=8 }
    @{ Gpu='AMD Radeon RX 7900 XTX'; Gen='RDNA3'; IsAMD=$true; VramGB=24 }
    @{ Gpu='AMD Radeon RX 7600'; Gen='RDNA3'; IsAMD=$true; VramGB=8 }
    @{ Gpu='AMD Radeon RX 6700 XT'; Gen='RDNA2'; IsAMD=$true; VramGB=12 }
    @{ Gpu='AMD Radeon RX 5700 XT'; Gen='RDNA1'; IsAMD=$true; VramGB=8 }
    @{ Gpu='NVIDIA GeForce RTX 4080'; Gen='Other'; IsAMD=$false; VramGB=16 }
    @{ Gpu='NVIDIA GeForce RTX 3060'; Gen='Other'; IsAMD=$false; VramGB=12 }
    @{ Gpu='Intel(R) Arc(TM) A770 Graphics'; Gen='Other'; IsAMD=$false; VramGB=16 }
)
# Render targets share memory on every Radeon, and elsewhere below 16 GB.
foreach ($card in $cards) { $card.Shares = $(if ($card.Gpu -in 'NVIDIA GeForce RTX 4080','Intel(R) Arc(TM) A770 Graphics') { '0' } else { '1' }) }
$saved = @{}
Get-ChildItem Env:JAXE_* | ForEach-Object { $saved[$_.Name] = $_.Value }
$Root = Join-Path ([IO.Path]::GetTempPath()) ('jaxe-holds-' + [guid]::NewGuid().ToString('N'))
$Bin = Join-Path $Root 'bin'
[void][IO.Directory]::CreateDirectory($Bin)
try {
    Clear-Switches
    foreach ($card in $cards) {
        $hw = $card + @{ RamGB=32; Threads=16; DriverVersion='1' }
        # Recommended in the last session for exactly this launch.
        $Defaults.Upscaler = 'FSR'; $Defaults.Extra = 'JAXE_ADAPTIVE_FSR=1'
        $asked = (Get-Launch $hw $Defaults).Env
        if (!$asked.JAXE_FSR_LEARN_PROFILE) { throw "$($card.Gpu): adaptive FSR cannot be turned on" }
        [IO.File]::WriteAllLines((Join-Path $Root 'fsr-recommendation.txt'),
            [string[]]@('Recommended FSR scale 0.62 (current 0.67, target 60 FPS)', $asked.JAXE_FSR_LEARN_PROFILE))
        Assert-Switch "$($card.Gpu), adaptive" (Get-Launch $hw $Defaults).Env 'JAXE_UPSCALER_SCALE' '0.62'

        # Nothing set: a normal start and the benchmark.
        $Defaults.Extra = ''
        $bench = [ordered]@{ _Bench = '1' }; foreach ($k in $Defaults.Keys) { $bench[$k] = $Defaults[$k] }
        $play = Get-ChildSwitches (Get-Launch $hw $Defaults)
        $lap = Get-ChildSwitches (Get-Launch $hw $bench)
        foreach ($got in $play, $lap) {
            Assert-Switch $card.Gpu $got 'JAXE_ALIAS_SHARE' $card.Shares
            foreach ($k in $off) { Assert-Switch $card.Gpu $got $k '0' }
            Assert-Switch $card.Gpu $got 'JAXE_FOG_DEFAULT' 'title'
            Assert-Switch $card.Gpu $got 'JAXE_ROAD_GRADIENTS' 'auto'
            # The engine goes by the card itself, and without this list turns on every trial on an RX 9000. No other
            # card reads it.
            Assert-Switch $card.Gpu $got 'JAXE_RDNA4' $list
            foreach ($k in 'JAXE_UPSCALER_SCALE','JAXE_FSR_LEARN_PROFILE','JAXE_FSR_TARGET_FPS') { Assert-Switch $card.Gpu $got $k $null }
            # The engine turns these on by itself, and no pick of the player's has.
            foreach ($k in 'JAXE_FAST_SIM','JAXE_PIECES_DIRECT') { Assert-Switch $card.Gpu $got $k '0' }
            # A default next to them stays.
            Assert-Switch $card.Gpu $got 'JAXE_SUBMIT_AHEAD' '1'
            Assert-Switch $card.Gpu $got 'JAXE_PIECES_QUEUE' $null
        }

        # Either side of a benchmark, through Advanced (JAXE_BENCH_SET sets Extra).
        foreach ($pair in @('JAXE_VRR_HZ=auto','JAXE_VRR_HZ=144','JAXE_VRR_HZ=0','JAXE_ALIAS_SHARE=1','JAXE_ALIAS_SHARE=0','JAXE_NATIVE_RENDER=workers-callbacks','JAXE_NATIVE_RENDER=0',
                'JAXE_MIP_TILES=1','JAXE_MIP_TILES=0','JAXE_DYNAMIC_ASYNC=1','JAXE_DYNAMIC_ASYNC=0','JAXE_BC7_DISK=1','JAXE_BC7_DISK=0','JAXE_FOG_DEFAULT=75','JAXE_FOG_DEFAULT=100','JAXE_FOG_DEFAULT=card','JAXE_FOG_DEFAULT=title','JAXE_RDNA4=all','JAXE_RDNA4=0','JAXE_RDNA4=dispatch,mesh,place,dxc',
                'JAXE_PREPARE_AHEAD=1','JAXE_TRANSLATE_DEMAND=auto','JAXE_TRANSFER_LANES=1','JAXE_COPY_SHARED_BUDGET=1','JAXE_MIP_SAMPLE_SHADER=auto','JAXE_MIP_SAMPLE_SHADER=df939974040ca239','JAXE_SPARSE_UNMAP_BATCH=16',
                'JAXE_RELAY_COPY_QUEUE=1','JAXE_WORLD_LIGHTING=1','JAXE_UPSCALER_BIAS=1','JAXE_ROAD_GRADIENTS=0','JAXE_ROAD_GRADIENTS=protected',
                'JAXE_BATCH_SIGNALS=1','JAXE_FED_HEAP_HIGH=1','JAXE_GROUP_BARRIER_LISTS=1','JAXE_RECENT_PIPELINES=1','JAXE_SMEM_VEC=1','JAXE_RETAIN_GEOMETRY=1')) {
            $k, $v = $pair -split '=', 2
            $bench.Extra = $Defaults.Extra = $pair
            Assert-Switch "$($card.Gpu), $pair" (Get-Launch $hw $Defaults).Env $k $v
            Assert-Switch "$($card.Gpu), $pair, benchmark" (Get-Launch $hw $bench).Env $k $v
            $Defaults.Extra = ''
            Set-OwnEnvironment @{ $k = $v }
            Assert-Switch "$($card.Gpu), environment $pair" (Get-Launch $hw $Defaults).Env $k $v
        }
        # The road follows the sharper textures, wherever they come from, unless it was picked itself.
        foreach ($case in @('1', '', 'protected'), @('1', 'JAXE_UPSCALER_BIAS=0', 'auto'), @('1', 'JAXE_UPSCALER_BIAS= ', 'protected'),
                @('0', 'JAXE_UPSCALER_BIAS=1', 'protected'), @('0', 'JAXE_UPSCALER_BIAS=1;JAXE_ROAD_GRADIENTS=auto', 'auto')) {
            Set-OwnEnvironment @{ JAXE_UPSCALER_BIAS = $case[0] }
            $Defaults.Extra = $case[1]
            Assert-Switch "$($card.Gpu), sharper by $($case -join '/')" (Get-Launch $hw $Defaults).Env 'JAXE_ROAD_GRADIENTS' $case[2]
        }
        $Defaults.Extra = ''
        Set-OwnEnvironment @{ JAXE_ADAPTIVE_FSR = '1' }
        Assert-Switch "$($card.Gpu), adaptive by environment" (Get-Launch $hw $Defaults).Env 'JAXE_UPSCALER_SCALE' '0.62'
        # A name without a value is no choice against it, a zero is.
        foreach ($pair in @('JAXE_ADAPTIVE_FSR=', '0.62'), @('JAXE_ADAPTIVE_FSR= ', '0.62'), @('JAXE_ADAPTIVE_FSR=0', $null)) {
            $Defaults.Extra = $pair[0]
            Assert-Switch "$($card.Gpu), environment and '$($pair[0])'" (Get-Launch $hw $Defaults).Env 'JAXE_UPSCALER_SCALE' $pair[1]
        }
        $Defaults.Extra = ''
        # Another launcher that opened this one passed on the switches of its last game.
        Set-OwnEnvironment @{ JAXE_NATIVE_RENDER = '1' } 'Local\ready'
        Assert-Switch "$($card.Gpu), passed on" (Get-Launch $hw $Defaults).Env 'JAXE_NATIVE_RENDER' '0'
        Set-OwnEnvironment @{}
        # A name without a value would turn every trial on.
        $Defaults.Extra = 'JAXE_RDNA4=;JAXE_NATIVE_RENDER= ;JAXE_MIP_TILES=;JAXE_VRR_HZ=;JAXE_ALIAS_SHARE=;JAXE_DYNAMIC_ASYNC=;JAXE_BC7_DISK= ;JAXE_FOG_DEFAULT= ;' +
            'JAXE_PREPARE_AHEAD=;JAXE_TRANSLATE_DEMAND= ;JAXE_TRANSFER_LANES=;JAXE_COPY_SHARED_BUDGET=;JAXE_MIP_SAMPLE_SHADER=;JAXE_SPARSE_UNMAP_BATCH= ;' +
            'JAXE_RELAY_COPY_QUEUE=;JAXE_WORLD_LIGHTING= ;JAXE_UPSCALER_BIAS=;JAXE_ROAD_GRADIENTS= ;' +
            'JAXE_BATCH_SIGNALS=;JAXE_FED_HEAP_HIGH= ;JAXE_GROUP_BARRIER_LISTS=;JAXE_RECENT_PIPELINES=;JAXE_SMEM_VEC= ;JAXE_RETAIN_GEOMETRY=;JAXE_FAST_SIM=;JAXE_PIECES_DIRECT= '
        $blank = Get-ChildSwitches (Get-Launch $hw $Defaults)
        Assert-Switch "$($card.Gpu), blank" $blank 'JAXE_RDNA4' $list
        Assert-Switch "$($card.Gpu), blank" $blank 'JAXE_ALIAS_SHARE' $card.Shares
        foreach ($k in $off) { Assert-Switch "$($card.Gpu), blank" $blank $k '0' }
        Assert-Switch "$($card.Gpu), blank" $blank 'JAXE_FOG_DEFAULT' 'title'
        Assert-Switch "$($card.Gpu), blank" $blank 'JAXE_ROAD_GRADIENTS' 'auto'
        foreach ($k in 'JAXE_FAST_SIM','JAXE_PIECES_DIRECT') { Assert-Switch "$($card.Gpu), blank" $blank $k '0' }
        $Defaults.Extra = ''
    }
    foreach ($name in $list -split ',') { if ($trials -cnotcontains $name) { throw "The engine has no RDNA 4 trial '$name'" } }
    if (@($trials | Where-Object { ($list -split ',') -cnotcontains $_ }) -join ',' -cne 'dispatch,mesh,place,dxc') { throw 'Wrong RDNA 4 trials held' }

    # Classic can take a card of 16 GB for one of 4, the most a 32-bit reading of Windows says. What the launcher knows of
    # the card itself decides about shared memory where the card is no Radeon or the engine the older one: classic GB,
    # corrected GB (0 when the engine was not asked yet, or runs on a chip without memory of its own), the engine that
    # runs, what is sent. The newest engine shares on every Radeon. The reset after a load is off below
    # 12 GB, and with Radeon lighting objects are uploaded directly from 16 GB on.
    function Test-RadeonLightingFiles { $true }
    foreach ($case in @(4,16,'Newest','0'),@(4,12,'Newest','1'),@(4,0,'Newest','1'),@(16,0,'Newest','1'),@(16,8,'Newest','1'),@(24,24,'Newest','0'),
            @(4,16,'RX 6000 build','0'),@(4,0,'RX 6000 build',$null),@(16,0,'RX 6000 build',$null),@(16,8,'RX 6000 build',$null)) {
        foreach ($gpu in @('AMD Radeon RX 9070 XT','RDNA4',$true),@('AMD Radeon RX 6800','RDNA2',$true),@('NVIDIA GeForce RTX 4080','Other',$false)) {
            $card = @{ Gpu=$gpu[0]; Gen=$gpu[1]; IsAMD=$gpu[2]; RamGB=32; Threads=16 }
            $script:classicHardware = $card + @{ VramGB=$case[0]; ClassicVramGB=$(if ($case[0] -eq 4) { 4 }) }
            $script:updatedHardware = $card + @{ VramGB=$case[1] }
            $Defaults.Engine = $case[2]
            $radeon = $gpu[2] -and $case[2] -eq 'Newest'
            Assert-Switch "$($gpu[0]), Classic $($case[0]) GB, corrected $($case[1]) GB, $($case[2])" (Get-Launch $script:classicHardware $Defaults).Env 'JAXE_ALIAS_SHARE' $(if ($radeon) { '1' } else { $case[3] })
            # The Updated rules have the corrected one alone.
            $wants = if ($radeon) { '1' } elseif ($case[1] -ge 16) { '0' } elseif ($case[2] -eq 'Newest') { '1' }
            Assert-Switch "$($gpu[0]), Updated $($case[1]) GB, $($case[2])" (Get-Launch $script:updatedHardware $Defaults).Env 'JAXE_ALIAS_SHARE' $wants
            $gb = $case[1]
            foreach ($seen in $script:classicHardware, $script:updatedHardware) {
                $what = "$($gpu[0]), $($seen.VramGB) GB seen, $gb GB there, $($case[2])"
                Assert-Switch $what (Get-Launch $seen $Defaults).Env 'JAXE_LOAD_RESET' $(if ($gb -lt 12) { '0' })
                if ($gpu[1] -ne 'RDNA4' -or $case[2] -ne 'Newest') { continue }
                $Defaults.Extra = 'JAXE_RADEON_LIGHTING=1'
                $lit = (Get-Launch $seen $Defaults).Env
                $Defaults.Extra = ''
                Assert-Switch "$what, Radeon lighting" $lit 'JAXE_RADEON_LIGHTING' '1'
                Assert-Switch "$what, Radeon lighting" $lit 'JAXE_OBJECT_DIRECT' $(if ($gb -ge 16) { '1' })
            }
        }
    }
    $Defaults.Engine = 'Auto'
    # From Windows' reading and the engine's to the launch: Windows' GB, or 0 for its 4 GB, and the kind of chip.
    $s = @{ ProfileRules='Classic' }
    foreach ($case in @(24,'uma','1','0'),@(24,$null,'1',$null),@(24,'discrete','1',$null),@(0,'uma','1','0'),@(0,$null,'1','0'),@(0,'discrete','1',$null)) {
        $hw = [pscustomobject]@{ Gpu='AMD Radeon RX 7900 XTX'; Gen='RDNA3'; IsAMD=$true; DriverVersion=''; VideoControllers=@()
            VramGB=$case[0]; ClassicVramGB=$(if (!$case[0]) { 4 }); RamGB=32; Threads=16 }
        Initialize-ProfileHardware
        $probe = @{ Gpu=$(if ($case[1] -eq 'uma') { 'AMD Radeon 780M Graphics' } else { $hw.Gpu }); Kind=$case[1]; State='shared'; DedicatedMB=512; Pci='1002:15BF' }
        if ($case[1] -eq 'discrete') { $probe.State = 'full'; $probe.DedicatedMB = 24560 }
        if ($case[1]) { [void](Update-ProfileAdapter $script:updatedHardware $probe) }
        $what = "Windows' $($case[0]) GB, then $(if ($case[1]) { $case[1] } else { 'nothing' }) from the engine"
        $sent = (Get-Launch $script:classicHardware $Defaults).Env
        Assert-Switch $what $sent 'JAXE_ALIAS_SHARE' $case[2]
        Assert-Switch $what $sent 'JAXE_LOAD_RESET' $case[3]
    }
    $script:updatedHardware = $script:classicHardware = $null

    # Another card described by Classic: the engine reads the real adapter, so its hold must be sent.
    $script:classicHardware = @{ Gpu='AMD Radeon RX 6700 XT'; Gen='RDNA2'; IsAMD=$true; VramGB=12; RamGB=32; Threads=16 }
    $script:updatedHardware = @{ Gpu='AMD Radeon RX 9070 XT'; Gen='RDNA4'; IsAMD=$true; VramGB=16; RamGB=32; Threads=16 }
    Assert-Switch 'Classic beside an RX 9070 XT' (Get-Launch $script:classicHardware $Defaults).Env 'JAXE_RDNA4' $list
    # And where Windows names the processor's graphics, its maker decides: a GeForce beside a Ryzen's Radeon, and the other way.
    $chip = @{ Gpu='AMD Radeon(TM) Graphics'; Gen='Other'; IsAMD=$true; VramGB=0; RamGB=32; Threads=16 }
    $other = @{ Gpu='Intel(R) UHD Graphics 770'; Gen='Other'; IsAMD=$false; VramGB=0; RamGB=32; Threads=16 }
    $force = @{ Gpu='NVIDIA GeForce RTX 4080'; Gen='Other'; IsAMD=$false; VramGB=16; RamGB=32; Threads=16 }
    foreach ($case in @($chip, $force, '0'), @($other, $script:updatedHardware, '1')) {
        $script:classicHardware, $script:updatedHardware, $wants = $case
        Assert-Switch "$($case[1].Gpu) beside $($case[0].Gpu)" (Get-Launch $script:classicHardware $Defaults).Env 'JAXE_ALIAS_SHARE' $wants
    }
    $script:updatedHardware = $script:classicHardware = $null

    # BUNT.exe takes over the environment of this script. The player's choices reach it, the switches of a game do not.
    $choices = @{ JAXE_ADAPTIVE_FSR='1'; JAXE_ALIAS_SHARE='0'; JAXE_BC7_DISK='1'; JAXE_DYNAMIC_ASYNC='1'; JAXE_FOG_DEFAULT='75'; JAXE_MIP_TILES='1'; JAXE_NATIVE_RENDER='1'; JAXE_RDNA4='all'; JAXE_VRR_HZ='144'
        JAXE_PREPARE_AHEAD='1'; JAXE_TRANSLATE_DEMAND='1'; JAXE_TRANSFER_LANES='1'; JAXE_COPY_SHARED_BUDGET='1'; JAXE_MIP_SAMPLE_SHADER='auto'; JAXE_SPARSE_UNMAP_BATCH='16'
        JAXE_RELAY_COPY_QUEUE='1'; JAXE_WORLD_LIGHTING='1'; JAXE_UPSCALER_BIAS='1'; JAXE_ROAD_GRADIENTS='protected'
        JAXE_BATCH_SIGNALS='1'; JAXE_FED_HEAP_HIGH='1'; JAXE_GROUP_BARRIER_LISTS='1'; JAXE_RECENT_PIPELINES='1'; JAXE_SMEM_VEC='1'; JAXE_RETAIN_GEOMETRY='1' }
    foreach ($from in $null, 'Local\ready') {
        foreach ($k in $choices.Keys) { [Environment]::SetEnvironmentVariable($k, $choices[$k]) }
        $env:JAXE_LAUNCHER_READY = $from
        . $before
        $passed = @{}
        foreach ($k in $choices.Keys) { if (Test-Path "Env:$k") { $passed[$k] = [Environment]::GetEnvironmentVariable($k) } }
        foreach ($k in $choices.Keys) { Assert-Switch "BUNT.exe, $(if ($from) { 'after an update' } else { 'opened by the player' })" $passed $k $(if (!$from) { $choices[$k] }) }
        Clear-Switches
    }

    # The separate RX 6000 engine knows none of these.
    $Defaults.Engine = 'RX 6000 build'
    $old = (Get-Launch (@{ Gpu='AMD Radeon RX 6700 XT'; Gen='RDNA2'; IsAMD=$true; VramGB=12; RamGB=32; Threads=16 }) $Defaults).Env
    foreach ($k in @('JAXE_ALIAS_SHARE','JAXE_RDNA4','JAXE_FOG_DEFAULT','JAXE_ROAD_GRADIENTS') + $off) { Assert-Switch 'RX 6000 engine' $old $k $null }
    "Launch holds passed: $script:checks values on $($cards.Count) cards"
} finally {
    Clear-Switches
    foreach ($k in $saved.Keys) { [Environment]::SetEnvironmentVariable($k, $saved[$k]) }
    [IO.Directory]::Delete($Root, $true)
}
