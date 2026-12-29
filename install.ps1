# Maglev for Windows. Run in PowerShell 5.1 or later as your normal user.
# Keep variables and preferences local when invoked through irm ... | iex.
& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'
    if ([Environment]::OSVersion.Platform -ne [PlatformID]::Win32NT) {
        throw 'This installer requires Windows x64 or Arm64.'
    }

    # Read the native OS architecture even in a 32-bit or emulated shell.
    $native = [Environment]::GetEnvironmentVariable('PROCESSOR_ARCHITECTURE', 'Machine')
    if (-not $native) { $native = $env:PROCESSOR_ARCHITEW6432 }
    if (-not $native) { $native = $env:PROCESSOR_ARCHITECTURE }
    switch ($native) {
        'AMD64' {
            $arch = 'x64'
            $expected = 'b9ab76aeaaf16f3bae7c2d312d280c72f9eb8becea6695aa8bced08c4b8b6ccf'
        }
        'ARM64' {
            $arch = 'arm64'
            $expected = 'f5b5dc090793b03649b4eda6723765aa0176e08a9836ce29d905f7ccf4c9d98e'
        }
        default { throw "Unsupported Windows architecture '$native'. Use x64 or Arm64." }
    }
    $url = "https://github.com/Kaos599/mgl-engine/releases/download/v0.1.0-rc.1/maglev-win32-$arch.exe"
    $local = $env:LOCALAPPDATA
    if (-not $local -or $local -notmatch '^(?:[A-Za-z]:\\|\\\\)' -or $local.Contains(';')) {
        throw 'LOCALAPPDATA must be an absolute Windows directory without semicolons.'
    }
    $root = [IO.Path]::Combine($local, 'Maglev')
    $bin = [IO.Path]::Combine($root, 'bin')
    $exe = [IO.Path]::Combine($bin, 'maglev.exe')

    function Add-MaglevPath([string] $value) {
        if (-not $value) { return $bin }
        foreach ($entry in $value.Split(';')) {
            $dir = [Environment]::ExpandEnvironmentVariables($entry.Trim().Trim('"')).TrimEnd('\')
            if ($dir -eq $bin) { return $value }
        }
        return "$bin;$value"
    }

    foreach ($dir in @($root, $bin)) {
        [void][IO.Directory]::CreateDirectory($dir)
        if ([IO.File]::GetAttributes($dir) -band [IO.FileAttributes]::ReparsePoint) {
            throw "Refusing to install through a linked directory: $dir"
        }
    }
    if (Test-Path -LiteralPath $exe) {
        $attributes = [IO.File]::GetAttributes($exe)
        if (($attributes -band ([IO.FileAttributes]::ReparsePoint -bor [IO.FileAttributes]::Directory)) -or
            (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash -ne $expected) {
            throw "Refusing to overwrite $exe. Move it aside if you want to install this release."
        }
        Write-Host "Maglev is already installed at $exe"
    } else {
        # Stage alongside the destination. File.Move also refuses a destination
        # created by another process while the download was in progress.
        $stage = [IO.Path]::Combine($bin, [IO.Path]::GetRandomFileName())
        [IO.File]::Open($stage, [IO.FileMode]::CreateNew).Dispose()
        try {
            try {
                Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $stage
            } catch {
                throw "Could not download $url. Check your connection and release availability. $($_.Exception.Message)"
            }
            if ((Get-FileHash -LiteralPath $stage -Algorithm SHA256).Hash -ne $expected) {
                throw "SHA-256 mismatch for maglev-win32-$arch.exe. Nothing was installed."
            }
            [IO.File]::Move($stage, $exe)
        } finally {
            if ([IO.File]::Exists($stage)) { [IO.File]::Delete($stage) }
        }
        Write-Host "Installed Maglev at $exe"
    }

    # Keep the original unexpanded user entries and registry value type.
    # Never copy the merged process PATH into the user's registry.
    $registryPath = 'Environment'
    $userKey = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey($registryPath)
    try {
        $old = $userKey.GetValue('Path', $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
        $kind = [Microsoft.Win32.RegistryValueKind]::ExpandString
        if ($null -ne $old) {
            $kind = $userKey.GetValueKind('Path')
            if ($kind.ToString() -notin 'String', 'ExpandString') { throw 'Unexpected user PATH value type. PATH was not changed.' }
        }
        $updated = Add-MaglevPath $old
        if ($updated -cne $old) { $userKey.SetValue('Path', $updated, $kind) }
    } finally {
        $userKey.Close()
    }
    $env:Path = Add-MaglevPath $env:Path
    Write-Host 'Run maglev --version or maglev to get started.'
    Write-Host 'If another terminal still has the old PATH, sign out and back in.'
}
