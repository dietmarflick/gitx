<#
.SYNOPSIS
    Temporarily opens an inbound TCP port on Windows Firewall, optionally forwarding it to WSL2.

.DESCRIPTION
    Adds a temporary inbound Windows Firewall rule for the given TCP port, optionally sets up
    a netsh portproxy rule to forward traffic to WSL2 (with -Wsl), optionally runs an external
    command (via -c / -Command), or waits until you press Enter (or Ctrl+C), and then removes
    all temporary rules automatically in a finally block.

    Use without -Wsl for native Windows apps or WSL2 in mirrored networking mode.
    Use with -Wsl for WSL2 in default NAT networking mode.

.EXAMPLE
    .\scripts\open-port.ps1
    .\scripts\open-port.ps1 -Port 9000
    .\scripts\open-port.ps1 -c "gitx -wn"
    .\scripts\open-port.ps1 -Wsl -c "wsl gitx -wn"
    .\scripts\open-port.ps1 -Wsl -Port 9000 -c wsl gitx -wn 9000
#>
[CmdletBinding()]
param(
    [int]$Port = 8787,
    [switch]$Wsl,
    [string]$WslDistro = "",
    [string]$WslIp = "",
    [string[]]$Profile = @("Private", "Domain", "Public"),
    [Alias("c")]
    [string]$Command = "",
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]]$CommandArgs = @()
)

$ErrorActionPreference = "Stop"

# Ensure Administrator privileges
$principal = New-Object Security.Principal.WindowsPrincipal([Security.Principal.WindowsIdentity]::GetCurrent())
if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    Write-Error "Please run this script from an elevated PowerShell (Run as Administrator)."
    exit 1
}

$ruleName = "gitx-temp-port-$Port"
$proxyAdded = $false
$fwAdded = $false

# Detect WSL2 IP when -Wsl is enabled
if ($Wsl -and [string]::IsNullOrWhiteSpace($WslIp)) {
    $wslArgs = @()
    if (-not [string]::IsNullOrWhiteSpace($WslDistro)) {
        $wslArgs += @("-d", $WslDistro)
    }
    $wslArgs += @("-e", "hostname", "-I")
    $rawIps = (& wsl.exe @wslArgs 2>$null) -join " "
    $WslIp = ($rawIps -split "\s+" | Where-Object { $_ -match '^\d{1,3}(\.\d{1,3}){3}$' } | Select-Object -First 1)
    if (-not $WslIp) {
        Write-Error "Could not detect WSL2 IPv4 address. Pass -WslIp <ip> or omit -Wsl."
        exit 1
    }
}

# Detect Windows LAN IPv4 addresses for display
$lanIps = Get-NetIPAddress -AddressFamily IPv4 -ErrorAction SilentlyContinue |
    Where-Object {
        $_.IPAddress -notlike "127.*" -and
        $_.IPAddress -notlike "169.254.*" -and
        $_.InterfaceAlias -notmatch "WSL|vEthernet|Docker|Loopback"
    } |
    Select-Object -ExpandProperty IPAddress

try {
    if ($Wsl) {
        $iphlpsvc = Get-Service -Name iphlpsvc -ErrorAction SilentlyContinue
        if ($iphlpsvc -and $iphlpsvc.Status -ne "Running") {
            Write-Host "Starting IP Helper service (iphlpsvc) required for portproxy..." -ForegroundColor Cyan
            Start-Service -Name iphlpsvc
        }

        Write-Host "Adding portproxy: 0.0.0.0:$Port -> ${WslIp}:$Port" -ForegroundColor Cyan
        & netsh interface portproxy delete v4tov4 listenport=$Port listenaddress=0.0.0.0 | Out-Null
        & netsh interface portproxy add v4tov4 listenport=$Port listenaddress=0.0.0.0 connectport=$Port connectaddress=$WslIp | Out-Null
        if ($LASTEXITCODE -ne 0) {
            throw "netsh interface portproxy add failed (exit code $LASTEXITCODE)."
        }
        $proxyAdded = $true
    }

    $profileList = $Profile -join ", "
    Write-Host "Adding Windows Firewall rule '$ruleName' (TCP $Port, Profile: $profileList)..." -ForegroundColor Cyan
    Remove-NetFirewallRule -DisplayName $ruleName -ErrorAction SilentlyContinue
    New-NetFirewallRule `
        -DisplayName $ruleName `
        -Direction Inbound `
        -Action Allow `
        -Protocol TCP `
        -LocalPort $Port `
        -Profile $Profile | Out-Null
    $fwAdded = $true

    if ($Wsl -and [string]::IsNullOrWhiteSpace($Command)) {
        foreach ($t in @($WslIp, "127.0.0.1")) {
            $ok = Test-NetConnection -ComputerName $t -Port $Port -WarningAction SilentlyContinue | Select-Object -ExpandProperty TcpTestSucceeded
            $color = if ($ok) { "Green" } else { "Red" }
            Write-Host "Check TCP ${t}:$Port -> $(if ($ok) { 'OK' } else { 'FAILED' })" -ForegroundColor $color
        }
    }

    Write-Host ""
    Write-Host "Port $Port is now temporarily OPEN on Windows Firewall." -ForegroundColor Green
    if ($lanIps) {
        Write-Host "LAN address(es):"
        foreach ($ip in $lanIps) {
            Write-Host "  http://${ip}:$Port/" -ForegroundColor Yellow
        }
    }
    Write-Host ""

    if (-not [string]::IsNullOrWhiteSpace($Command)) {
        $displayCmd = if ($CommandArgs.Count -gt 0) {
            "$Command $($CommandArgs -join ' ')"
        } else {
            $Command
        }
        Write-Host "Running command: $displayCmd" -ForegroundColor Cyan
        Write-Host ""
        if ($CommandArgs.Count -gt 0) {
            & $Command @CommandArgs
        } elseif ($Command -match '\s') {
            Invoke-Expression $Command
        } else {
            & $Command
        }
    } else {
        Read-Host "Press Enter (or Ctrl+C) to close the port and remove the temporary rule(s)" | Out-Null
    }
}
finally {
    if ($fwAdded) {
        Write-Host "Removing Windows Firewall rule '$ruleName'..." -ForegroundColor Cyan
        Remove-NetFirewallRule -DisplayName $ruleName -ErrorAction SilentlyContinue
    }
    if ($proxyAdded) {
        Write-Host "Removing portproxy for 0.0.0.0:$Port..." -ForegroundColor Cyan
        & netsh interface portproxy delete v4tov4 listenport=$Port listenaddress=0.0.0.0 | Out-Null
    }
    Write-Host "Cleanup complete." -ForegroundColor Green
}
