# Makes dist\Gameluncher-Setup.exe: tests, licenses, the small and fast build, and its checksum.
# For a new version: raise `version` in Cargo.toml first. Then attach the file to a GitHub release named v<version>.
$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot
$utf8 = New-Object Text.UTF8Encoding $false

# every library inside, with its license text. The same text is written only once
$home_ = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE\.cargo" }
$crates = cargo tree --locked --prefix none --format "{p}|{l}|{r}" -e normal --target x86_64-pc-windows-msvc | ForEach-Object { $_ -replace ' \(\*\)$', '' } | Sort-Object -Unique | Where-Object { $_ -notmatch '^gameluncher ' }
if ($LASTEXITCODE) { throw "cargo tree" }
$texts = @{}; $list = @()
foreach ($c in $crates) {
    $name, $license, $where = $c -split '\|'; $n, $v = ($name -replace ' \(.*', '') -split ' v'
    $list += "$n $v  -  $license  -  $where"
    Get-ChildItem "$home_\registry\src\*\$n-$v\*" -File -ErrorAction SilentlyContinue | Where-Object { $_.Name -match '^(LICEN[SC]E|COPYING|NOTICE|UNLICENSE)' } | ForEach-Object {
        $t = [IO.File]::ReadAllText($_.FullName).Replace("`r`n", "`n").Trim(); $texts[$t] = @($texts[$t] | Where-Object { $_ }) + "$n $v"
    }
}
$out = [IO.File]::ReadAllText("$PSScriptRoot\assets\licenses-start.txt").Replace("`r`n", "`n") + "`n`nLIBRARIES`n`n" + ($list -join "`n") + "`n"
foreach ($t in $texts.Keys | Sort-Object { $texts[$_][0] }) { $out += "`n`n" + ("=" * 100) + "`n" + ($texts[$t] -join ", ") + "`n" + ("=" * 100) + "`n`n$t`n" }
[IO.File]::WriteAllText("$PSScriptRoot\docs\licenses.txt", $out, $utf8)
"$($list.Count) libraries, $($texts.Count) license texts"
if ($texts.Count -lt 50) { throw "license texts are missing" }

cargo test --release --locked
if ($LASTEXITCODE) { throw "a test failed" }
$env:GAMELUNCHER_PACK = "1"
try { cargo build --profile dist --locked } finally { Remove-Item Env:GAMELUNCHER_PACK }
if ($LASTEXITCODE) { throw "the build failed" }
New-Item -ItemType Directory -Force dist | Out-Null
Copy-Item target\dist\gameluncher.exe dist\Gameluncher-Setup.exe -Force
"{0:N1} MB, sha256 {1}" -f ((Get-Item dist\Gameluncher-Setup.exe).Length / 1MB), (Get-FileHash dist\Gameluncher-Setup.exe).Hash.ToLower()
