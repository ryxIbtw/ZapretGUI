# Проверка интерфейса: окно открывается и все страницы большого окна рисуются без ошибок (снимок каждой).
# Папка zapret — тестовая (формат zapret 2), настоящая не нужна; обход и настройки программы не трогаются.
# Запуск: powershell -ExecutionPolicy Bypass -File tests\ui-smoke.ps1 [-Exe <тестовая сборка>]
param([string]$Exe = "")
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$tmp = Join-Path ([IO.Path]::GetTempPath()) ("zapretgui-ui-" + [Guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Force $tmp | Out-Null
if (-not $Exe) {
    $Exe = Join-Path $tmp 'test.exe'
    & powershell -ExecutionPolicy Bypass -File (Join-Path $root 'build.ps1') -NoAdmin -Out $Exe | Out-Null
    if (-not (Test-Path $Exe)) { "Build failed"; exit 2 }
}

# тестовая папка zapret 2
$z = Join-Path $tmp 'zapret'
foreach ($d in 'bin', 'lists', 'utils', 'lua') { New-Item -ItemType Directory -Force (Join-Path $z $d) | Out-Null }
$u8 = New-Object Text.UTF8Encoding $false
[IO.File]::WriteAllBytes((Join-Path $z 'bin\winws2.exe'), [byte[]](77, 90))
[IO.File]::WriteAllText((Join-Path $z 'service.bat'), "@echo off`r`nset `"LOCAL_VERSION=2.0.0`"`r`ncall :youtube_ws_mode disabled`r`ncall :youtube_ws_mode ws-disorder `"--lua-desync=multidisorder:pos=1`"`r`nset `"YoutubeWSOptions=--wf-tcp-empty=1`"`r`nset `"YoutubeWSProfile=--name=GooglevideoWS %YoutubeWSActions% --new`"`r`n", $u8)
foreach ($n in 'general', 'general (ALT)', 'general (FAKE TLS AUTO ALT)') {
    [IO.File]::WriteAllText((Join-Path $z "$n.bat"), "@echo off`r`nstart `"zapret`" /min `"%BIN%winws2.exe`" --wf-tcp-out=443 %YoutubeWSOptions% ^`r`n`r`n--lua-init=@`"%LUA%zapret-lib.lua`" ^`r`n--new`r`n", $u8)
}
[IO.File]::WriteAllText((Join-Path $z 'lists\list-general.txt'), "youtube.com`r`n", $u8)

$snap = Join-Path $PSScriptRoot 'snap.ps1'
# имя, страница snap.ps1, страница большого окна, простой режим
$cases = @(
    @('home', 'main', '', ''), @('settings', 'settings', '', ''), @('strategies', 'main', 'strategies', ''), @('sites', 'main', 'sites', ''),
    @('stats', 'main', 'stats', ''), @('diag', 'main', 'diag', ''), @('journal', 'main', 'journal', ''), @('about', 'main', 'about', ''),
    @('simple', 'main', '', '1'), @('pick-results', 'pick', '', ''), @('flyout', 'flyout', '', ''))
$fail = 0
foreach ($c in $cases) {
    $env:ZAPRETGUI_SNAP_ON = '1'; $env:ZAPRETGUI_SNAP_NAV = $c[2]; $env:ZAPRETGUI_SNAP_SIMPLE = $c[3]
    $out = Join-Path $tmp ($c[0] + '.png')
    $msg = & powershell -STA -ExecutionPolicy Bypass -File $snap -exe $Exe -root $z -out $out -page $c[1] -theme dark 2>&1 | Out-String
    $ok = (Test-Path $out) -and ((Get-Item $out).Length -gt 5000) -and ($msg -notmatch 'SNAP ERROR')
    if ($ok) { "  ok    " + $c[0] } else { $fail++; "  FAIL  " + $c[0] + "  " + $msg.Trim() }
}
$env:ZAPRETGUI_SNAP_NAV = $null; $env:ZAPRETGUI_SNAP_SIMPLE = $null
""
"UI: " + ($cases.Count - $fail) + " of " + $cases.Count + " pages rendered"
Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue
if ($fail -gt 0) { exit 1 } else { exit 0 }
