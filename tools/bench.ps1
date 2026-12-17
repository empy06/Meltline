# Runs the M1 measurements and saves the output in bench\. Close other heavy programs first.
#   pwsh -File tools\bench.ps1 [-Only gate*]
param([string]$Out = "bench", [int]$Seconds = 60, [int]$Warmup = 40, [string]$Only = "*")
Set-Location (Split-Path $PSScriptRoot)
New-Item -ItemType Directory -Force $Out | Out-Null
$x1 = "--stress --infantry 5300 --vehicles 320 --size 2560x1440"
$x4 = "--stress --infantry 21200 --vehicles 1280 --size 2560x1440"
$runs = [ordered]@{
    "gate-a"  = $x1
    "auto-a"  = "$x1 --auto-infantry"
    "gate-b"  = $x1
    "auto-b"  = "$x1 --auto-infantry"
    "gate-c"  = $x1
    "vsync"   = "$x1 --vsync"
    "x2"      = "--stress --infantry 10600 --vehicles 640 --size 2560x1440"
    "x4"      = $x4
    "x4-auto" = "$x4 --auto-infantry"
}
$threads = [Environment]::ProcessorCount
foreach ($name in $runs.Keys | Where-Object { $_ -like $Only }) {
    "=== $name"
    $arguments = "$($runs[$name]) --bench $Seconds --warmup $Warmup --out $Out\$name.csv"
    $p = Start-Process target\release\meltline.exe -ArgumentList $arguments -PassThru -NoNewWindow -RedirectStandardOutput "$Out\$name.txt" -RedirectStandardError "$Out\$name.err"
    Start-Sleep $Warmup
    # CPU used by everything except the game, every 2 s: explains slow frames that are not ours.
    $others = @(); $busy = @()
    $clock = [Diagnostics.Stopwatch]::StartNew(); $own = $p.TotalProcessorTime.TotalSeconds
    while (-not $p.HasExited) {
        $total = (Get-Counter "\Processor(_Total)\% Processor Time" -SampleInterval 2 -ErrorAction SilentlyContinue).CounterSamples.CookedValue
        $p.Refresh()
        if ($p.HasExited) { break }
        $now = $p.TotalProcessorTime.TotalSeconds
        $others += [math]::Max(0, $total - ($now - $own) / $clock.Elapsed.TotalSeconds / $threads * 100)
        $own = $now; $clock.Restart()
        # Independent check on the GPU timestamps. Skipped with vsync: the query itself was followed by 30 to 60 ms hitches there.
        if ($name -like "vsync*") { continue }
        $busy += ((Get-Counter "\GPU Engine(pid_$($p.Id)_*)\Utilization Percentage" -ErrorAction SilentlyContinue).CounterSamples.CookedValue | Measure-Object -Maximum).Maximum
    }
    $o = $others | Measure-Object -Average -Maximum
    Add-Content "$Out\$name.txt" ("other programs' CPU use: avg {0:N0}%, peak {1:N0}%. Windows GPU engine busy: {2:N0}%" -f $o.Average, $o.Maximum, ($busy | Measure-Object -Average).Average)
    Select-String -Path "$Out\$name.txt" -NotMatch "INFO|WARN|Default mapping|^gpu render" | ForEach-Object Line
}
