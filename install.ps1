$ErrorActionPreference = 'Stop'

$Repo = 'dietmarflick/gitx'
$Version = if ($env:GITX_VERSION) { $env:GITX_VERSION } else { 'latest' }
$InstallDir = if ($env:GITX_INSTALL_DIR) {
    $env:GITX_INSTALL_DIR
} else {
    Join-Path $env:LOCALAPPDATA 'Programs\gitx\bin'
}

function Get-TargetArch {
    try {
        $osArch = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
        switch ($osArch.ToUpperInvariant()) {
            'X64'   { return 'x64' }
            'ARM64' { return 'arm64' }
        }
    } catch {
        # Fallback below for older PowerShell hosts
    }

    $procArch = if ($env:PROCESSOR_ARCHITEW6432) {
        $env:PROCESSOR_ARCHITEW6432
    } else {
        $env:PROCESSOR_ARCHITECTURE
    }
    switch ($procArch.ToUpperInvariant()) {
        'AMD64' { return 'x64' }
        'ARM64' { return 'arm64' }
        default { throw "Unsupported Windows architecture: $procArch (supported: x64, arm64)" }
    }
}

$Arch = Get-TargetArch
$Archive = "gitx-windows-$Arch.zip"
$BaseUrl = if ($Version -eq 'latest') {
    "https://github.com/$Repo/releases/latest/download"
} else {
    "https://github.com/$Repo/releases/download/$Version"
}

$DownloadUrl = "$BaseUrl/$Archive"
$ChecksumsUrl = "$BaseUrl/checksums.txt"

$TempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("gitx-install-" + [System.Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force -Path $TempDir | Out-Null

try {
    $ArchivePath = Join-Path $TempDir $Archive
    $ChecksumsPath = Join-Path $TempDir 'checksums.txt'

    Write-Host "Downloading gitx ($Version) for windows-$Arch..."
    Invoke-WebRequest -Uri $DownloadUrl -OutFile $ArchivePath -UseBasicParsing

    try {
        Invoke-WebRequest -Uri $ChecksumsUrl -OutFile $ChecksumsPath -UseBasicParsing
        $matchLine = Get-Content -Path $ChecksumsPath | Where-Object { $_ -match "\s$([regex]::Escape($Archive))$" } | Select-Object -First 1
        if ($matchLine) {
            $expected = ($matchLine -split '\s+')[0].Trim().ToLowerInvariant()
            $actual = (Get-FileHash -Path $ArchivePath -Algorithm SHA256).Hash.ToLowerInvariant()
            if ($actual -ne $expected) {
                throw "SHA-256 checksum mismatch for $Archive`n  expected: $expected`n  actual:   $actual"
            }
            Write-Host 'Verified SHA-256 checksum.'
        }
    } catch {
        if ($_.Exception.Message -like 'SHA-256 checksum mismatch*') {
            throw
        }
        Write-Warning 'checksums.txt unavailable; skipping checksum verification.'
    }

    $ExtractDir = Join-Path $TempDir 'extracted'
    Expand-Archive -Path $ArchivePath -DestinationPath $ExtractDir -Force

    New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
    $ExeDest = Join-Path $InstallDir 'gitx.exe'
    Copy-Item -Path (Join-Path $ExtractDir 'gitx.exe') -Destination $ExeDest -Force

    $OpenPortSrc = Join-Path $ExtractDir 'open-port.ps1'
    $OpenPortDest = Join-Path $InstallDir 'open-port.ps1'
    if (Test-Path -Path $OpenPortSrc) {
        Copy-Item -Path $OpenPortSrc -Destination $OpenPortDest -Force
    }

    $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
    $pathEntries = if ($userPath) {
        $userPath -split ';' | Where-Object { $_ -ne '' }
    } else {
        @()
    }
    if (-not ($pathEntries | Where-Object { $_.TrimEnd('\') -ieq $InstallDir.TrimEnd('\') })) {
        $newUserPath = if ($userPath) { "$userPath;$InstallDir" } else { $InstallDir }
        [Environment]::SetEnvironmentVariable('Path', $newUserPath, 'User')
        Write-Host "Added $InstallDir to your user PATH."
    }

    $sessionEntries = $env:PATH -split ';'
    if (-not ($sessionEntries | Where-Object { $_.TrimEnd('\') -ieq $InstallDir.TrimEnd('\') })) {
        $env:PATH = "$InstallDir;$env:PATH"
    }

    Write-Host "Installed gitx to $ExeDest"
    if (Test-Path -Path $OpenPortDest) {
        Write-Host "Installed open-port.ps1 to $OpenPortDest"
    }

    function Register-ExplorerContextMenu {
        param([Parameter(Mandatory = $true)][string]$ExePath)

        $entries = @(
            @{
                KeyPath = 'HKCU:\Software\Classes\Directory\shell\OpenInGitX'
                Command = "`"$ExePath`" -C `"%1`" -wlk"
            },
            @{
                KeyPath = 'HKCU:\Software\Classes\Directory\Background\shell\OpenInGitX'
                Command = "`"$ExePath`" -C `"%V`" -wlk"
            }
        )

        foreach ($entry in $entries) {
            $cmdKey = Join-Path $entry.KeyPath 'command'
            New-Item -Path $cmdKey -Force | Out-Null
            Set-ItemProperty -Path $entry.KeyPath -Name '(Default)' -Value 'Open in GitX'
            Set-ItemProperty -Path $entry.KeyPath -Name 'Icon' -Value "$ExePath,0"
            Set-ItemProperty -Path $cmdKey -Name '(Default)' -Value $entry.Command
        }
        Write-Host 'Registered Windows Explorer context menu: "Open in GitX"'
    }

    if ($env:GITX_NO_CONTEXT_MENU -ne '1') {
        Register-ExplorerContextMenu -ExePath $ExeDest
    } else {
        Write-Host 'Skipped Windows Explorer context menu registration (GITX_NO_CONTEXT_MENU=1).'
    }

    & $ExeDest --version
} finally {
    Remove-Item -Path $TempDir -Recurse -Force -ErrorAction SilentlyContinue
}
