# Throwaway runner: SFU + bridge + two browser-engine clients, all on 127.0.0.1.
#   powershell -File run-probe.ps1 -Engine webview2|chrome|edge [-Secs 40] [-SubDelay 3] [-FakeUi 1] [-Permission log|allow]
param(
  [ValidateSet('webview2', 'chrome', 'edge')][string]$Engine = 'webview2',
  [int]$Secs = 40,
  [int]$SubDelay = 3,
  [int]$FakeUi = 1,
  [int]$Loopback = 1,
  [int]$Release = 0,
  [int]$RcvBuf = 0,
  [int]$RecvThread = 0,
  [string]$Permission = 'log',
  [string]$Tag = ''
)
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
$spike = Split-Path $here
$label = if ($Tag) { "$Engine-$Tag" } else { $Engine }
$out = Join-Path $here "out\$label"
Remove-Item -Recurse -Force $out -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $out | Out-Null

$flags = @('--use-fake-device-for-media-stream', '--autoplay-policy=no-user-gesture-required')
if ($FakeUi) { $flags += '--use-fake-ui-for-media-stream' }
# Chromium does not gather 127.0.0.1 candidates by default, and its LAN-bound sockets cannot reach an
# SFU bound to 127.0.0.1 (baseline run: no datagram arrived, ICE failed after 15 s). Loopback-only test
# artifact; a real server address does not need it.
if ($Loopback) { $flags += '--allow-loopback-in-peer-connection' }

$sfuExe = Join-Path $spike $(if ($Release) { 'target\release\sfu-spike.exe' } else { 'target\debug\sfu-spike.exe' })
$sfu = Start-Process -FilePath $sfuExe -ArgumentList @('server', '--ip', '127.0.0.1', '--secs', ($Secs + $SubDelay + 15), '--rcvbuf', $RcvBuf, $(if ($RecvThread) { '--recv-thread' } else { '--no-recv-thread' })) `
  -RedirectStandardOutput "$out\sfu.log" -RedirectStandardError "$out\sfu.err" -PassThru -WindowStyle Hidden
$bridge = Start-Process -FilePath node -ArgumentList @("`"$here\bridge.cjs`"", '--port', '8091', '--out', "`"$out`"") `
  -RedirectStandardOutput "$out\bridge.out" -RedirectStandardError "$out\bridge.err" -PassThru -WindowStyle Hidden
Start-Sleep -Milliseconds 1500
# Listening sockets of the SFU and the bridge (must be 127.0.0.1 only).
Get-NetUDPEndpoint -OwningProcess $sfu.Id -ErrorAction SilentlyContinue | Select-Object LocalAddress, LocalPort | Out-File "$out\sockets.txt"
Get-NetTCPConnection -State Listen -OwningProcess $sfu.Id, $bridge.Id -ErrorAction SilentlyContinue | Select-Object LocalAddress, LocalPort, OwningProcess | Out-File -Append "$out\sockets.txt"

$base = 'http://127.0.0.1:8091'  # 8080 is taken by another local program on this PC
$pubUrl = "$base/publisher.html?engine=$label&name=p1&secs=$($Secs + $SubDelay)"
$subUrl = "$base/subscriber.html?engine=$label&name=s1&secs=$Secs"
$procs = @()
if ($Engine -eq 'webview2') {
  $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = ($flags -join ' ')
  $host2 = Join-Path $here 'wv2-host\target\debug\wv2-host.exe'
  # Two host processes, like two app instances (own user-data folders so each gets its own browser process).
  $procs += Start-Process -FilePath $host2 -ArgumentList @('--data', "`"$out\wv2-data-p`"", '--secs', ($Secs + $SubDelay + 8), '--permission', $Permission, $pubUrl) `
    -RedirectStandardOutput "$out\host-p.log" -RedirectStandardError "$out\host-p.err" -PassThru
  Start-Sleep -Seconds $SubDelay
  $procs += Start-Process -FilePath $host2 -ArgumentList @('--data', "`"$out\wv2-data-s`"", '--secs', ($Secs + 8), '--permission', $Permission, $subUrl) `
    -RedirectStandardOutput "$out\host-s.log" -RedirectStandardError "$out\host-s.err" -PassThru
  Remove-Item Env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
} else {
  $exe = if ($Engine -eq 'chrome') { 'C:\Program Files\Google\Chrome\Application\chrome.exe' } else { 'C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe' }
  $common = @('--headless=new', '--no-first-run', '--no-default-browser-check', '--disable-extensions') + $flags
  $procs += Start-Process -FilePath $exe -ArgumentList ($common + @("--user-data-dir=`"$out\ud-p`"", $pubUrl)) -PassThru
  Start-Sleep -Seconds $SubDelay
  $procs += Start-Process -FilePath $exe -ArgumentList ($common + @("--user-data-dir=`"$out\ud-s`"", $subUrl)) -PassThru
}
Start-Sleep -Seconds ($Secs + 6)
foreach ($p in $procs) { try { Stop-Process -Id $p.Id -Force -ErrorAction Stop } catch {} }
if ($Engine -ne 'webview2') {
  # headless children keep the user-data-dir path on their command line
  Get-CimInstance Win32_Process | Where-Object { $_.CommandLine -like "*$out\ud-*" } | ForEach-Object { try { Stop-Process -Id $_.ProcessId -Force -ErrorAction Stop } catch {} }
}
Start-Sleep -Seconds 2
foreach ($p in @($bridge, $sfu)) { try { Stop-Process -Id $p.Id -Force -ErrorAction Stop } catch {} }
Write-Output "done: $out"
