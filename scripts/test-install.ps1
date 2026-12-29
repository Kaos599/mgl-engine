# Offline Windows fixture. No network, executable launch or changes to the user's PATH.
$ErrorActionPreference = 'Stop'
$installer = [IO.File]::ReadAllText((Join-Path $PSScriptRoot '..\install.ps1'))

function Assert-True([bool] $condition, [string] $why) {
    if (-not $condition) { throw $why }
}

function Expect-Refusal([string] $code, [string] $reason) {
    try {
        Invoke-Expression $code
    } catch {
        if ($_.Exception.Message -notmatch $reason) { throw }
        return
    }
    throw "Expected refusal matching $reason"
}

if ([Environment]::OSVersion.Platform -ne [PlatformID]::Win32NT) {
    Expect-Refusal $installer 'requires Windows'
    Write-Host 'Non-Windows platform refused. Run the remaining checks on Windows.'
    return
}

# Redirect only the HKCU subkey and the two release hashes in the in-memory
# copy. Run the same script body as "irm ... | iex", including actual file/hash I/O.
$id = [Guid]::NewGuid().ToString('N')
$testKey = "Software\MaglevFixture-$id"
$target = '$registryPath = ''Environment'''
Assert-True ($installer.Contains($target)) 'Cannot redirect the user PATH key'
$installer = $installer.Replace($target, ('$registryPath = ''' + $testKey + ''''))
$probe = @{ mode = 'ok'; calls = 0; url = ''; value = '' }
function Invoke-WebRequest {
    param([string] $Uri, [string] $OutFile, [switch] $UseBasicParsing)
    $probe.calls++
    $probe.url = $Uri
    [IO.File]::WriteAllText($OutFile, $probe.value)
    if ($probe.mode -eq 'interrupted') { throw 'fixture unavailable' }
    if ($probe.mode -eq 'race') {
        [IO.File]::WriteAllText((Join-Path (Split-Path $OutFile) 'maglev.exe'), 'second writer')
    }
}

$originalPath = $env:Path
$originalLocal = $env:LOCALAPPDATA
$scratch = Join-Path ([IO.Path]::GetTempPath()) "Maglev test $id"
$userKey = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey($testKey)
try {
    $env:LOCALAPPDATA = $scratch
    $dest = Join-Path $scratch 'Maglev\bin'
    $program = Join-Path $dest 'maglev.exe'
    $other = Join-Path $dest 'keep.txt'
    [void][IO.Directory]::CreateDirectory($dest)
    [IO.File]::WriteAllText($other, 'unrelated')
    $rawPath = '%USERPROFILE%\tools;C:\Other apps'
    $userKey.SetValue('Path', $rawPath, [Microsoft.Win32.RegistryValueKind]::ExpandString)
    $raw = [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames
    $pins = @{
        x64 = 'b9ab76aeaaf16f3bae7c2d312d280c72f9eb8becea6695aa8bced08c4b8b6ccf'
        arm64 = 'f5b5dc090793b03649b4eda6723765aa0176e08a9836ce29d905f7ccf4c9d98e'
    }
    foreach ($cpu in $pins.Keys) {
        $file = Join-Path $scratch "$cpu.fixture"
        [IO.File]::WriteAllText($file, "fixture-$cpu")
        Assert-True ($installer.Contains($pins[$cpu])) "Unexpected release pin for $cpu"
        $installer = $installer.Replace($pins[$cpu], (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash)
    }
    $detect = '$native = [Environment]::GetEnvironmentVariable(''PROCESSOR_ARCHITECTURE'', ''Machine'')'
    Assert-True ($installer.Contains($detect)) 'Architecture fixture needs updating'
    Expect-Refusal ($installer.Replace($detect, '$native = ''x86''')) 'Unsupported Windows architecture'
    $env:LOCALAPPDATA = 'relative'
    Expect-Refusal $installer 'absolute Windows directory'
    $env:LOCALAPPDATA = $scratch
    [IO.File]::WriteAllText($program, 'unrelated executable')
    Expect-Refusal $installer 'Refusing to overwrite'
    Assert-True ([IO.File]::ReadAllText($program) -eq 'unrelated executable') 'Overwrote existing program'
    [IO.File]::Delete($program)
    Assert-True ($probe.calls -eq 0) 'Unexpected download before validation'
    $probe.mode = 'interrupted'
    Expect-Refusal $installer 'Could not download'
    $probe.mode = 'ok'
    $probe.value = 'wrong bytes'
    Expect-Refusal $installer 'SHA-256 mismatch'
    Assert-True ([IO.Directory]::GetFiles($dest).Length -eq 1) 'Left a partial or invalid binary'
    Assert-True ($env:Path -ceq $originalPath) 'Failed install changed process PATH'
    Assert-True ($userKey.GetValue('Path', '', $raw) -ceq $rawPath) 'Failed install changed user PATH'

    $hostCpu = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString().ToLowerInvariant()
    $probe.value = "fixture-$hostCpu"
    $probe.mode = 'race'
    Expect-Refusal $installer 'Move'
    Assert-True ([IO.File]::ReadAllText($program) -eq 'second writer') 'Replaced a concurrent installation'
    [IO.File]::Delete($program)
    $probe.mode = 'ok'
    $installer | Invoke-Expression
    $base = 'https://github.com/Kaos599/mgl-engine/releases/download/v0.1.0-rc.1'
    Assert-True ($probe.url -ceq "$base/maglev-win32-$hostCpu.exe") 'Wrong native release URL'
    Assert-True ([IO.File]::ReadAllText($program) -ceq $probe.value) 'Native payload differs'
    Assert-True ($env:Path -ceq "$dest;$originalPath") 'Current shell PATH was not preserved'
    Assert-True ($userKey.GetValue('Path', '', $raw) -ceq "$dest;$rawPath") 'User PATH was not preserved'
    Assert-True ($userKey.GetValueKind('Path').ToString() -eq 'ExpandString') 'Changed registry value kind'
    $count = $probe.calls
    $installer | Invoke-Expression
    Assert-True ($probe.calls -eq $count) 'Reinstalled matching binary'
    Assert-True ($env:Path -ceq "$dest;$originalPath") 'Duplicated process PATH'
    Assert-True ($userKey.GetValue('Path', '', $raw) -ceq "$dest;$rawPath") 'Duplicated user PATH'

    $existing = '%LOCALAPPDATA%\Maglev\BIN\;C:\Tools'
    $userKey.SetValue('Path', $existing, [Microsoft.Win32.RegistryValueKind]::ExpandString)
    $installer | Invoke-Expression
    Assert-True ($userKey.GetValue('Path', '', $raw) -ceq $existing) 'Duplicated an equivalent existing path'
    $userKey.DeleteValue('Path')
    [IO.File]::Delete($program)
    $opposite = if ($hostCpu -eq 'x64') { 'ARM64' } else { 'AMD64' }
    $suffix = if ($hostCpu -eq 'x64') { 'arm64' } else { 'x64' }
    $probe.value = "fixture-$suffix"
    $installer.Replace($detect, ('$native = ''' + $opposite + '''')) | Invoke-Expression
    Assert-True ($probe.url -ceq "$base/maglev-win32-$suffix.exe") 'Wrong alternate architecture URL'
    Assert-True ($userKey.GetValue('Path') -ceq $dest) 'Did not create missing user PATH'
    Assert-True ([IO.File]::ReadAllText($other) -ceq 'unrelated') 'Changed a neighboring file'
    Assert-True ([IO.Directory]::GetFiles($dest).Length -eq 2) 'Left staging files'
    Write-Host "Offline Windows installer checks passed (native $hostCpu, simulated $suffix)."
} finally {
    $env:Path = $originalPath
    $env:LOCALAPPDATA = $originalLocal
    $userKey.Close()
    [Microsoft.Win32.Registry]::CurrentUser.DeleteSubKeyTree($testKey)
    if ([IO.Directory]::Exists($scratch)) { [IO.Directory]::Delete($scratch, $true) }
}
