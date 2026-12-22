# Автотесты логики ZapretGUI: подбор, статистика, списки. Ничего не меняют в системе и настройках программы.
# Запуск: powershell -ExecutionPolicy Bypass -File tests\run-tests.ps1
param([string]$Exe = "")
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$tmp = Join-Path ([IO.Path]::GetTempPath()) ("zapretgui-tests-" + [Guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Force $tmp | Out-Null
if (-not $Exe) {
    $Exe = Join-Path $tmp 'test.exe'
    & powershell -ExecutionPolicy Bypass -File (Join-Path $root 'build.ps1') -NoAdmin -Out $Exe | Out-Null
    if (-not (Test-Path $Exe)) { "Сборка не удалась"; exit 2 }
}
$asm = [Reflection.Assembly]::LoadFrom($Exe)
$BF = [Reflection.BindingFlags]'Public,NonPublic,Static'
function T($n) { $asm.GetType("ZapretGui.$n") }
$script:pass = 0; $script:fail = 0
# журнал, статистика и история подборов — во временную папку, чтобы тесты не попадали в настоящие файлы
(T 'Journal').GetField('PathOverride', $BF).SetValue($null, (Join-Path $tmp 'events.log'))
(T 'Stats').GetField('PathOverride', $BF).SetValue($null, (Join-Path $tmp 'stats-none.tsv'))
(T 'Stats').GetField('Enabled', $BF).SetValue($null, $false)
(T 'PickHistory').GetField('PathOverride', $BF).SetValue($null, (Join-Path $tmp 'pick-history.tsv'))
function Check($name, $cond) {
    if ($cond) { $script:pass++; "  ok    $name" } else { $script:fail++; "  FAIL  $name" }
}

# ---------- подбор ----------
"Подбор"
$PR = T 'PickResult'
function NewPick($name, $ok, $ping, $speed) { $r = [Activator]::CreateInstance($PR); $r.Name = $name; $r.Mode = 'std'; $r.Ok = $ok; $r.Total = 36; $r.PingOk = $ping; $r.SpeedKBps = $speed; $r }
$lt = [System.Collections.Generic.List``1].MakeGenericType($PR)
$Rank1 = $PR.GetMethod('Rank', [type[]]@([System.Collections.Generic.IEnumerable``1].MakeGenericType($PR)))
$list = [Activator]::CreateInstance($lt)
$list.Add((NewPick 'slow' 36 16 300)); $list.Add((NewPick 'fast' 36 16 2400)); $list.Add((NewPick 'worse' 35 16 9000)); $list.Add((NewPick 'fewping' 36 15 9000))
$ranked = $Rank1.Invoke($null, [object[]]@(,$list))
Check 'при равенстве первой идёт самая быстрая' ($ranked[0].Name -eq 'fast' -and $ranked[1].Name -eq 'slow')
Check 'больше пингов важнее скорости' ($ranked[2].Name -eq 'fewping')
$list2 = [Activator]::CreateInstance($lt)
$list2.Add((NewPick 'first' 36 16 400)); $list2.Add((NewPick 'zero' 36 16 0)); $list2.Add((NewPick 'close' 36 16 450)); $list2.Add((NewPick 'much' 36 16 900))
$r2 = $Rank1.Invoke($null, [object[]]@(,$list2))
Check "близкая скорость — порядок списка, неудачный замер — в конце равных ($(($r2 | % Name) -join ', '))" (($r2 | % Name) -join ',' -eq 'much,first,close,zero')

# ---------- перепроверка и сервер видео ----------
$NC = T 'NetCheck'
$node = $NC.GetMethod('FindVideoNode', $BF).Invoke($null, @('..."url":"https://rr3---sn-4vguxm-n8vl.googlevideo.com/generate_204"...'))
Check "сервер видео находится в тексте страницы ($node)" ($node -eq 'rr3---sn-4vguxm-n8vl.googlevideo.com')
Check 'нет сервера в тексте — null' ($NC.GetMethod('FindVideoNode', $BF).Invoke($null, @('<html>nothing</html>')) -eq $null)
$S2 = T 'Stats'; $SR2 = T 'StatRec'
$S2.GetField('PathOverride', $BF).SetValue($null, (Join-Path $tmp 'stats-fails.tsv')); $S2.GetField('Enabled', $BF).SetValue($null, $true)
$fr = [Activator]::CreateInstance($SR2); $fr.T = [DateTime]::Now; $fr.On = $true; $fr.Strategy = 'B'; $fr.YtMax = 3; $fr.Yt = 3; $fr.DcMax = 3; $fr.Dc = 3; $fr.Fails = 'i.ytimg.com~'
$S2.GetMethod('Add', $BF).Invoke($null, @($fr))
$back = $S2.GetMethod('LoadCached', $BF).Invoke($null, @([DateTime]::Today.AddDays(-1)))
Check "в статистике сохраняется, какой адрес не ответил ($($back[$back.Count-1].Fails))" ($back[$back.Count-1].Fails -eq 'i.ytimg.com~')
$S2.GetField('PathOverride', $BF).SetValue($null, (Join-Path $tmp 'stats-none.tsv')); $S2.GetField('Enabled', $BF).SetValue($null, $false)
Check 'меньше успешных — ниже всех' ($ranked[3].Name -eq 'worse')
$RankP = $PR.GetMethod('Rank', [type[]]@([System.Collections.Generic.IEnumerable``1].MakeGenericType($PR), [string]))
$l3 = [Activator]::CreateInstance($lt); $l3.Add((NewPick 'A' 35 16 900)); $l3.Add((NewPick 'mine' 35 16 100)); $l3.Add((NewPick 'C' 34 16 9000))
$r3 = $RankP.Invoke($null, @($l3, 'mine'))
Check "текущая стратегия среди лучших — остаётся первой ($(($r3 | % Name) -join ', '))" ($r3[0].Name -eq 'mine' -and $r3[1].Name -eq 'A')
$r4 = $RankP.Invoke($null, @($l3, 'C'))
Check 'текущая хуже лучшей — первой не ставится' ($r4[0].Name -eq 'A')
$l5 = [Activator]::CreateInstance($lt); $l5.Add((NewPick 'A' 36 16 500)); $l5.Add((NewPick 'mine' 36 15 535))
$r5 = $RankP.Invoke($null, @($l5, 'mine'))
Check 'один пропавший пинг не мешает текущей остаться первой' ($r5[0].Name -eq 'mine')
Check '«наравне» определяется без учёта скорости' ($ranked[1].SameScore($ranked[0]) -and -not $ranked[2].SameScore($ranked[0]))

# ---------- статистика ----------
"Статистика"
$S = T 'Stats'; $SR = T 'StatRec'
$rl = [System.Collections.Generic.List``1].MakeGenericType($SR)
$recs = [Activator]::CreateInstance($rl)
$day = [DateTime]::Today.AddDays(-1)
for ($i = 0; $i -lt 60; $i++) {
    $r = [Activator]::CreateInstance($SR); $r.T = $day.AddHours(10).AddMinutes($i); $r.On = $true; $r.Strategy = 'A'
    $r.YtMax = 3; $r.DcMax = 3; $r.Dc = 3; $r.Yt = $(if ($i -ge 30 -and $i -lt 40) { 0 } else { 3 }); $r.YtMs = 100; $r.DcMs = 80
    $recs.Add($r)
}
$from = $day; $to = $day.AddDays(1)
$up = $S.GetMethod('UpPct', $BF).Invoke($null, @($recs, 0, $from, $to))
Check ("YouTube работал ~83% (получилось {0:N1})" -f $up) ($up -gt 80 -and $up -lt 86)
$out = $S.GetMethod('Outages', $BF).Invoke($null, @($recs, 0, $from, $to))
Check "один сбой YouTube (получилось $out)" ($out -eq 1)
$segs = $S.GetMethod('Segments', $BF).Invoke($null, @($recs, 0, $from, $to))
Check "три отрезка: работает, сбой, работает (получилось $($segs.Count))" ($segs.Count -eq 3 -and $segs[1].Kind -eq 5)
$gap = [Activator]::CreateInstance($SR); $gap.T = $day.AddHours(12); $gap.On = $true; $gap.YtMax = 3; $gap.Yt = 3; $gap.DcMax = 3; $gap.Dc = 3
$recs.Add($gap)
$segs2 = $S.GetMethod('Segments', $BF).Invoke($null, @($recs, 0, $from, $to))
Check 'пропуск больше 150 с — новый отрезок' ($segs2.Count -eq 4)

# дочитывание файла
$f = Join-Path $tmp 'stats.tsv'
$S.GetField('PathOverride', $BF).SetValue($null, $f)
$S.GetField('Enabled', $BF).SetValue($null, $true)
function AddRec($min) { $r = [Activator]::CreateInstance($SR); $r.T = [DateTime]::Now.AddMinutes(-$min); $r.On = $true; $r.Strategy = 'B'; $r.YtMax = 3; $r.Yt = 3; $r.DcMax = 3; $r.Dc = 3; $S.GetMethod('Add', $BF).Invoke($null, @($r)) }
AddRec 3; AddRec 2
$c1 = $S.GetMethod('LoadCached', $BF).Invoke($null, @([DateTime]::Today.AddDays(-1)))
AddRec 1
$c2 = $S.GetMethod('LoadCached', $BF).Invoke($null, @([DateTime]::Today.AddDays(-1)))
Check "дочитывает новые строки (было $($c1.Count), стало $($c2.Count))" ($c1.Count -eq 2 -and $c2.Count -eq 3)
$S.GetField('PathOverride', $BF).SetValue($null, (Join-Path $tmp 'stats-none.tsv'))
$S.GetField('Enabled', $BF).SetValue($null, $false)

# ---------- списки ----------
"Списки"
$LF = T 'ListFile'
function Norm($s, $ip) { $p = $null; $args2 = [object[]]@($s, $ip, $p); $v = $LF.GetMethod('Normalize', $BF).Invoke($null, $args2); @($v, $args2[2]) }
$n = Norm 'https://Www.Example.COM/path?x=1' $false
Check "ссылка превращается в домен (получилось $($n[0]))" ($n[0] -eq 'www.example.com' -or $n[0] -eq 'example.com')
$n = Norm 'пример.рф' $false
Check "кириллица в punycode (получилось $($n[0]))" ($n[0] -like 'xn--*')
$n = Norm '1.2.3.0/24' $true
Check 'подсеть принимается' ($n[0] -eq '1.2.3.0/24')
$n = Norm 'не домен вовсе' $false
Check 'мусор не принимается' ($n[0] -eq $null -or $n[0] -eq '')

# ---------- статистика: новые отчёты ----------
"Статистика (подробно)"
$ol = $S.GetMethod('OutageList', $BF).Invoke($null, @($recs, 0, $from, $to))
Check "список сбоев: один, ~10 минут (получилось $($ol.Count))" ($ol.Count -eq 1 -and [int]($ol[0].To - $ol[0].From).TotalMinutes -ge 9 -and $ol[0].Strategy -eq 'A')
$ps = $S.GetMethod('PingSeries', $BF).Invoke($null, @($recs, $from, $to, 24))
Check "пинг за 10-й час ~90 мс (получилось $([int]$ps[10]))" ($ps[10] -gt 80 -and $ps[10] -lt 100 -and $ps[3] -eq -1)
$fh = $S.GetMethod('FailByHour', $BF).Invoke($null, @($recs, $from, $to))
Check ("перебои в 10 часов ~17% (получилось {0:N2})" -f $fh[10]) ($fh[10] -gt 0.1 -and $fh[10] -lt 0.25 -and $fh[5] -eq -1)
$csv = [string](Join-Path $tmp 'out.csv')
$S.GetMethod('ExportCsv', $BF).Invoke($null, @($recs, $csv))
$lines = Get-Content $csv
Check "CSV: заголовок и все строки (строк $($lines.Count))" ($lines.Count -eq $recs.Count + 1 -and $lines[0] -like 'time;*')

# ---------- причины ошибок winws ----------
"Ошибки winws"
$Z = T 'Zapret'
$ex = $Z.GetMethod('ExplainWinws', $BF)
$t1 = $ex.Invoke($null, @(5, 'error opening filter: Access is denied'))
Check 'нет прав администратора' ($t1 -match 'администратор|administrator')
$t2 = $ex.Invoke($null, @(577, 'driver signature'))
Check 'драйвер заблокирован' ($t2 -match 'WinDivert')
$t3 = $ex.Invoke($null, @(1, 'unknown option --foo'))
Check 'неизвестный параметр стратегии' ($t3 -match 'параметр|option')
Check 'в тексте есть сообщение winws' ($t3 -match 'unknown option --foo')

# ---------- переносной режим (файл рядом с тестовой сборкой) ----------
"Настройки"
$P = T 'Prefs'
$iniPath = $P.GetProperty('IniPath', $BF).GetValue($null)
Check "файл настроек рядом с exe ($iniPath)" ($iniPath -like "$tmp*" -or (Split-Path $iniPath) -eq (Split-Path $Exe))
if ((Split-Path $iniPath) -eq (Split-Path $Exe) -and -not (Test-Path $iniPath)) {
    [IO.File]::WriteAllText($iniPath, "# test`r`nLang=en`r`nNote:general=лучшая вечером`r`n", (New-Object Text.UTF8Encoding $false))
    Check 'переносной режим виден' ($P.GetProperty('Portable', $BF).GetValue($null))
    Check 'чтение из ini' ($P.GetMethod('Get', $BF).Invoke($null, @('Lang', 'ru')) -eq 'en' -and $P.GetMethod('Get', $BF).Invoke($null, @('Note:general', '')) -eq 'лучшая вечером')
    $P.GetMethod('Set', $BF).Invoke($null, @('Theme', 'dark'))
    Check 'запись в ini, а не в реестр' ((Get-Content $iniPath -Encoding UTF8) -contains 'Theme=dark')
    Remove-Item $iniPath -Force
} else { "  пропущено: тестовая сборка лежит не во временной папке" }

# ---------- резервная копия: новые настройки (в переносном режиме — всё во временной папке) ----------
"Резервная копия"
if ((Split-Path $iniPath) -eq (Split-Path $Exe)) {
    [IO.File]::WriteAllText($iniPath, "Favorites=general|general (ALT)`r`nNote:general=лучшая вечером`r`nTiles=auto,game`r`nStatsKeep=7`r`n", (New-Object Text.UTF8Encoding $false))
    $P.GetField('ini', $BF).SetValue($null, $null)   # программа держит ini в памяти — перечитать после замены файла
    $root = Join-Path $tmp 'zapret'; New-Item -ItemType Directory -Force (Join-Path $root 'lists'), (Join-Path $root 'bin'), (Join-Path $root 'utils') | Out-Null
    [IO.File]::WriteAllText((Join-Path $root 'lists\list-general-user.txt'), "example.com`r`n")
    $zz = [Activator]::CreateInstance((T 'Zapret'), @([string]$root))
    $SB = T 'SettingsBackup'
    $zip = [string](Join-Path $tmp 'backup.zip')
    $SB.GetMethod('Export', $BF).Invoke($null, @($zz, $zip))
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $arc = [IO.Compression.ZipFile]::OpenRead($zip)
    $man = (New-Object IO.StreamReader($arc.GetEntry('zapretgui-settings.txt').Open())).ReadToEnd(); $arc.Dispose()
    Check 'в копии есть избранное, заметка и плитки' ($man -match 'pref\.Favorites=general' -and $man -match 'pref\.Note:general=лучшая вечером' -and $man -match 'pref\.Tiles=auto,game')
    [IO.File]::WriteAllText($iniPath, "Lang=ru`r`n", (New-Object Text.UTF8Encoding $false))
    $P.GetField('ini', $BF).SetValue($null, $null)
    $SB.GetMethod('Import', $BF).Invoke($null, @($zz, $zip)) | Out-Null
    Check 'после загрузки заметка и избранное вернулись' ($P.GetMethod('Get', $BF).Invoke($null, @('Note:general', '')) -eq 'лучшая вечером' -and $P.GetMethod('Get', $BF).Invoke($null, @('Favorites', '')) -eq 'general|general (ALT)')
    Check 'журнал и статистика в переносном режиме — рядом с программой' ($P.GetProperty('DataDir', $BF).GetValue($null) -like "$tmp*")
    Remove-Item $iniPath -Force
    $P.GetField('ini', $BF).SetValue($null, $null)
}

# ---------- статистика: свои сервисы, карта, сравнение стратегий ----------
"Статистика (новое)"
foreach ($r in $recs) { $r.Extra = 'Twitch=' + $(if ($r.T.Minute -lt 6) { -1 } else { 120 }) }
$sup = $S.GetMethod('ServiceUpPct', $BF).Invoke($null, @($recs, 'Twitch', $from, $to))
Check ("свой сервис: ~90% (получилось {0:N1})" -f $sup) ($sup -gt 85 -and $sup -lt 95)
$names = $S.GetMethod('ServiceNames', $BF).Invoke($null, @(,$recs))
Check 'имена своих сервисов из записей' ($names.Count -eq 1 -and $names[0] -eq 'Twitch')
$heat = $S.GetMethod('FailByWeekdayHour', $BF).Invoke($null, @($recs, $from, $to))
$wd = ([int]$day.DayOfWeek + 6) % 7
Check ("карта: перебои в {0}-й день в 10 часов (получилось {1:N2})" -f $wd, $heat[$wd, 10]) ($heat[$wd, 10] -gt 0.1 -and $heat[$wd, 3] -eq -1)
$per = $S.GetMethod('UpByDayPerStrategy', $BF).Invoke($null, @($recs, $from, 1))
Check ("сравнение стратегий: A ~83% в этот день (получилось {0:N1})" -f $per['A'][0]) ($per.ContainsKey('A') -and $per['A'][0] -gt 80 -and $per['A'][0] -lt 86)

# ---------- переезд в папку zapret: чужой файл не удаляется ----------
"Переезд программы"
$other = [string](Join-Path $tmp 'ZapretGUI-other.exe')
[IO.File]::WriteAllBytes($other, [byte[]](1..64))
$asm.GetType('ZapretGui.SelfMove').GetMethod('RemoveOldCopy', $BF).Invoke($null, @($other))
Check 'другой файл с тем же именем остаётся на месте' (Test-Path $other)
$notExe = [string](Join-Path $tmp 'notes.txt'); 'x' | Set-Content $notExe
$asm.GetType('ZapretGui.SelfMove').GetMethod('RemoveOldCopy', $BF).Invoke($null, @($notExe))
Check 'не-exe файл не трогается' (Test-Path $notExe)

$usualEmpty = Join-Path $tmp 'usual-empty'; New-Item -ItemType Directory -Force $usualEmpty | Out-Null
$usualOk = Join-Path $tmp 'usual-ok'; New-Item -ItemType Directory -Force (Join-Path $usualOk 'bin') | Out-Null; 'x' | Set-Content (Join-Path $usualOk 'service.bat')
$IT = $asm.GetType('ZapretGui.SelfMove').GetMethod('InstallTarget', $BF)
function Target($dir) { $a2 = [object[]]@([string]$dir, $null); $t = $IT.Invoke($null, $a2); @($t, $a2[1]) }
Check 'установка в пустую папку — прямо в неё' ((Target $usualEmpty)[0] -eq $usualEmpty)
Check 'установка в несуществующую папку — в неё' ((Target (Join-Path $tmp 'new-dir'))[0] -eq (Join-Path $tmp 'new-dir'))
Check 'выбрана готовая папка zapret — она же' ((Target $usualOk)[0] -eq $usualOk)
$busy = Join-Path $tmp 'busy'; New-Item -ItemType Directory -Force $busy | Out-Null; 'x' | Set-Content (Join-Path $busy 'my.txt')
Check 'в папке чужие файлы — во вложенную zapret' ((Target $busy)[0] -eq (Join-Path $busy 'zapret'))
New-Item -ItemType Directory -Force (Join-Path $busy 'zapret') | Out-Null; 'x' | Set-Content (Join-Path $busy 'zapret\other.txt')
$tb = Target $busy
Check 'вложенная zapret занята чужим — отказ с объяснением' ($tb[0] -eq $null -and $tb[1] -like '*zapret*')
$PW = $asm.GetType('ZapretGui.SelfMove').GetMethod('PathWarning', $BF)
Check 'предупреждение о русских буквах в пути' ($PW.Invoke($null, @('C:\Пользователи\zapret')) -ne $null -and $PW.Invoke($null, @('C:\zapret')) -eq $null)

# ---------- DNS (только чтение) ----------
$dns = (T 'Diag').GetMethod('DnsCheck', $BF).Invoke($null, @())
Check "проверка DNS отвечает: $($dns.Title)" ($dns -ne $null -and $dns.Title -ne '')

# ---------- права на папку zapret (только в памяти, на диске ничего не меняется) ----------
"Права на папку"
$FA = T 'FolderAcl'
$secTmp = [IO.Directory]::GetAccessControl($tmp)
$whoTmp = $FA.GetMethod('OthersWho', $BF).Invoke($null, @($secTmp))
Check "папка в профиле пользователя распознаётся как доступная для записи ($whoTmp)" ($whoTmp -ne $null)
$hard = [IO.Directory]::GetAccessControl($tmp)
$FA.GetMethod('HardenRoot', $BF).Invoke($null, @($hard))
Check 'после защиты запись есть только у администраторов и SYSTEM' ($FA.GetMethod('OthersWho', $BF).Invoke($null, @($hard)) -eq $null)
$sddl = $hard.GetSecurityDescriptorSddlForm('All')
Check "защищённые права: владелец — администраторы, без наследования от диска ($sddl)" ($sddl -like 'O:BA*' -and $sddl -like '*D:P*' -and $sddl -like '*;BU)*')
$ini = [System.Security.AccessControl.DirectorySecurity]::new()
$ini.SetSecurityDescriptorSddlForm('O:BAG:SYD:PAI(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)(A;OICIIO;GA;;;AU)')
Check 'запись «только для вложенных» тоже считается опасной' ($FA.GetMethod('OthersWho', $BF).Invoke($null, @($ini)) -ne $null)
$pf = $FA.GetMethod('WritableBy', $BF).Invoke($null, @([string]$env:ProgramFiles))
Check "Program Files не считается доступной для записи" ($pf -eq $null)

# ---------- zapret 2.x (winws2, lua, YouTube WS) и старый 1.x ----------
"zapret 2"
$u8 = New-Object Text.UTF8Encoding $false
function MakeZapret($name, $exe, $serviceBat, $strategies) {
    $d = Join-Path $tmp $name
    New-Item -ItemType Directory -Force (Join-Path $d 'bin'), (Join-Path $d 'lists'), (Join-Path $d 'utils'), (Join-Path $d 'lua') | Out-Null
    [IO.File]::WriteAllBytes((Join-Path $d "bin\$exe"), [byte[]](77, 90))
    [IO.File]::WriteAllText((Join-Path $d 'service.bat'), $serviceBat, $u8)
    foreach ($k in $strategies.Keys) { [IO.File]::WriteAllText((Join-Path $d "$k.bat"), $strategies[$k], $u8) }
    $d
}
# как в zapret 2.0.0: пустые строки внутри команды, %LUA%, %YoutubeWSOptions%, %YoutubeWSProfile%
$v2bat = "@echo off`r`nchcp 65001 > nul`r`ncall service.bat load_youtube_ws`r`n`r`nset `"BIN=%~dp0bin\`"`r`nset `"LUA=%~dp0lua\`"`r`ncd /d %BIN%`r`n`r`n" +
    "start `"zapret: %~n0`" /min `"%BIN%winws2.exe`" --wf-tcp-out=80,443,%GameFilterTCP% %YoutubeWSOptions% ^`r`n`r`n" +
    "--lua-init=@`"%LUA%zapret-lib.lua`" ^`r`n`r`n%YoutubeWSProfile% ^`r`n--name=`"Youtube`" ^`r`n--hostlist=`"%LISTS%list-google.txt`" ^`r`n--new ^`r`n`r`n" +
    "--name=`"GameFilter UDP`" ^`r`n--filter-udp=%GameFilterUDP% ^`r`n--lua-desync=fake:blob=ACTIVE_GAME:repeats=12:payload=all`r`n"
$v2svc = "@echo off`r`nset `"LOCAL_VERSION=2.0.0`"`r`n:youtube_ws_status`r`n" +
    "call :youtube_ws_mode disabled`r`n" +
    "call :youtube_ws_mode ws-fake `"--lua-desync=fake:blob=gz:repeats=5`" `"--blob=gz:0x00000000`"`r`n" +
    "call :youtube_ws_mode ws-disorder `"--lua-desync=multidisorder:pos=1,midsld-1:ip_id=zero`"`r`n" +
    "set `"YoutubeWSOptions=--wf-tcp-empty=1 --lua-init=@`"..\lua\wssize-retry.lua`"`"`r`n" +
    "if defined YoutubeWSExtra set `"YoutubeWSOptions=%YoutubeWSOptions% %YoutubeWSExtra%`"`r`n" +
    "set `"YoutubeWSProfile=--name=GooglevideoWS --hostlist-domains=googlevideo.com %YoutubeWSActions% --new`"`r`n" +
    ":youtube_ws_mode`r`n"
$d2 = MakeZapret 'z2' 'winws2.exe' $v2svc @{ 'general (ALT)' = $v2bat }
$ZT = T 'Zapret'
$BA = $ZT.GetMethod('BuildArgs', [type[]]@([string], [string].MakeByRefType()))
function Parse($dir, $strat) { $zo = [Activator]::CreateInstance($ZT, @([string]$dir)); $a = [object[]]@($strat, $null); $r = $BA.Invoke($zo, $a); @($r, $a[1], $zo) }
$p = Parse $d2 'general (ALT)'
Check "zapret 2: запускается winws2.exe ($($p[1]))" ($p[1] -eq 'winws2.exe' -and $p[2].IsV2)
Check 'zapret 2: пустые строки внутри команды не обрывают её' ($p[0] -match 'GameFilter UDP' -and $p[0] -match 'ACTIVE_GAME')
Check 'zapret 2: %LUA% — полный путь к папке lua' ($p[0] -like "*--lua-init=@`"$d2\lua\zapret-lib.lua`"*")
Check 'zapret 2: не осталось неподставленных %переменных%' ($p[0] -notmatch '%[A-Za-z_~]')
Check 'YouTube WS: без файла — ws-disorder, как у Flowseal' ($p[2].YoutubeWsMode -eq 'ws-disorder' -and $p[0] -match '--name=GooglevideoWS' -and $p[0] -match 'multidisorder:pos=1,midsld-1')
Check 'YouTube WS: пути к lua в настройках — полные' ($p[0] -like "*--lua-init=@`"$d2\lua\wssize-retry.lua`"*" -and $p[0] -notmatch '\.\.\\lua')
Check "YouTube WS: режимы из service.bat ($(($p[2].YoutubeWsModes() | % Name) -join ','))" ((($p[2].YoutubeWsModes() | % Name) -join ',') -eq 'disabled,ws-fake,ws-disorder')
[IO.File]::WriteAllText((Join-Path $d2 'utils\youtube_ws.enabled'), "mode=ws-fake`r`n", $u8)
$p = Parse $d2 'general (ALT)'
Check 'YouTube WS: ws-fake добавляет свой --blob' ($p[0] -match '--blob=gz:0x00000000' -and $p[0] -match 'fake:blob=gz')
[IO.File]::WriteAllText((Join-Path $d2 'utils\youtube_ws.enabled'), "mode=disabled`r`n", $u8)
$p = Parse $d2 'general (ALT)'
Check 'YouTube WS: выключен — профиля нет' ($p[0] -notmatch 'GooglevideoWS' -and $p[0] -notmatch 'wssize')
[IO.File]::WriteAllText((Join-Path $d2 'utils\youtube_ws.enabled'), "mode=something-new`r`n", $u8)
Check 'YouTube WS: неизвестный режим — выключен, как у Flowseal' ((Parse $d2 'general (ALT)')[2].YoutubeWsMode -eq 'disabled')
$p[2].YoutubeWsMode = 'ws-disorder'
Check 'YouTube WS: запись режима в файл как у service.bat' ([IO.File]::ReadAllText((Join-Path $d2 'utils\youtube_ws.enabled')) -eq "mode=ws-disorder`r`n")

# старый zapret 1.x по-прежнему работает
$v1bat = "@echo off`r`nset `"BIN=%~dp0bin\`"`r`nstart `"zapret: %~n0`" /min `"%BIN%winws.exe`" --wf-tcp=80,443,%GameFilter% ^`r`n--filter-tcp=443 --hostlist=`"%LISTS%list-general.txt`" --dpi-desync=fake --new ^`r`n--filter-udp=443 --dpi-desync=fake`r`n"
$d1 = MakeZapret 'z1' 'winws.exe' "@echo off`r`nset `"LOCAL_VERSION=1.10.4`"`r`n" @{ 'general' = $v1bat }
$p = Parse $d1 'general'
Check "zapret 1.x: запускается winws.exe ($($p[1]))" ($p[1] -eq 'winws.exe' -and -not $p[2].IsV2 -and -not $p[2].HasYoutubeWs)
Check 'zapret 1.x: команда целиком, игровой фильтр подставлен' ($p[0] -match '--wf-tcp=80,443,12 ' -and $p[0] -match '--filter-udp=443 --dpi-desync=fake$')

# обновление: формат, который программа не понимает, не ставится
$CS = $ZT.GetMethod('CheckSupported', $BF)
$ok2 = $true; try { $CS.Invoke($null, @([string]$d2)) | Out-Null } catch { $ok2 = $false }
Check 'проверка релиза: zapret 2 подходит' $ok2
$d3 = MakeZapret 'z3' 'winws3.exe' "@echo off`r`n" @{ 'general' = "@echo off`r`nstart `"`" `"%~dp0bin\winws3.exe`" --x`r`n" }
$ok3 = $true; try { $CS.Invoke($null, @([string]$d3)) | Out-Null } catch { $ok3 = $false }
Check 'проверка релиза: незнакомый формат — отказ' (-not $ok3)

# после подбора: пинг 0 мс до YouTube и Google — проверки шли через VPN
$PTV = $asm.GetType('ZapretGui.MainWindow').GetMethod('PickedThroughVpn', $BF)
function PickWith($lines) { $r = NewPick 'x' 36 16 100; $r.Details = [System.Collections.Generic.List[string]]$lines; $r }
$vpnRes = [Activator]::CreateInstance($lt); $vpnRes.Add((PickWith @('  YouTubeWeb : HTTP:OK | Ping: 0 ms', '  GoogleMain : HTTP:OK | Ping: 0 ms', '  DiscordMain : HTTP:OK | Ping: 10 ms')))
$okRes = [Activator]::CreateInstance($lt); $okRes.Add((PickWith @('  YouTubeWeb : HTTP:OK | Ping: 23 ms', '  GoogleMain : HTTP:OK | Ping: 22 ms', '  CloudflareWeb : HTTP:OK | Ping: 0 ms')))
Check 'подбор через VPN распознаётся по пингу 0 мс' ($PTV.Invoke($null, @(,$vpnRes)) -and -not $PTV.Invoke($null, @(,$okRes)))

# подбор тестом Flowseal: ответы на его вопросы и разбор его отчёта
$FT = T 'FlowTest'
$allS = [System.Collections.Generic.List[string]]@('general', 'general (ALT)', 'general (ALT2)', 'general (ALT3)', 'general (ALT4)', 'general (EXP)')
$ans = $FT.GetMethod('FlowsealAnswers', $BF).Invoke($null, @($allS, [System.Collections.Generic.List[string]]@('general (ALT)', 'general (ALT2)', 'general (ALT3)', 'general (EXP)', 'general'), 'std'))
Check "ответы тесту Flowseal: обычный, выбранные, номера ($($ans -join ' | '))" (($ans -join '|') -eq '1|2|1-4,6')
$ans2 = $FT.GetMethod('FlowsealAnswers', $BF).Invoke($null, @($allS, $allS, 'dpi'))
Check 'ответы тесту Flowseal: DPI, все стратегии' (($ans2 -join '|') -eq '2|1')
$rep = "=== ZAPRET TEST REPORT ===`r`nZapret     : 2.0.0`r`n`r`nConfig: general (ALT).bat (Type: standard)`r`n  YouTubeWeb           : HTTP:OK    TLS1.2:OK    TLS1.3:OK    | Ping: 23 ms`r`n  DiscordMain          : HTTP:ERROR TLS1.2:OK    TLS1.3:OK    | Ping: 10 ms`r`n`r`n" +
    "Config: general (ALT2).bat (Type: standard)`r`n  YouTubeWeb           : HTTP:OK    TLS1.2:OK    TLS1.3:OK    | Ping: 24 ms`r`n`r`n" +
    "=== ANALYTICS ===`r`ngeneral (ALT).bat  : HTTP OK:  35, ERR:   1, UNSUP:   0, Ping OK:  16, Fail:   0`r`ngeneral (ALT2).bat : HTTP OK:  20, ERR:  15, UNSUP:   1, Ping OK:  15, Fail:   1`r`nBest strategy: general (ALT).bat`r`n"
$parsed = $FT.GetMethod('ParseFlowsealReport', $BF).Invoke($null, @($rep, [System.Collections.Generic.List[string]]@('general (ALT)', 'general (ALT2)', 'general (ALT3)'), 'std'))
Check "отчёт Flowseal разобран: 35/36, 20/36, третья не запустилась" ($parsed.Count -eq 3 -and $parsed[0].Ok -eq 35 -and $parsed[0].Total -eq 36 -and $parsed[0].PingOk -eq 16 -and $parsed[1].Err -eq 15 -and $parsed[1].PingFail -eq 1 -and $parsed[2].Failed)
$fb = $FT.GetMethod('FlowsealBest', $BF).Invoke($null, @($rep))
Check "лучшая по мнению Flowseal берётся из отчёта ($fb)" ($fb -eq 'general (ALT)')
$tie = [Activator]::CreateInstance($lt); $tie.Add((NewPick 'general (ALT4)' 35 16 0)); $tie.Add((NewPick 'general (ALT11)' 35 16 0)); $tie.Add((NewPick 'general' 31 16 0))
$put = $FT.GetMethod('PutFirst', $BF).Invoke($null, @($tie, 'general (ALT11)'))
Check "«Best strategy» Flowseal — первой, остальные по порядку ($(($put | % Name) -join ', '))" ((($put | % Name) -join ',') -eq 'general (ALT11),general (ALT4),general')
Check 'строки проверок из отчёта Flowseal сохраняются' ($parsed[0].Details.Count -eq 2 -and $parsed[0].Details[0] -like '*Ping: 23 ms*')

# уборка временных папок прерванного обновления: старые — убираются, свежие (идущее обновление) и чужие — нет
$old = Join-Path $d2 '.zapretgui-tmp-oldoldold'; $fresh = Join-Path $d2 '.zapretgui-tmp-freshfresh'; $other = Join-Path $d2 'my-folder'
New-Item -ItemType Directory -Force $old, $fresh, $other | Out-Null
[IO.Directory]::SetCreationTime($old, [DateTime]::Now.AddHours(-3)); [IO.Directory]::SetCreationTime($other, [DateTime]::Now.AddHours(-3))
([Activator]::CreateInstance($ZT, @([string]$d2))).CleanupWorkDirs()
Check 'старая временная папка обновления убрана, свежая и чужая — на месте' (-not (Test-Path $old) -and (Test-Path $fresh) -and (Test-Path $other))

# IPSet и контрольная сумма релиза
$LL = $ZT.GetMethod('LooksLikeIpList', $BF)
Check 'список IPSet распознаётся (IPv4, IPv6, комментарии)' ($LL.Invoke($null, @("# list`n1.2.3.0/24`n5.6.7.8`n2a00:1450::/32`n")))
Check 'страница ошибки — не список IPSet' (-not $LL.Invoke($null, @("<html><body>404</body></html>`n<p>x</p>")))
$DS = $ZT.GetMethod('DigestSha256', $BF)
Check 'digest из GitHub превращается в SHA256' ($DS.Invoke($null, @('sha256:D684DD566FF286A4C4FC5615E06455058859F01E98142E2853468A9509AC3D70')) -eq 'd684dd566ff286a4c4fc5615e06455058859f01e98142e2853468a9509ac3d70' -and $DS.Invoke($null, @('md5:abc')) -eq $null)

# ---------- проверка через VPN не считается ----------
"VPN, сторож, обновление"
$vr = [Activator]::CreateInstance($rl)
for ($i = 0; $i -lt 60; $i++) {
    $r = [Activator]::CreateInstance($SR); $r.T = $day.AddHours(10).AddMinutes($i); $r.On = $true; $r.Strategy = 'A'
    $r.YtMax = 3; $r.DcMax = 3; $r.Dc = 3; $r.Yt = 3; $r.YtMs = 100; $r.DcMs = 80
    if ($i -ge 20) { $r.Vpn = $true; $r.Yt = 2; $r.YtMs = 5000 }
    $vr.Add($r)
}
Check 'проверки через VPN не портят проценты' ($S.GetMethod('UpPct', $BF).Invoke($null, @($vr, 0, $from, $to)) -eq 100)
Check 'проверки через VPN — не сбои' ($S.GetMethod('Outages', $BF).Invoke($null, @($vr, 0, $from, $to)) -eq 0)
$bs = $S.GetMethod('ByStrategy', $BF).Invoke($null, @($vr, $from, $to))
Check "в сводке по стратегиям они тоже не считаются ($($bs[0].YtPct)%, $($bs[0].AvgMs) мс)" ($bs[0].YtPct -eq 100 -and $bs[0].AvgMs -eq 90)
$S.GetField('PathOverride', $BF).SetValue($null, (Join-Path $tmp 'stats-vpn.tsv')); $S.GetField('Enabled', $BF).SetValue($null, $true)
[IO.File]::WriteAllText((Join-Path $tmp 'stats-vpn.tsv'), $day.ToString('yyyy-MM-dd') + " 09:00:00`t1`tA`t3`t3`t3`t3`t100`t80`t1`t`t`r`n")   # запись версии 3.2.2, без отметки о VPN
$S.GetMethod('Add', $BF).Invoke($null, @($vr[30]))
$vb = $S.GetMethod('Load', $BF).Invoke($null, @($day))
Check 'отметка о VPN сохраняется, старые записи читаются' ($vb.Count -eq 2 -and -not $vb[0].Vpn -and $vb[1].Vpn)
$S.GetField('PathOverride', $BF).SetValue($null, (Join-Path $tmp 'stats-none.tsv')); $S.GetField('Enabled', $BF).SetValue($null, $false)

# ---------- сторож ----------
$gd = [Activator]::CreateInstance((T 'RestartGuard')); $gd.Expected = $true
$t0 = [DateTime]::Today; $steps = @()
foreach ($sec in 0, 2, 12, 24, 36, 48) {   # каждый перезапуск не удаётся; через 2 секунды — ещё рано
    $st = [string]$gd.Next($t0.AddSeconds($sec)); $steps += $st
    if ($st -eq 'Restart') { $gd.Expected = $false; $gd.RestartFailed($t0.AddSeconds($sec)) }   # так делает Start()
}
Check "сторож: 3 неудачные попытки, потом остановка ($($steps -join ', '))" (($steps -join ',') -eq 'Restart,None,Restart,Restart,GiveUp,None')
$gd2 = [Activator]::CreateInstance((T 'RestartGuard'))
Check 'сторож не включает обход, который выключил человек' ([string]$gd2.Next($t0) -eq 'None')

# ---------- обновление zapret: откат ----------
function New-Tree($dir, $map) { foreach ($k in $map.Keys) { $p = Join-Path $dir $k; New-Item -ItemType Directory -Force (Split-Path $p) | Out-Null; [IO.File]::WriteAllText($p, $map[$k]) } }
function Read-Tree($dir) { (Get-ChildItem $dir -Recurse -File | Where-Object { $_.FullName -notlike '*\work\*' } | Sort-Object FullName | ForEach-Object { $_.FullName.Substring($dir.Length) + '=' + [IO.File]::ReadAllText($_.FullName) }) -join '|' }
$ur = Join-Path $tmp 'upd'
New-Tree $ur @{ 'service.bat' = 'set "LOCAL_VERSION=1.0"'; 'general.bat' = 'old'; 'general (OLD).bat' = 'gone'; 'bin\a.dll' = 'old'; 'bin\z.dll' = 'old'; 'bin\ACTIVE_x.bin' = 'mine'
    'lists\ipset-all.txt' = 'mine'; 'lists\list-general-user.txt' = 'mine'; 'lists\list-general.txt' = 'old'; 'utils\game_filter.enabled' = 'mine' }
New-Tree (Join-Path $ur 'work\x') @{ 'service.bat' = 'set "LOCAL_VERSION=2.0"'; 'general.bat' = 'new'; 'bin\a.dll' = 'new'; 'bin\z.dll' = 'new'; 'bin\new.dll' = 'new'; 'bin\ACTIVE_x.bin' = 'release'
    'lists\ipset-all.txt' = 'release'; 'lists\list-general-user.txt' = 'release'; 'lists\list-general.txt' = 'new'; 'utils\game_filter.enabled' = 'release'; 'utils\other.enabled' = 'release' }
$pk = [Activator]::CreateInstance($asm.GetType('ZapretGui.Zapret+UpdatePackage')); $pk.Work = Join-Path $ur 'work'; $pk.Src = Join-Path $ur 'work\x'
$uz = [Activator]::CreateInstance($ZT, @([string]$ur))
$before = Read-Tree $ur
$lock = [IO.File]::Open((Join-Path $ur 'bin\z.dll'), 'Open', 'Read', 'Read')   # файл держит другая программа: прочитать можно, заменить нельзя
$msg = ''; try { $uz.ApplyUpdate($pk) | Out-Null } catch { $msg = $_.Exception.InnerException.Message } finally { $lock.Close() }
Check 'обновление сорвалось на середине — все файлы вернулись' ($msg -match 'z\.dll' -and (Read-Tree $ur) -eq $before)
$uz.ApplyUpdate($pk) | Out-Null
$after = Read-Tree $ur
Check 'обновление прошло: новые файлы на месте' ($after -like '*\bin\a.dll=new*' -and $after -like '*\bin\new.dll=new*' -and $after -like '*\service.bat=*2.0*' -and $after -like '*\old-strategies\v1.0\general (OLD).bat=gone*')
Check 'обновление не тронуло списки и настройки' ($after -notlike '*release*' -and ($after -split '=mine').Count -eq 5)

# ---------- без контрольной суммы — не ставить ----------
function Get-ErrorType($sb) { try { & $sb | Out-Null; '' } catch { $e = $_.Exception; while ($e.InnerException) { $e = $e.InnerException }; $e.GetType().Name } }
Check 'ZapretGUI без контрольной суммы не ставится' ((Get-ErrorType { (T 'SelfUpdate').GetMethod('DownloadAndInstall', $BF).Invoke($null, @('x', 'https://x.invalid/a.exe', $null, $false)) }) -eq 'NoChecksumException')
Check 'zapret без контрольной суммы не ставится' ((Get-ErrorType { $ZT.GetMethod('DownloadRelease', $BF).Invoke($null, @('https://x.invalid/a.zip', $null, [string]$tmp, $false)) }) -eq 'NoChecksumException')

# ---------- пути в ZapretGUI.ini ----------
$esc = (T 'Prefs').GetMethod('Escape', $BF); $une = (T 'Prefs').GetMethod('Unescape', $BF)
$bad = @('C:\new\zapret', 'C:\zapret', '\\server\n', "строка`nещё \n", 'конец\') | Where-Object { $une.Invoke($null, @($esc.Invoke($null, @([string]$_)))) -cne $_ }
Check 'пути с «\n» в переносном режиме сохраняются как есть' (@($bad).Count -eq 0)
Check 'путь, вписанный в ini руками, тоже читается' ($une.Invoke($null, @('C:\zapret')) -ceq 'C:\zapret')

# ---------- журнал, профили, «Удалить всё» ----------
$sv = [Activator]::CreateInstance((T 'SteadyValue'))
$log = @('3/3', '2/3', '3/3', '2/3', '3/3', '0/3', '0/3', '0/3', '3/3', '3/3') | Where-Object { $sv.Changed([string]$_) }
Check "в журнал идут только устойчивые изменения ($($log -join ', '))" (($log -join ',') -eq '3/3,0/3,3/3')
$ce = $null; try { [int]::Parse('x') } catch { $ce = $_.Exception }
$ct = (T 'Journal').GetMethod('CrashText', $BF).Invoke($null, @([Exception]$ce))
Check 'причина падения: ошибка и место' ($ct -match 'FormatException' -and $ct -match 'Parse')
$PF = T 'Profile'
$pl = $PF.GetMethod('Load', $BF).Invoke($null, @('Игры|general|udp|loaded;Старый|general (ALT)|disabled|any', 'Игры|ws-fake'))
Check 'профиль помнит режим YouTube WS, у старого профиля он пуст' ($pl.Count -eq 2 -and $pl[0].Ws -eq 'ws-fake' -and $pl[1].Ws -eq '')
Check 'профили читаются и прошлой версией (четыре поля)' ($PF.GetMethod('SaveMain', $BF).Invoke($null, @(, $pl)) -eq 'Игры|general|udp|loaded;Старый|general (ALT)|disabled|any' -and $PF.GetMethod('SaveWs', $BF).Invoke($null, @(, $pl)) -eq 'Игры|ws-fake')
$fl = $PF.GetMethod('FromLine', $BF)
Check 'файл профилей: новый и старый вид, мусор — мимо' ($fl.Invoke($null, @([string]$pl[0].ToLine())).Ws -eq 'ws-fake' -and $fl.Invoke($null, @('A|general|all|none')).Ws -eq '' -and $fl.Invoke($null, @('A|general|bad|none')) -eq $null)
if ((Split-Path $iniPath) -eq (Split-Path $Exe) -and -not (Test-Path $iniPath)) {   # только в переносном режиме — реестр не трогается
    $PR2 = T 'Prefs'; [IO.File]::WriteAllText($iniPath, "Lang=ru`r`n"); $PR2.GetField('ini', $BF).SetValue($null, $null)
    $PR2.GetField('wiped', $BF).SetValue($null, $true); $PR2.GetMethod('Set', $BF).Invoke($null, @('WinLeft', '5'))
    $PR2.GetField('wiped', $BF).SetValue($null, $false)
    Check 'после «Удалить всё» настройки не записываются снова' ([IO.File]::ReadAllText($iniPath) -notmatch 'WinLeft')
    Remove-Item $iniPath -Force; $PR2.GetField('ini', $BF).SetValue($null, $null)
}
# ---------- оформление и сравнение недель ----------
$TH = T 'Theme'; $CO = $TH.GetMethod('Contrast', $BF); $white = [Drawing.Color]::White
function Col($n) { $TH.GetField($n, $BF).GetValue($null) }
$weak = @()
foreach ($m in 'dark', 'light', 'amoled', 'warm', 'contrast') {
    $TH.GetMethod('ApplyMode', $BF).Invoke($null, @($m)) | Out-Null
    foreach ($n in 'Dim', 'Muted', 'Good', 'Warn', 'Danger') { if ($CO.Invoke($null, @((Col $n), (Col 'Surface'))) -lt 3) { $weak += "$m/$n" } }
    if ($CO.Invoke($null, @((Col 'KnobDotOn'), (Col 'Accent'))) -lt 1.8) { $weak += "$m/кружок" }
}
Check "подписи и состояния видны во всех темах ($($weak -join ', '))" ($weak.Count -eq 0)
$TH.GetMethod('ApplyMode', $BF).Invoke($null, @('light')) | Out-Null
$weak = @(0xFDE047, 0x34D399, 0xFFFFFF, 0x67E8F9 | Where-Object { $TH.GetMethod('ApplyFreeAccent', $BF).Invoke($null, @([int]$_, $true)) | Out-Null; $CO.Invoke($null, @((Col 'Accent'), $white)) -lt 3 })
Check 'светлый свой цвет в светлой теме: белый текст на кнопке виден' ($weak.Count -eq 0)
$TH.GetMethod('ApplyMode', $BF).Invoke($null, @('dark')) | Out-Null
$days = { param($n) $l = [Activator]::CreateInstance([Collections.Generic.List``1].MakeGenericType($SR)); 0..($n - 1) | ForEach-Object { $r = [Activator]::CreateInstance($SR); $r.T = [DateTime]::Today.AddDays(-7 - $_); $r.On = $true; $l.Add($r) }; , $l }
$en = $S.GetMethod('EnoughToCompare', $BF)
Check 'недели сравниваются, только если от прошлой осталось хотя бы три дня' (-not $en.Invoke($null, @(, (& $days 1))) -and $en.Invoke($null, @(, (& $days 3))))

# ---------- описание релиза ----------
"Разное"
$J = T 'Json'
$o = $J.GetMethod('Obj', $BF).Invoke($null, @('{"tag_name":"v9.9.9","body":"a\nb \"c\" Ж","assets":[{"name":"ZapretGUI.exe","browser_download_url":"https://x/ZapretGUI.exe"},{"name":"other.zip"}]}'))
Check 'разбор JSON: строки' ($J.GetMethod('Str', $BF).Invoke($null, @($o, 'tag_name')) -eq 'v9.9.9' -and $J.GetMethod('Str', $BF).Invoke($null, @($o, 'body')) -eq "a`nb `"c`" Ж")
$arr = $J.GetMethod('Arr', $BF).Invoke($null, @($o, 'assets'))
Check "разбор JSON: списки (получилось $($arr.Count))" ($arr.Count -eq 2 -and $arr[0]['name'] -eq 'ZapretGUI.exe')
$cur = (T 'SelfUpdate').GetProperty('Current', $BF).GetValue($null)
$notes = (T 'SelfUpdate').GetMethod('BuiltInNotes', $BF).Invoke($null, @($cur))
Check "встроенный список изменений для версии $cur" ($notes -ne $null -and $notes.Length -gt 50)

""
"Итог: прошло $script:pass, не прошло $script:fail"
Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue
if ($script:fail -gt 0) { exit 1 } else { exit 0 }
